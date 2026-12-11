use crate::app::App;
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use yute_core::oauth::{CancellationToken, LoginEvent};

pub struct LoginModal {
    pub cancelled: CancellationToken,
    code: String,
    url: String,
    remaining: u64,
    qr: Option<qrcode::QrCode>,
}
impl LoginModal {
    pub fn new(cancelled: CancellationToken) -> Self {
        Self {
            cancelled,
            code: String::new(),
            url: String::new(),
            remaining: 0,
            qr: None,
        }
    }
    pub fn update(&mut self, event: LoginEvent) {
        match event {
            LoginEvent::Code {
                user_code,
                verification_url,
                expires_in,
            } => {
                self.code = user_code;
                self.qr = qrcode::QrCode::new(verification_url.as_bytes()).ok();
                self.url = verification_url;
                self.remaining = expires_in;
            }
            LoginEvent::Remaining(seconds) => self.remaining = seconds,
        }
    }
}
pub fn qr_text(url: &str) -> String {
    let Ok(qr) = qrcode::QrCode::new(url.as_bytes()) else {
        return String::new();
    };
    let modules = qr.width() + 8;
    qr_cells(&qr, modules, modules.div_ceil(2))
}

// The terminal's physical cells may be much taller than twice their width.
// Resample the complete QR (including the four-module quiet zone) into a
// square in physical pixels; never downsample below one sample per module.
fn qr_cells(qr: &qrcode::QrCode, cols: usize, rows: usize) -> String {
    let modules = qr.width() + 8;
    let dark = |x: usize, y: usize| {
        let x = x * modules / cols;
        let y = y * modules / (rows * 2);
        x >= 4
            && y >= 4
            && x < modules - 4
            && y < modules - 4
            && qr[(x - 4, y - 4)] == qrcode::Color::Dark
    };
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| match (dark(col, row * 2), dark(col, row * 2 + 1)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    _ => ' ',
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn square_geometry(
    modules: usize,
    width: u16,
    height: u16,
    cell_w: f32,
    cell_h: f32,
) -> Option<(u16, u16)> {
    let (cw, ch) = if cell_w.is_finite() && cell_h.is_finite() && cell_w > 0.0 && cell_h > 0.0 {
        (cell_w, cell_h)
    } else {
        (1.0, 2.0)
    };
    let rows = ((f32::from(width) * cw / ch).floor() as u16).min(height);
    let cols = ((f32::from(rows) * ch / cw).round() as u16).min(width);
    (usize::from(cols) >= modules && usize::from(rows) * 2 >= modules).then_some((cols, rows))
}

pub fn modal_area(app: &App, area: Rect) -> Option<Rect> {
    app.login_modal.as_ref()?;
    let width = area.width.saturating_sub(4).min(64);
    let height = area.height.saturating_sub(2).min(29);
    Some(Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    ))
}
pub fn render(f: &mut Frame, app: &App) {
    let (Some(modal), Some(area)) = (&app.login_modal, modal_area(app, f.area())) else {
        return;
    };
    f.render_widget(Clear, area);
    let block = Block::default()
        .title(" YouTube TV sign-in ")
        .borders(Borders::ALL)
        .border_style(app.theme.style("accent"))
        .style(Style::default().bg(app.theme.bg));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if modal.code.is_empty() {
        f.render_widget(Paragraph::new("Requesting code…\nEsc to cancel"), inner);
        return;
    }
    let lines = vec![
        Line::from(modal.url.clone()),
        Line::from(Span::styled(
            modal.code.clone(),
            app.theme.style("accent").add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "Expires in {}:{:02} · Esc cancel",
            modal.remaining / 60,
            modal.remaining % 60
        )),
    ];
    f.render_widget(
        Paragraph::new(lines),
        Rect::new(
            inner.x + 1,
            inner.y,
            inner.width.saturating_sub(2),
            3.min(inner.height),
        ),
    );
    if let Some((qr, (cols, rows))) = modal.qr.as_ref().and_then(|qr| {
        square_geometry(
            qr.width() + 8,
            inner.width,
            inner.height.saturating_sub(4),
            app.cell_w_px,
            app.cell_h_px,
        )
        .map(|size| (qr, size))
    }) {
        let text = qr_cells(qr, usize::from(cols), usize::from(rows));
        f.render_widget(
            Paragraph::new(text).style(crate::theme::qr_style()),
            Rect::new(
                inner.x + (inner.width - cols) / 2,
                inner.y + 4 + (inner.height - 4 - rows) / 2,
                cols,
                rows,
            ),
        );
    } else if inner.height > 4 {
        f.render_widget(Paragraph::new("Open the address above on another device.\nEnlarge this terminal to see the QR code.").wrap(ratatui::widgets::Wrap{trim:true}),Rect::new(inner.x+1,inner.y+4,inner.width.saturating_sub(2),inner.height-4));
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn physical_qr_is_square_and_small_terminal_falls_back() {
        let (cols, rows) = super::square_geometry(37, 62, 23, 11., 29.).unwrap();
        assert!((f32::from(cols) * 11. - f32::from(rows) * 29.).abs() <= 11.);
        assert!(super::square_geometry(37, 20, 10, 11., 29.).is_none());
    }
    // Optional host integration test; no decoder is required to build or run Yute.
    #[test]
    #[ignore = "requires zbarimg installed on the test host"]
    fn square_qr_decodes_at_terminal_cell_ratios() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let url = "https://www.google.com/device";
        let qr = qrcode::QrCode::new(url.as_bytes()).unwrap();
        for (cw, ch) in [(11usize, 29usize), (8, 16), (15, 38)] {
            let (cols, rows) =
                super::square_geometry(qr.width() + 8, 62, 23, cw as f32, ch as f32).unwrap();
            let text = super::qr_cells(&qr, usize::from(cols), usize::from(rows));
            let (w, h) = (usize::from(cols) * cw, usize::from(rows) * ch);
            let mut pixels = vec![255u8; w * h];
            for (row, line) in text.lines().enumerate() {
                for (col, glyph) in line.chars().enumerate() {
                    for dy in 0..ch {
                        let black = glyph == '█'
                            || (glyph == '▀' && dy < ch / 2)
                            || (glyph == '▄' && dy >= ch / 2);
                        if black {
                            pixels[(row * ch + dy) * w + col * cw
                                ..(row * ch + dy) * w + (col + 1) * cw]
                                .fill(0);
                        }
                    }
                }
            }
            let mut proc = Command::new("zbarimg")
                .args(["--quiet", "--raw", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut stdin = proc.stdin.take().unwrap();
            write!(stdin, "P5\n{w} {h}\n255\n").unwrap();
            stdin.write_all(&pixels).unwrap();
            drop(stdin);
            let out = proc.wait_with_output().unwrap();
            assert!(out.status.success(), "QR decode failed at {cw}x{ch}");
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), url);
        }
    }
    #[test]
    fn qr_has_quiet_zone_and_half_block_modules() {
        let qr = super::qr_text("https://youtube.com/activate");
        assert!(qr.lines().next().unwrap().trim().is_empty());
        assert!(qr.contains('▀') || qr.contains('▄'));
    }
}
