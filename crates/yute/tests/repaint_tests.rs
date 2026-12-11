use std::io::{self, Write};
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};

use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};
use unicode_width::UnicodeWidthStr;
use yute::app::{App, Focus, Screen};
use yute::backend::models::{Card, LiveState, VideoCard};
use yute::config::Config;
use yute::ui;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);
impl Capture {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}
impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn app() -> App {
    let mut config = Config::default();
    config.general.graphics = "none".into();
    config.ui.action_bar = "off".into();
    config.grid.density = "compact".into();
    let mut app = App::new(config, ratatui_image::picker::Picker::halfblocks());
    app.screen = Screen::Home;
    app.sidebar_expanded = false;
    let titles = [
        "Hollywood repaint correctness",
        "ज्ञान यात्रा हिन्दी परीक्षण",
        "Gaming 🎮 clips and emoji 🔥",
        "Linux kernel internals",
        "Rust mutex ownership guide",
    ];
    for i in 0..40 {
        app.items.push(Card::Video(VideoCard {
            id: format!("repaint-{i:02}"),
            title: format!("{} #{i}", titles[i % titles.len()]),
            channel: if i % 3 == 0 {
                "ज्ञान विज्ञान"
            } else {
                "Channel Name"
            }
            .into(),
            channel_id: Some(format!("UC-repaint-{i:02}")),
            verified: i % 4 == 0,
            duration: Some(format!("{}:{:02}", 3 + i % 9, i % 60)),
            views: Some(format!("{}K views", 10 + i)),
            published: Some(format!("{} days ago", 1 + i % 9)),
            thumb_url: String::new(),
            progress_pct: (i % 5 == 0).then_some(37),
            live: LiveState::None,
            badges: Vec::new(),
            resume_time_sec: None,
        }));
    }
    app
}

fn buffer_row(expected: &Buffer, y: u16, width: u16) -> String {
    let mut row = String::new();
    let mut x = 0u16;
    while x < width {
        let symbol = expected[(x, y)].symbol();
        row.push_str(symbol);
        x = x.saturating_add(symbol.width().max(1) as u16);
    }
    row.trim_end_matches(' ').to_string()
}

fn assert_screen_matches(
    parser: &vt100::Parser,
    expected: &Buffer,
    width: u16,
    height: u16,
    step: &str,
) {
    for y in 0..height {
        let want_row = buffer_row(expected, y, width);
        let got_row = parser.screen().contents_between(y, 0, y, width);
        let got_row = got_row.trim_end_matches(' ');
        assert_eq!(got_row, want_row, "{step}: rendered row mismatch at y={y}");

        // Keep an exact per-cell check for ASCII cells. Complex scripts can be
        // segmented differently by a terminal emulator while still producing
        // the same rendered row (for example ज्ञा may occupy two terminal cells).
        let mut x = 0u16;
        while x < width {
            let want = expected[(x, y)].symbol();
            let cell_width = want.width().max(1) as u16;
            if want.is_ascii() {
                let got = parser
                    .screen()
                    .cell(y, x)
                    .map(|cell| cell.contents())
                    .unwrap_or("");
                if want == " " {
                    assert!(
                        got.is_empty() || got == " ",
                        "{step}: stale ASCII cell at {x},{y}: got {got:?}"
                    );
                } else {
                    assert_eq!(got, want, "{step}: ASCII cell mismatch at {x},{y}");
                }
            }
            x = x.saturating_add(cell_width);
        }
    }
}

fn draw_and_replay(
    terminal: &mut Terminal<CrosstermBackend<Capture>>,
    capture: &Capture,
    parser: &mut vt100::Parser,
    app: &mut App,
    width: u16,
    height: u16,
    step: &str,
) -> Vec<u8> {
    let intended = std::cell::RefCell::new(None);
    let _completed = terminal
        .draw(|frame| {
            ui::draw(frame, app);
            *intended.borrow_mut() = Some(frame.buffer_mut().clone());
            yute::ui::text::position_risky(frame.buffer_mut());
        })
        .unwrap();
    let expected = intended.into_inner().expect("intended frame");
    let bytes = capture.take();
    parser.process(&bytes);
    assert_screen_matches(parser, &expected, width, height, step);
    bytes
}

#[test]
fn emitted_terminal_bytes_repaint_exactly_after_navigation_resize_and_overlays() {
    let capture = Capture::default();
    let backend = CrosstermBackend::new(capture.clone());
    let mut width = 135u16;
    let mut height = 32u16;
    let mut terminal = Terminal::with_options(
        backend,
        TerminalOptions {
            viewport: Viewport::Fixed(Rect::new(0, 0, width, height)),
        },
    )
    .unwrap();
    let mut parser = vt100::Parser::new(
        NonZeroU16::new(height).unwrap(),
        NonZeroU16::new(width).unwrap(),
        0,
    );
    let mut app = app();

    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "initial",
    );

    app.selected_index = 1;
    let movement = draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "selection move",
    );
    assert!(
        !movement.windows(3).any(|w| w == b"\x1b_G"),
        "selection-only movement emitted Kitty image commands"
    );
    assert!(
        !movement.windows(2).any(|w| w == b"\x1bP"),
        "selection-only movement emitted sixel image commands"
    );

    app.selected_index = 17;
    app.scroll_row = 2;
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "scroll",
    );

    app.confirming_quit = true;
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "overlay open",
    );
    app.confirming_quit = false;
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "overlay close",
    );

    app.sidebar_expanded = true;
    app.focus = Focus::Sidebar;
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "sidebar open",
    );
    app.sidebar_expanded = false;
    app.focus = Focus::Content;
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "sidebar close",
    );

    width = 100;
    height = 28;
    terminal.resize(Rect::new(0, 0, width, height)).unwrap();
    parser.set_size(
        NonZeroU16::new(height).unwrap(),
        NonZeroU16::new(width).unwrap(),
    );
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "resize narrow",
    );

    width = 160;
    height = 40;
    terminal.resize(Rect::new(0, 0, width, height)).unwrap();
    parser.set_size(
        NonZeroU16::new(height).unwrap(),
        NonZeroU16::new(width).unwrap(),
    );
    draw_and_replay(
        &mut terminal,
        &capture,
        &mut parser,
        &mut app,
        width,
        height,
        "resize wide",
    );
}
