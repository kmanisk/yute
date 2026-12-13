//! One stdin owner demultiplexes keys and terminal replies. No competing queries.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use tokio::sync::mpsc::{channel, Receiver, Sender};
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub kitty: bool,
    pub sixel: bool,
    pub iterm2: bool,
    pub light: Option<bool>,
    pub cells: Option<(u16, u16)>,
    pub background: Option<(u8, u8, u8)>,
}
#[derive(Default)]
pub struct Decoder {
    buffer: Vec<u8>,
    pub report: Report,
    discarding_paste: bool,
}
fn mods(n: u32) -> KeyModifiers {
    let n = n.saturating_sub(1);
    let mut m = KeyModifiers::empty();
    if n & 1 != 0 {
        m |= KeyModifiers::SHIFT;
    }
    if n & 2 != 0 {
        m |= KeyModifiers::ALT;
    }
    if n & 4 != 0 {
        m |= KeyModifiers::CONTROL;
    }
    m
}
// CSI-u and modifyOtherKeys encode key identities, not necessarily text.
fn encoded_key(n: u32) -> Option<KeyCode> {
    match n {
        8 | 127 | 57347 => Some(KeyCode::Backspace),
        13 | 57345 => Some(KeyCode::Enter),
        27 | 57344 => Some(KeyCode::Esc),
        9 | 57346 => Some(KeyCode::Tab),
        57348 => Some(KeyCode::Insert),
        57349 => Some(KeyCode::Delete),
        57350 => Some(KeyCode::Left),
        57351 => Some(KeyCode::Right),
        57352 => Some(KeyCode::Up),
        57353 => Some(KeyCode::Down),
        57354 => Some(KeyCode::PageUp),
        57355 => Some(KeyCode::PageDown),
        57356 => Some(KeyCode::Home),
        57357 => Some(KeyCode::End),
        57364..=57398 => Some(KeyCode::F((n - 57363) as u8)),
        57399..=57408 => char::from_u32(n - 57399 + u32::from(b'0')).map(KeyCode::Char),
        57409 => Some(KeyCode::Char('.')),
        57410 => Some(KeyCode::Char('/')),
        57411 => Some(KeyCode::Char('*')),
        57412 => Some(KeyCode::Char('-')),
        57413 => Some(KeyCode::Char('+')),
        57414 => Some(KeyCode::Enter),
        57415 => Some(KeyCode::Char('=')),
        57416 => Some(KeyCode::Char(',')),
        57417 => Some(KeyCode::Left),
        57418 => Some(KeyCode::Right),
        57419 => Some(KeyCode::Up),
        57420 => Some(KeyCode::Down),
        57421 => Some(KeyCode::PageUp),
        57422 => Some(KeyCode::PageDown),
        57423 => Some(KeyCode::Home),
        57424 => Some(KeyCode::End),
        57425 => Some(KeyCode::Insert),
        57426 => Some(KeyCode::Delete),
        57344..=63743 => None,
        n => char::from_u32(n)
            .filter(|c| !c.is_control())
            .map(KeyCode::Char),
    }
}
impl Decoder {
    pub fn pending(&self) -> bool {
        // Escape disambiguation must not expire an in-progress paste frame.
        !self.buffer.is_empty() && !self.discarding_paste && !self.buffer.starts_with(b"\x1b[200~")
    }
    pub fn escape(&mut self) -> Option<Event> {
        if self.buffer == [27] {
            self.buffer.clear();
            Some(Event::Key(KeyEvent::new(
                KeyCode::Esc,
                KeyModifiers::empty(),
            )))
        } else {
            None
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.buffer.extend_from_slice(bytes);
        let mut events = vec![];
        loop {
            if self.buffer.is_empty() {
                break;
            }
            if self.discarding_paste {
                if let Some(end) = self.buffer.windows(6).position(|p| p == b"\x1b[201~") {
                    self.buffer.drain(..end + 6);
                    self.discarding_paste = false;
                    continue;
                }
                let keep = self.buffer.len().saturating_sub(5);
                self.buffer.drain(..keep);
                break;
            }
            if self.buffer.starts_with(b"\x1b[200~") {
                if let Some(end) = self.buffer.windows(6).position(|p| p == b"\x1b[201~") {
                    let text = String::from_utf8_lossy(&self.buffer[6..end]).into_owned();
                    if end <= 65542 {
                        events.push(Event::Paste(text));
                    }
                    self.buffer.drain(..end + 6);
                    continue;
                } else {
                    if self.buffer.len() > 65542 {
                        self.discarding_paste = true;
                        let keep = self.buffer.len().saturating_sub(5);
                        self.buffer.drain(..keep);
                    }
                    break;
                }
            }
            if self.buffer.len() > 131072 {
                self.buffer.clear();
                break;
            }
            let b = self.buffer[0];
            if b == 27 {
                if self.buffer.len() < 2 {
                    break;
                }
                if matches!(self.buffer[1], b']' | b'_' | b'P') {
                    let end = self
                        .buffer
                        .windows(2)
                        .position(|p| p == b"\x1b\\")
                        .map(|p| p + 2)
                        .or_else(|| self.buffer.iter().position(|b| *b == 7).map(|p| p + 1));
                    let Some(end) = end else {
                        break;
                    };
                    let s = String::from_utf8_lossy(&self.buffer[..end]).to_string();
                    if s.starts_with("\x1b_Gi=31;") && s.contains(";OK") {
                        self.report.kitty = true;
                    }
                    if s.contains("1337;ReportCellSize=") {
                        self.report.iterm2 = true;
                        if let Some(values) = s.split("ReportCellSize=").nth(1) {
                            let nums = values
                                .trim_end_matches(['\x1b', '\\', '\x07'])
                                .split(';')
                                .filter_map(|v| v.parse::<f64>().ok())
                                .collect::<Vec<_>>();
                            if nums.len() >= 2 {
                                let scale = nums.get(2).copied().unwrap_or(1.);
                                let (w, h) = (nums[1] * scale, nums[0] * scale);
                                if w >= 1. && h >= 1. && w <= 1024. && h <= 1024. {
                                    self.report.cells = Some((w.round() as u16, h.round() as u16));
                                }
                            }
                        }
                    }
                    if let Some(rgb) = s.strip_prefix("\x1b]11;rgb:") {
                        let values = rgb
                            .trim_end_matches(['\x1b', '\\', '\x07'])
                            .split('/')
                            .map(|v| {
                                if !(1..=4).contains(&v.len()) {
                                    return None;
                                }
                                u32::from_str_radix(v, 16)
                                    .ok()
                                    .filter(|_| (1..=4).contains(&v.len()))
                                    .map(|n| {
                                        ((n * 255) / ((1u32 << (4 * v.len().min(4))) - 1)) as u8
                                    })
                            })
                            .collect::<Option<Vec<_>>>();
                        if let Some(v) = values.filter(|v| v.len() == 3) {
                            self.report.background = Some((v[0], v[1], v[2]));
                            self.report.light = Some(
                                u32::from(v[0]) * 299
                                    + u32::from(v[1]) * 587
                                    + u32::from(v[2]) * 114
                                    > 128000,
                            );
                        }
                    }
                    self.buffer.drain(..end);
                    continue;
                }
                if self.buffer[1] == b'[' || self.buffer[1] == b'O' {
                    let Some(end) = self
                        .buffer
                        .iter()
                        .enumerate()
                        .skip(2)
                        .find(|(_, b)| **b >= 0x40 && **b <= 0x7e)
                        .map(|(i, _)| i)
                    else {
                        break;
                    };
                    let final_byte = self.buffer[end];
                    let args = String::from_utf8_lossy(&self.buffer[2..end]);
                    let nums = args
                        .trim_start_matches('?')
                        .split(';')
                        .map(|v| {
                            v.split(':')
                                .next()
                                .unwrap_or("")
                                .parse::<u32>()
                                .unwrap_or(1)
                        })
                        .collect::<Vec<_>>();
                    if final_byte == b'R' && nums.len() == 2 && !args.starts_with('?') {
                        crate::text_probe::reply(crate::text_probe::Reply::Cursor(
                            nums[0].min(u16::MAX as u32) as u16,
                            nums[1].min(u16::MAX as u32) as u16,
                        ));
                    }
                    if final_byte == b'y' && args.starts_with("?2027;") && args.ends_with('$') {
                        if let Some(m) = args
                            .trim_end_matches('$')
                            .split(';')
                            .nth(1)
                            .and_then(|s| s.parse::<u8>().ok())
                        {
                            crate::text_probe::reply(crate::text_probe::Reply::Mode(m));
                        }
                    }
                    if final_byte == b'c' && args.starts_with('>') {
                        crate::text_probe::reply(crate::text_probe::Reply::Version(
                            args.to_string(),
                        ));
                    }
                    let modifier = mods(*nums.get(1).unwrap_or(&1));
                    let mut code = match final_byte {
                        b'A' => Some(KeyCode::Up),
                        b'B' => Some(KeyCode::Down),
                        b'C' => Some(KeyCode::Right),
                        b'D' => Some(KeyCode::Left),
                        b'H' => Some(KeyCode::Home),
                        b'F' => Some(KeyCode::End),
                        b'Z' => Some(KeyCode::BackTab),
                        b'~' => match nums[0] {
                            1 | 7 => Some(KeyCode::Home),
                            4 | 8 => Some(KeyCode::End),
                            2 => Some(KeyCode::Insert),
                            3 => Some(KeyCode::Delete),
                            27 if nums.len() == 3 => encoded_key(nums[2]),
                            5 => Some(KeyCode::PageUp),
                            6 => Some(KeyCode::PageDown),
                            _ => None,
                        },
                        b'u' => encoded_key(nums[0]),
                        _ => None,
                    };
                    if final_byte == b'n' && nums.first() == Some(&997) {
                        self.report.light = match nums.get(1) {
                            Some(1) => Some(false),
                            Some(2) => Some(true),
                            _ => self.report.light,
                        };
                    }
                    if final_byte == b'c' && args.starts_with('?') {
                        self.report.sixel = nums.contains(&4);
                    }
                    if final_byte == b't'
                        && nums.len() == 3
                        && nums[0] == 6
                        && (1..=1024).contains(&nums[1])
                        && (1..=1024).contains(&nums[2])
                    {
                        self.report.cells = Some((nums[2] as u16, nums[1] as u16));
                    }
                    if final_byte == b'I' {
                        events.push(Event::FocusGained);
                    }
                    if final_byte == b'O' {
                        events.push(Event::FocusLost);
                    }
                    if final_byte == b'u'
                        && matches!(code, Some(KeyCode::Char(_)))
                        && modifier.contains(KeyModifiers::SHIFT)
                    {
                        if let Some(n) = args
                            .split(';')
                            .next()
                            .and_then(|v| v.split(':').nth(1))
                            .and_then(|s| s.parse::<u32>().ok())
                            .and_then(char::from_u32)
                            .filter(|c| {
                                !c.is_control() && !(0xe000..=0xf8ff).contains(&(*c as u32))
                            })
                        {
                            code = Some(KeyCode::Char(n));
                        } else if let Some(KeyCode::Char(c)) = code {
                            if c.is_ascii_lowercase() {
                                code = Some(KeyCode::Char(c.to_ascii_uppercase()));
                            }
                        }
                    }
                    if args
                        .split(';')
                        .nth(1)
                        .is_some_and(|s| s.split(':').nth(1) == Some("3"))
                    {
                        code = None;
                    }
                    if args.starts_with('?')
                        || nums.get(1).is_some_and(|n| n.saturating_sub(1) & 56 != 0)
                    {
                        code = None;
                    }
                    if let Some(code) = code {
                        // Repeat is an active key event, not a release.
                        // Keep legacy press semantics outside search (the
                        // decoder historically normalized repeat to press).
                        events.push(Event::Key(KeyEvent::new(
                            code,
                            if final_byte == b'Z' {
                                KeyModifiers::SHIFT
                            } else {
                                modifier
                            },
                        )));
                    }
                    self.buffer.drain(..=end);
                    continue;
                }
                let next = self.buffer[1];
                if next.is_ascii() {
                    events.push(Event::Key(KeyEvent::new(
                        if matches!(next, 8 | 127) {
                            KeyCode::Backspace
                        } else {
                            KeyCode::Char(next as char)
                        },
                        KeyModifiers::ALT,
                    )));
                    self.buffer.drain(..2);
                    continue;
                }
                self.buffer.remove(0);
                continue;
            }
            if b < 32 || b == 127 {
                let (code, m) = match b {
                    13 | 10 => (KeyCode::Enter, KeyModifiers::empty()),
                    9 => (KeyCode::Tab, KeyModifiers::empty()),
                    127 | 8 => (KeyCode::Backspace, KeyModifiers::empty()),
                    1..=26 => (KeyCode::Char((b + b'a' - 1) as char), KeyModifiers::CONTROL),
                    _ => (KeyCode::Null, KeyModifiers::empty()),
                };
                events.push(Event::Key(KeyEvent::new(code, m)));
                self.buffer.remove(0);
                continue;
            }
            let n = if b < 128 {
                1
            } else if b < 224 {
                2
            } else if b < 240 {
                3
            } else {
                4
            };
            if self.buffer.len() < n {
                break;
            }
            if let Ok(s) = std::str::from_utf8(&self.buffer[..n]) {
                if let Some(c) = s.chars().next() {
                    events.push(Event::Key(KeyEvent::new(
                        KeyCode::Char(c),
                        if c.is_ascii_uppercase() {
                            KeyModifiers::SHIFT
                        } else {
                            KeyModifiers::empty()
                        },
                    )));
                }
            }
            self.buffer.drain(..n);
        }
        events
    }
}
pub fn start(
    tx: Sender<crate::events::AppEvent>,
) -> std::io::Result<Receiver<std::io::Result<Event>>> {
    let mut raw = unsafe {
        libc::open(
            c"/dev/tty".as_ptr(),
            libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        raw = unsafe {
            libc::open(
                c"/proc/self/fd/0".as_ptr(),
                libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOCTTY,
            )
        };
    }
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: OwnedFd keeps this descriptor open and stable until AsyncFd drops.
    let fd = unsafe { tokio::io::unix::AsyncFd::register(fd) }?;
    let (out, rx) = channel(64);
    let resize = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    tokio::spawn(async move {
        if let Err(error) = read_events(fd, resize, &out, &tx).await {
            let _ = out.send(Err(error)).await;
        }
    });
    Ok(rx)
}

async fn read_events(
    fd: tokio::io::unix::AsyncFd<OwnedFd>,
    mut resize: tokio::signal::unix::Signal,
    out: &Sender<std::io::Result<Event>>,
    tx: &Sender<crate::events::AppEvent>,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    let mut decoder = Decoder::default();
    let mut bytes = [0; 4096];
    loop {
        tokio::select! {
            _ = out.closed() => return Ok(()),
            ready = fd.readable() => {
                let mut ready = ready?;
                let count = match ready.try_io(|inner| {
                    // SAFETY: the owned descriptor and writable buffer remain valid for read.
                    let n = unsafe {
                        libc::read(inner.get_ref().as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len())
                    };
                    if n < 0 { Err(Error::last_os_error()) } else { Ok(n as usize) }
                }) {
                    Ok(Ok(count)) => count,
                    Ok(Err(error)) if error.kind() == ErrorKind::Interrupted => continue,
                    Ok(Err(error)) => return Err(error),
                    Err(_) => continue,
                };
                if count == 0 {
                    return Err(Error::new(ErrorKind::UnexpectedEof, "terminal input reached EOF"));
                }
                let previous = decoder.report.clone();
                for event in decoder.feed(&bytes[..count]) {
                    if out.send(Ok(event)).await.is_err() {
                        return Ok(());
                    }
                }
                if decoder.report != previous {
                    tokio::select! {
                        _ = out.closed() => return Ok(()),
                        result = tx.send(crate::events::AppEvent::TerminalReport(decoder.report.clone())) => {
                            if result.is_err() { return Ok(()); }
                        }
                    }
                }
            }
            signal = resize.recv() => {
                if signal.is_none() {
                    return Err(Error::new(ErrorKind::BrokenPipe, "terminal resize listener closed"));
                }
                if let Ok((w, h)) = crossterm::terminal::size() {
                    if out.send(Ok(Event::Resize(w, h))).await.is_err() {
                        return Ok(());
                    }
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(80)), if decoder.pending() => {
                if let Some(event) = decoder.escape() {
                    if out.send(Ok(event)).await.is_err() {
                        return Ok(());
                    }
                } else {
                    decoder.buffer.clear();
                }
            }
        }
    }
}

#[cfg(test)]
mod reader_tests {
    use super::*;
    use std::{io::Write, os::unix::net::UnixStream, time::Duration};

    fn fixture() -> (tokio::io::unix::AsyncFd<OwnedFd>, UnixStream) {
        let (input, writer) = UnixStream::pair().unwrap();
        input.set_nonblocking(true).unwrap();
        // SAFETY: OwnedFd owns the nonblocking socket for the entire registration.
        let fd = unsafe { tokio::io::unix::AsyncFd::register(input.into()) }.unwrap();
        (fd, writer)
    }

    #[tokio::test]
    async fn queued_key_is_delivered_before_eof() {
        let (fd, mut writer) = fixture();
        writer.write_all(b"a").unwrap();
        drop(writer);
        let (out, mut rx) = channel(4);
        let (tx, _reports) = channel(4);
        let resize =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change()).unwrap();
        let result =
            tokio::time::timeout(Duration::from_secs(1), read_events(fd, resize, &out, &tx))
                .await
                .unwrap();
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            rx.recv().await.unwrap().unwrap(),
            Event::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::empty()))
        );
    }

    #[tokio::test]
    async fn delayed_paste_is_not_expired_by_escape_timeout() {
        let (fd, mut writer) = fixture();
        let (out, mut rx) = channel(4);
        let (tx, _reports) = channel(4);
        let resize =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change()).unwrap();
        let reader = tokio::spawn(async move { read_events(fd, resize, &out, &tx).await });
        writer.write_all(b"\x1b[200~first ").unwrap();
        tokio::time::sleep(Duration::from_millis(180)).await;
        writer.write_all(b"second\x1b[201~").unwrap();
        let event = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(event, Event::Paste("first second".into()));
        drop(rx);
        reader.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn reader_stops_when_receiver_closes_without_input() {
        let (fd, _writer) = fixture();
        let (out, rx) = channel(4);
        let (tx, _reports) = channel(4);
        let resize =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change()).unwrap();
        drop(rx);
        tokio::time::timeout(Duration::from_secs(1), read_events(fd, resize, &out, &tx))
            .await
            .unwrap()
            .unwrap();
    }
}

#[cfg(test)]
mod input_regression {
    use super::*;
    #[test]
    fn functional_and_modified_keys_are_not_text() {
        let mut d = Decoder::default();
        for (bytes, code, modifier) in [
            (&b"\x1b[57350u"[..], KeyCode::Left, KeyModifiers::NONE),
            (&b"\x1b[57351;5u"[..], KeyCode::Right, KeyModifiers::CONTROL),
            (&b"\x1b[8u"[..], KeyCode::Backspace, KeyModifiers::NONE),
            (
                &b"\x1b[27;5;119~"[..],
                KeyCode::Char('w'),
                KeyModifiers::CONTROL,
            ),
            (&b"\x1b[2;2~"[..], KeyCode::Insert, KeyModifiers::SHIFT),
            (&b"\x1b[1;5D"[..], KeyCode::Left, KeyModifiers::CONTROL),
            (&b"\x1b\x7f"[..], KeyCode::Backspace, KeyModifiers::ALT),
        ] {
            assert_eq!(
                d.feed(bytes),
                vec![Event::Key(KeyEvent::new(code, modifier))]
            );
        }
        assert!(d.feed(b"\x1b[57441u\x1b[57358u\x1b[119;5:3u").is_empty());
    }
    #[test]
    fn repeated_backspace_and_arrows_are_delivered_not_releases() {
        let mut d = Decoder::default();
        assert_eq!(
            d.feed(b"\x1b[127;1:2u\x1b[127;1:2u\x1b[127;1:3u\x1b[1;1:2D"),
            vec![
                Event::Key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
                Event::Key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
                Event::Key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
            ]
        );
    }
    #[test]
    fn bracketed_paste_fragmented_and_oversize_is_not_commands() {
        let mut d = Decoder::default();
        assert!(d.feed(b"\x1b[200~hello").is_empty());
        assert_eq!(
            d.feed(b" world\x1b[201~"),
            vec![Event::Paste("hello world".into())]
        );
        assert!(d.feed(b"\x1b[200~").is_empty());
        assert!(d.feed(&vec![b'x'; 70000]).is_empty());
        assert_eq!(
            d.feed(b":q\r\x1b[201~a"),
            vec![Event::Key(KeyEvent::new(
                KeyCode::Char('a'),
                KeyModifiers::NONE
            ))]
        );
    }
}
