//! Bounded, Unicode-aware search editing and on-demand clipboard I/O.
use crossterm::event::KeyCode;
use yute::app::{App, Focus};

// Search uses grapheme boundaries for cursor movement and selection.
const MAX_INPUT_BYTES: usize = 4096;

fn input_boundary(text: &str, requested: usize) -> usize {
    if text.is_ascii() {
        return requested.min(text.len());
    }
    yute::ui::text::grapheme_indices(text)
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .take_while(|i| *i <= requested.min(text.len()))
        .last()
        .unwrap_or(0)
}

fn previous_boundary(text: &str, cursor: usize) -> usize {
    if text.is_ascii() {
        return cursor.saturating_sub(1);
    }
    yute::ui::text::grapheme_indices(text)
        .map(|(i, _)| i)
        .take_while(|i| *i < cursor)
        .last()
        .unwrap_or(0)
}

fn next_boundary(text: &str, cursor: usize) -> usize {
    if text.is_ascii() {
        return cursor.saturating_add(1).min(text.len());
    }
    yute::ui::text::grapheme_indices(text)
        .map(|(i, _)| i)
        .find(|i| *i > cursor)
        .unwrap_or(text.len())
}

fn word_left(text: &str, cursor: usize) -> usize {
    let mut i = cursor;
    for (start, g) in yute::ui::text::grapheme_indices(&text[..cursor]).rev() {
        if !g.chars().all(char::is_whitespace) {
            break;
        }
        i = start;
    }
    for (start, g) in yute::ui::text::grapheme_indices(&text[..i]).rev() {
        if g.chars().all(char::is_whitespace) {
            break;
        }
        i = start;
    }
    i
}

fn word_right(text: &str, cursor: usize) -> usize {
    let mut i = cursor;
    for (off, g) in yute::ui::text::grapheme_indices(&text[cursor..]) {
        if g.chars().all(char::is_whitespace) {
            break;
        }
        i = cursor + off + g.len();
    }
    for g in yute::ui::text::graphemes(&text[i..]) {
        if !g.chars().all(char::is_whitespace) {
            break;
        }
        i += g.len();
    }
    i
}

fn search_selection(app: &App) -> Option<std::ops::Range<usize>> {
    let text = &app.search_input;
    let a = input_boundary(text, app.search_anchor?);
    let c = input_boundary(text, app.input_cursor.unwrap_or(text.len()));
    (a != c).then_some(a.min(c)..a.max(c))
}

fn search_changed(app: &mut App) {
    app.search_history.reset();
    app.search_notice = None;
    app.suggestion_index = None;
    app.completion_base = None;
    app.completion_index = 0;
}

fn clean_paste(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let ch = if ch.is_whitespace() && ch.is_control() {
            ' '
        } else if ch.is_control() {
            continue;
        } else {
            ch
        };
        if out.len() + ch.len_utf8() > limit {
            break;
        }
        out.push(ch);
    }
    out
}

pub(crate) fn insert_pasted_text(app: &mut App, value: &str) -> bool {
    if !matches!(
        app.focus,
        Focus::SearchInput | Focus::CommandLine | Focus::CommentInput
    ) {
        return false;
    }
    let selection = if app.focus == Focus::SearchInput {
        search_selection(app)
    } else {
        None
    };
    let text = match app.focus {
        Focus::SearchInput => &mut app.search_input,
        Focus::CommandLine => &mut app.cmd_input,
        _ => &mut app.comment_input,
    };
    let cursor = input_boundary(text, app.input_cursor.unwrap_or(text.len()));
    let range = selection.unwrap_or(cursor..cursor);
    let value = clean_paste(
        value,
        MAX_INPUT_BYTES.saturating_sub(text.len() - range.len()),
    );
    if value.is_empty() {
        return false;
    }
    let start = range.start;
    text.replace_range(range, &value);
    // Combining marks can merge with an adjacent grapheme. Move to its end.
    let end = start + value.len();
    app.input_cursor = Some(if input_boundary(text, end) == end {
        end
    } else {
        next_boundary(text, end)
    });
    app.search_anchor = None;
    if app.focus == Focus::SearchInput {
        search_changed(app);
    } else {
        app.command_history.reset();
        app.completion_base = None;
        app.completion_index = 0;
        app.suggestion_index = None;
    }
    true
}

async fn clipboard_read() -> anyhow::Result<String> {
    use tokio::io::AsyncReadExt;
    let (program, args) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-paste", vec!["--no-newline", "--type", "text"])
    } else {
        ("xclip", vec!["-selection", "clipboard", "-o"])
    };
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let mut data = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("Clipboard pipe unavailable"))?
            .take(65537)
            .read_to_end(&mut data)
            .await?;
        anyhow::ensure!(data.len() <= 65536, "Clipboard too large");
        anyhow::ensure!(child.wait().await?.success(), "Clipboard unavailable");
        Ok(String::from_utf8(data)?)
    })
    .await
    .map_err(|_| anyhow::anyhow!("Clipboard timed out"))?
}

pub(crate) async fn handle_search_clipboard(
    app: &mut App,
    key: crossterm::event::KeyEvent,
) -> bool {
    use crossterm::event::KeyModifiers as M;
    let ctrl = key.modifiers.contains(M::CONTROL);
    let shift = key.modifiers.contains(M::SHIFT);
    let alt = key.modifiers.contains(M::ALT);
    let paste = !alt
        && ((ctrl && matches!(key.code, KeyCode::Char('v' | 'V')))
            || (shift && key.code == KeyCode::Insert));
    let copy = !alt
        && ((ctrl && matches!(key.code, KeyCode::Char('c' | 'C')))
            || (ctrl && key.code == KeyCode::Insert));
    let cut = ctrl && !alt && matches!(key.code, KeyCode::Char('x' | 'X'));
    if paste {
        match clipboard_read().await {
            Ok(text) => {
                if insert_pasted_text(app, &text) {
                    app.search_notice = Some("Pasted");
                }
            }
            Err(_) => app.search_notice = Some("Clipboard unavailable"),
        }
    } else if copy || cut {
        let range = search_selection(app).unwrap_or(0..app.search_input.len());
        if !range.is_empty() {
            let value = app.search_input[range.clone()].to_owned();
            match tokio::time::timeout(std::time::Duration::from_secs(1), write_clipboard(&value))
                .await
            {
                Ok(Ok(())) => {
                    if cut {
                        app.search_input.replace_range(range.clone(), "");
                        app.input_cursor = Some(input_boundary(&app.search_input, range.start));
                        app.search_anchor = None;
                        search_changed(app);
                    }
                    app.search_notice = Some(if cut { "Cut" } else { "Copied" });
                }
                _ => app.search_notice = Some("Clipboard unavailable"),
            }
        }
    } else {
        return false;
    }
    true
}

pub(crate) fn edit_search(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    use crossterm::event::KeyModifiers as M;
    let ctrl = key.modifiers.contains(M::CONTROL);
    let alt = key.modifiers.contains(M::ALT);
    let shift = key.modifiers.contains(M::SHIFT);
    let c = key.code;
    let text = &app.search_input;
    let cursor = input_boundary(text, app.input_cursor.unwrap_or(text.len()));
    let selection = search_selection(app);
    if ctrl && shift && matches!(c, KeyCode::Char('a' | 'A')) {
        app.search_anchor = Some(0);
        app.input_cursor = Some(text.len());
        search_changed(app);
        return true;
    }
    let movement = match c {
        KeyCode::Left => Some(if ctrl || alt {
            word_left(text, cursor)
        } else if !shift {
            selection
                .as_ref()
                .map(|r| r.start)
                .unwrap_or_else(|| previous_boundary(text, cursor))
        } else {
            previous_boundary(text, cursor)
        }),
        KeyCode::Right => Some(if ctrl || alt {
            word_right(text, cursor)
        } else if !shift {
            selection
                .as_ref()
                .map(|r| r.end)
                .unwrap_or_else(|| next_boundary(text, cursor))
        } else {
            next_boundary(text, cursor)
        }),
        KeyCode::Home => Some(0),
        KeyCode::End => Some(text.len()),
        KeyCode::Char('a' | 'A') if ctrl => Some(0),
        KeyCode::Char('e' | 'E') if ctrl => Some(text.len()),
        KeyCode::Char('b' | 'B') if ctrl => Some(previous_boundary(text, cursor)),
        KeyCode::Char('f' | 'F') if ctrl => Some(next_boundary(text, cursor)),
        KeyCode::Char('b' | 'B') if alt => Some(word_left(text, cursor)),
        KeyCode::Char('f' | 'F') if alt => Some(word_right(text, cursor)),
        _ => None,
    };
    if let Some(next) = movement {
        app.search_anchor = if shift {
            Some(app.search_anchor.unwrap_or(cursor))
        } else {
            None
        };
        app.input_cursor = Some(next);
        search_changed(app);
        return true;
    }
    let deletion = match c {
        KeyCode::Backspace => Some(
            if ctrl || alt {
                word_left(text, cursor)
            } else {
                previous_boundary(text, cursor)
            }..cursor,
        ),
        KeyCode::Delete => Some(
            cursor..if ctrl || alt {
                word_right(text, cursor)
            } else {
                next_boundary(text, cursor)
            },
        ),
        KeyCode::Char('h' | 'H') if ctrl => Some(previous_boundary(text, cursor)..cursor),
        KeyCode::Char('w' | 'W') if ctrl => Some(word_left(text, cursor)..cursor),
        KeyCode::Char('u' | 'U') if ctrl => Some(0..cursor),
        KeyCode::Char('k' | 'K') if ctrl => Some(cursor..text.len()),
        KeyCode::Char('d' | 'D') if ctrl => Some(cursor..next_boundary(text, cursor)),
        KeyCode::Char('d' | 'D') if alt => Some(cursor..word_right(text, cursor)),
        _ => None,
    };
    if let Some(range) = deletion {
        let range = selection.unwrap_or(range);
        let start = range.start;
        app.search_input.replace_range(range, "");
        app.input_cursor = Some(input_boundary(&app.search_input, start));
        app.search_anchor = None;
        search_changed(app);
        return true;
    }
    if let KeyCode::Char(ch) = c {
        if !ctrl && !alt && !ch.is_control() && !(0xe000..=0xf8ff).contains(&(ch as u32)) {
            let mut buf = [0; 4];
            return insert_pasted_text(app, ch.encode_utf8(&mut buf));
        }
    }
    false
}

pub(crate) async fn write_clipboard(text: &str) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    let (program, args) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-copy", vec!["--type", "text/plain;charset=utf-8"])
    } else {
        ("xclip", vec!["-selection", "clipboard"])
    };
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).await?;
    }
    anyhow::ensure!(child.wait().await?.success(), "Clipboard unavailable");
    Ok(())
}

/// Only visible prompt state matters for a search-only edit.
#[derive(PartialEq, Eq)]
pub(crate) struct Snapshot {
    input: String,
    cursor: Option<usize>,
    anchor: Option<usize>,
    history_len: usize,
    history_selected: Option<usize>,
    notice: Option<&'static str>,
    which_key: bool,
}

pub(crate) fn snapshot(app: &App) -> Snapshot {
    Snapshot {
        input: app.search_input.clone(),
        cursor: app.input_cursor,
        anchor: app.search_anchor,
        history_len: app.search_history.len(),
        history_selected: app.search_history.selected_index(),
        notice: app.search_notice,
        which_key: app.which_key,
    }
}
