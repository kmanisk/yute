use ratatui::buffer::CellWidth;
use ratatui::style::Style;
use ratatui::text::Span;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    OnceLock, RwLock,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WidthModel {
    #[default]
    Native,
    Cluster,
    Wcwidth,
}
static MODEL: AtomicU8 = AtomicU8::new(0);
static FAILED: OnceLock<RwLock<Vec<String>>> = OnceLock::new();
static TOGGLED: OnceLock<RwLock<Option<String>>> = OnceLock::new();
pub fn set_capabilities(model: WidthModel, failed: Vec<String>) {
    MODEL.store(model as u8, Ordering::Relaxed);
    *FAILED.get_or_init(Default::default).write().unwrap() = failed;
}
pub fn model() -> WidthModel {
    match MODEL.load(Ordering::Relaxed) {
        1 => WidthModel::Cluster,
        2 => WidthModel::Wcwidth,
        _ => WidthModel::Native,
    }
}
pub fn width_with(text: &str, model: WidthModel) -> usize {
    text.graphemes(true)
        .map(|g| match model {
            WidthModel::Native => unicode_width::UnicodeWidthStr::width(g),
            WidthModel::Cluster => g
                .chars()
                .map(|c| c.width().unwrap_or(0))
                .sum::<usize>()
                .min(2),
            WidthModel::Wcwidth => g.chars().map(|c| c.width().unwrap_or(0)).sum(),
        })
        .sum()
}
pub trait DisplayWidth {
    fn width(&self) -> usize;
}
impl<T: AsRef<str> + ?Sized> DisplayWidth for T {
    fn width(&self) -> usize {
        width_with(self.as_ref(), model())
    }
}
pub fn graphemes(text: &str) -> impl Iterator<Item = &str> {
    text.graphemes(true)
}
pub fn grapheme_indices(text: &str) -> impl DoubleEndedIterator<Item = (usize, &str)> {
    text.grapheme_indices(true)
}
pub fn toggle_selected(text: &str) {
    let mut selected = TOGGLED.get_or_init(Default::default).write().unwrap();
    *selected = if selected.as_deref() == Some(text) {
        None
    } else {
        Some(text.into())
    };
}
pub fn script(c: char) -> &'static str {
    match c as u32 {
        0x0900..=0x097f => "hi",
        0x0400..=0x052f => "ru",
        0x0370..=0x03ff => "el",
        0x3040..=0x309f => "hiragana",
        0x30a0..=0x30ff => "katakana",
        0x4e00..=0x9fff => "zh",
        0xac00..=0xd7af => "ko",
        0x0e00..=0x0e7f => "th",
        0x0b80..=0x0bff => "ta",
        0x0980..=0x09ff => "bn",
        0x0600..=0x06ff => "ar",
        0x0590..=0x05ff => "he",
        0x1f000..=0x1faff | 0xfe0f => "emoji",
        _ => "latin",
    }
}
pub fn display(text: &str, policy: &str) -> String {
    let failed = FAILED.get_or_init(Default::default).read().unwrap();
    let transliterate = policy == "transliterate"
        || (policy == "auto" && text.chars().any(|c| failed.iter().any(|s| s == script(c))));
    if transliterate {
        return deunicode::deunicode(text);
    }
    let bidi = unicode_bidi::BidiInfo::new(text, None);
    bidi.paragraphs
        .iter()
        .map(|p| bidi.reorder_line(p, p.range.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}
thread_local! { static TITLE_RECTS: std::cell::RefCell<Vec<ratatui::layout::Rect>> = const {std::cell::RefCell::new(Vec::new())}; }
pub fn begin_frame() {
    TITLE_RECTS.with(|r| r.borrow_mut().clear());
}
pub fn fill_title_rect(f: &mut ratatui::Frame, area: ratatui::layout::Rect, style: Style) {
    f.buffer_mut().set_style(area, style);
    TITLE_RECTS.with(|r| r.borrow_mut().push(area));
}
fn mark_forced_trailing(buffer: &mut ratatui::buffer::Buffer, x: u16, y: u16, width: u16) {
    use ratatui::buffer::CellDiffOption;
    for dx in 1..width {
        let tx = x.saturating_add(dx);
        if tx < buffer.area.right() {
            // The lead ForcedWidth cell prevents these cells from being emitted
            // in this frame. AlwaysUpdate is retained in the previous buffer so
            // a later narrow/blank replacement differs and Ratatui emits an
            // explicit clear for every trailing terminal column.
            buffer[(tx, y)].set_diff_option(CellDiffOption::AlwaysUpdate);
        }
    }
}

/// Paint the entire title background separately from cluster placement.
pub fn title(
    f: &mut ratatui::Frame,
    lines: Vec<String>,
    area: ratatui::layout::Rect,
    style: Style,
) {
    f.render_widget(ratatui::widgets::Block::default().style(style), area);
    for (row, line) in lines.iter().take(area.height as usize).enumerate() {
        let mut x = area.x;
        for g in graphemes(line) {
            let w = g.width().max(1).min(u16::MAX as usize) as u16;
            if x + w > area.right() {
                break;
            }
            let y = area.y + row as u16;
            f.buffer_mut()[(x, y)]
                .set_symbol(g)
                .set_style(style)
                .set_diff_option(ratatui::buffer::CellDiffOption::ForcedWidth(
                    std::num::NonZeroU16::new(w).unwrap(),
                ));
            mark_forced_trailing(f.buffer_mut(), x, y, w);
            x += w;
        }
    }
    fill_title_rect(f, area, style);
}
/// Keep terminal shaping from moving subsequent text or borders. Only risky
/// clusters use raw anchors; ordinary text remains normal Ratatui diff output.
pub fn position_risky(buffer: &mut ratatui::buffer::Buffer) {
    use ratatui::buffer::CellDiffOption;
    // Title backgrounds are already represented in Ratatui's buffer. Do not
    // inject a raw whole-row clear here: that can erase unchanged cells outside
    // a newly opened overlay, and Ratatui will legitimately skip repainting
    // those unchanged cells. Risky clusters below are anchored individually.
    TITLE_RECTS.with(|r| r.borrow_mut().clear());
    let right = buffer.area.right();
    for y in buffer.area.top()..buffer.area.bottom() {
        for x in buffer.area.left()..buffer.area.right() {
            let s = buffer[(x, y)].symbol().to_string();
            if s.contains('\x1b')
                || !s.chars().any(|c| {
                    matches!(script(c), "hi" | "ta" | "bn" | "th" | "ar" | "he" | "emoji")
                        || matches!(c as u32, 0x0300..=0x036f)
                })
            {
                continue;
            }
            let w = buffer[(x, y)].cell_width().max(1).min(right - x);
            let symbol = format!("\x1b7\x1b[{};{}H{s}\x1b8\x1b[{w}C", y + 1, x + 1);
            buffer[(x, y)]
                .set_symbol(&symbol)
                .set_diff_option(CellDiffOption::ForcedWidth(
                    std::num::NonZeroU16::new(w).unwrap(),
                ));
            mark_forced_trailing(buffer, x, y, w);
        }
    }
}

pub fn is_emoji(c: char) -> bool {
    matches!(c,
        '\u{1F600}'..='\u{1F64F}' // Emoticons
        | '\u{1F300}'..='\u{1F5FF}' // Misc Symbols and Pictographs
        | '\u{1F680}'..='\u{1F6FF}' // Transport and Map
        | '\u{1F700}'..='\u{1F77F}' // Alchemical Symbols
        | '\u{1F780}'..='\u{1F7FF}' // Geometric Shapes Extended
        | '\u{1F800}'..='\u{1F8FF}' // Supplemental Arrows-C
        | '\u{1F900}'..='\u{1F9FF}' // Supplemental Symbols and Pictographs
        | '\u{1FA00}'..='\u{1FA6F}' // Chess Symbols
        | '\u{1FA70}'..='\u{1FAFF}' // Symbols and Pictographs Extended-A
        | '\u{2600}'..='\u{26FF}'   // Misc Symbols
        | '\u{2700}'..='\u{27BF}'   // Dingbats
        | '\u{FE00}'..='\u{FE0F}'   // Variation Selectors
    )
}

pub fn strip_emojis(s: &str) -> String {
    s.chars().filter(|c| !is_emoji(*c)).collect()
}

pub fn sanitize_title(title: &str, strip_emoji: bool) -> String {
    let mut base = if strip_emoji {
        strip_emojis(title)
    } else {
        title.to_string()
    };

    // Collapse whitespace
    base = base.split_whitespace().collect::<Vec<_>>().join(" ");

    // Check for trailing run of 2+ hashtags (e.g. "Title #shorts #gaming")
    let words: Vec<&str> = base.split_whitespace().collect();
    let mut trailing_hash_count = 0;
    for w in words.iter().rev() {
        if w.starts_with('#') {
            trailing_hash_count += 1;
        } else {
            break;
        }
    }

    if trailing_hash_count >= 2 {
        let keep_len = words.len().saturating_sub(trailing_hash_count);
        base = words[..keep_len].join(" ");
    }

    // Strip trailing '|', '-', '—', '\', ':' and spaces
    let mut trimmed = base.trim();
    loop {
        let before = trimmed;
        trimmed = trimmed
            .trim_end_matches('|')
            .trim_end_matches('-')
            .trim_end_matches('—')
            .trim_end_matches('\\')
            .trim_end_matches(':')
            .trim();
        if trimmed == before {
            break;
        }
    }

    trimmed.to_string()
}

pub fn complex_width(text: &str, width: usize) -> usize {
    if text.chars().any(|c| matches!(c as u32, 0x0900..=0x0dff)) {
        width.saturating_sub(1)
    } else {
        width
    }
}
pub fn title_for(title: &str, config: &crate::config::Config) -> String {
    title_with_policy(title, config, &config.text.scripts)
}
pub fn title_for_card(title: &str, config: &crate::config::Config, id: &str) -> String {
    let toggle = TOGGLED
        .get_or_init(Default::default)
        .read()
        .unwrap()
        .as_deref()
        == Some(id);
    if !toggle {
        return title_for(title, config);
    }
    let failed = FAILED.get_or_init(Default::default).read().unwrap();
    let automatic = config.text.scripts == "transliterate"
        || (config.text.scripts == "auto"
            && title.chars().any(|c| failed.iter().any(|s| s == script(c))));
    drop(failed);
    title_with_policy(
        title,
        config,
        if automatic { "native" } else { "transliterate" },
    )
}
fn title_with_policy(title: &str, config: &crate::config::Config, scripts: &str) -> String {
    let policy = if config.strip_emoji() && config.text.emoji == "auto" {
        "strip"
    } else {
        config.text.emoji.as_str()
    };
    let title = display(title, scripts);
    let mut safe = String::new();
    for g in title.graphemes(true) {
        let emoji =
            g.chars().any(|c| matches!(c as u32, 0x1f000..=0x1faff)) || g.contains('\u{fe0f}');
        match policy {
            "strip" if emoji => (),
            "auto"
                if emoji
                    && (g.contains('\u{200d}')
                        || g.contains('\u{fe0f}')
                        || g.chars().any(|c| matches!(c as u32, 0x1f1e6..=0x1f1ff))) =>
            {
                safe.push('*')
            }
            _ => safe.push_str(g),
        }
    }
    sanitize_title(&safe, false)
}
pub fn wrap_and_truncate_title(
    clean_title: &str,
    max_width: usize,
    max_lines: usize,
) -> Vec<String> {
    let max_width = complex_width(clean_title, max_width);
    if max_width == 0 || max_lines == 0 {
        return vec![];
    }
    let text = clean_title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut remaining = text.as_str();
    let mut lines = vec![];
    while !remaining.is_empty() && lines.len() < max_lines {
        if remaining.width() <= max_width {
            lines.push(remaining.into());
            break;
        }
        if lines.len() + 1 == max_lines {
            lines.push(truncate_str(remaining, max_width));
            break;
        }
        let mut width = 0;
        let mut end = 0;
        for (offset, g) in remaining.grapheme_indices(true) {
            if width + g.width() > max_width {
                break;
            }
            width += g.width();
            end = offset + g.len();
        }
        if end == 0 {
            lines.push("…".into());
            break;
        }
        let split = remaining[..end]
            .rfind(' ')
            .filter(|i| *i > 0)
            .unwrap_or(end);
        lines.push(remaining[..split].trim_end().into());
        remaining = remaining[split..].trim_start();
    }
    lines
}

/// Preserve YouTube's localized/abbreviated text; compact plain numeric counts.
pub fn compact_views(input: &str) -> String {
    let input = input.trim();
    let number = input
        .strip_suffix(" views")
        .or_else(|| input.strip_suffix(" view"))
        .unwrap_or(input);
    // TV search uses localized English magnitudes rather than raw counts.
    for (word, suffix) in [(" thousand", "K"), (" million", "M"), (" billion", "B")] {
        if let Some(value) = number.strip_suffix(word) {
            if value
                .parse::<f64>()
                .is_ok_and(|n| n.is_finite() && n >= 0.0)
            {
                return format!("{value}{suffix} views");
            }
        }
    }
    if !number.chars().all(|c| c.is_ascii_digit() || c == ',') {
        return input.to_string();
    }
    let Ok(count) = number.replace(',', "").parse::<u64>() else {
        return input.to_string();
    };
    let (divisor, suffix) = if count >= 1_000_000_000 {
        (1_000_000_000.0, "B")
    } else if count >= 1_000_000 {
        (1_000_000.0, "M")
    } else if count >= 1_000 {
        (1_000.0, "K")
    } else {
        return format!("{count} views");
    };
    let value = format!("{:.1}", count as f64 / divisor);
    format!("{}{suffix} views", value.trim_end_matches(".0"))
}

pub fn format_meta_line(
    channel: &str,
    verified: bool,
    views: Option<&str>,
    published: Option<&str>,
    max_width: usize,
    secondary_style: Style,
) -> Vec<Span<'static>> {
    let clean_channel = if channel == "YouTube Shorts" || channel.eq_ignore_ascii_case("shorts") {
        ""
    } else {
        channel.trim()
    };
    let verified_mark = if verified { " [v]" } else { "" };
    let compact = views.map(compact_views);
    let views = compact
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let published = published.map(str::trim).filter(|value| {
        !value.is_empty() && !value.chars().all(|c| matches!(c, '•' | '·' | ' ' | '|'))
    });

    let metadata = [views, published]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let channel_label = if clean_channel.is_empty() {
        String::new()
    } else {
        format!("{clean_channel}{verified_mark}")
    };

    // Views and publication age are authoritative card metadata. Never discard
    // either merely to preserve the channel label: truncate the channel first,
    // then remove it entirely if necessary. Only when the metadata itself is
    // wider than the row do we truncate the complete metadata string.
    let text = if metadata.is_empty() {
        truncate_str(&channel_label, max_width)
    } else if channel_label.is_empty() {
        truncate_str(&metadata, max_width)
    } else {
        let separator_width = 3usize;
        let needed = channel_label.width() + separator_width + metadata.width();
        if needed <= max_width {
            format!("{channel_label} · {metadata}")
        } else {
            let channel_budget =
                max_width.saturating_sub(metadata.width().saturating_add(separator_width));
            if channel_budget >= 2 {
                let short_channel = truncate_str(&channel_label, channel_budget);
                format!("{short_channel} · {metadata}")
            } else {
                truncate_str(&metadata, max_width)
            }
        }
    };

    if text.is_empty() {
        Vec::new()
    } else {
        vec![Span::styled(text, secondary_style)]
    }
}

pub fn truncate_str(s: &str, max_width: usize) -> String {
    if s.width() <= max_width {
        return s.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    if max_width == 1 {
        return "…".to_string();
    }

    let target = max_width.saturating_sub(1);
    let mut res = String::new();
    let mut current_w = 0;
    for ch in s.graphemes(true) {
        let ch_w = ch.width();
        if current_w + ch_w <= target {
            res.push_str(ch);
            current_w += ch_w;
        } else {
            break;
        }
    }
    while res.chars().last().is_some_and(char::is_whitespace) {
        res.pop();
    }
    res.push('…');
    res
}

#[cfg(test)]
mod count_tests {
    #[test]
    fn plain_counts_are_compact_but_youtube_text_is_preserved() {
        for (input, expected) in [
            ("78000 views", "78K views"),
            ("10000000 views", "10M views"),
            ("142000 views", "142K views"),
            ("1,200,000 views", "1.2M views"),
            ("378 views", "378 views"),
            ("3.5M views", "3.5M views"),
            ("131 thousand views", "131K views"),
            ("2.3 million views", "2.3M views"),
            ("1 billion views", "1B views"),
            ("No views", "No views"),
        ] {
            assert_eq!(super::compact_views(input), expected);
        }
        let spans = super::format_meta_line(
            "",
            false,
            Some("78000 views"),
            Some("2 days ago"),
            40,
            ratatui::style::Style::default(),
        );
        assert_eq!(
            spans.iter().map(|s| s.content.as_ref()).collect::<String>(),
            "78K views · 2 days ago"
        );
    }
}

/// Lossless wrapping for bodies and diagnostics; no whitespace normalization.
pub fn wrap_lossless(text: &str, width: usize) -> Vec<&str> {
    if text.is_empty() {
        return vec![];
    }
    let mut lines = vec![];
    let mut start = 0;
    let mut used = 0;
    for (i, g) in grapheme_indices(text) {
        let w = g.width();
        if i > start && used + w > width {
            lines.push(&text[start..i]);
            start = i;
            used = 0;
        }
        used += w;
    }
    lines.push(&text[start..]);
    lines
}
#[cfg(test)]
mod terminal_tests {
    use super::*;
    const TEXTS: &[&str] = &[
        "रजनीकांत को पता चल गया इंडिया में 20 लाख करोड़ का काला धन है",
        "Привет, мир — как дела?",
        "日本語のタイトル ひらがな カタカナ",
        "안녕하세요",
        "中文标题",
        "ภาษาไทย",
        "தமிழ்",
        "বাংলা",
        "مرحبا بالعالم",
        "שלום עולם",
        "naïve cafe\u{301}",
        "\u{1f1ee}\u{1f1f3}\u{1f469}\u{200d}\u{1f4bb}\u{1f44d}\u{1f3fd}\u{2764}\u{fe0f}",
    ];
    #[test]
    fn wrapping_keeps_all_graphemes_and_ellipsis_fits() {
        for s in TEXTS {
            for w in [4, 8, 18, 30] {
                let lines = wrap_lossless(s, w);
                assert_eq!(lines.concat(), *s);
                for line in &lines {
                    assert!(line.width() <= w);
                }
                assert!(truncate_str(s, w).width() <= w);
                for line in wrap_and_truncate_title(s, w, 2) {
                    assert!(line.width() <= w);
                }
            }
        }
    }
    #[test]
    fn selected_rect_has_no_unstyled_continuation_cells() {
        use ratatui::{backend::TestBackend, layout::Rect, style::Modifier, Terminal};
        for s in TEXTS {
            let mut t = Terminal::new(TestBackend::new(48, 6)).unwrap();
            let style = Style::default().add_modifier(Modifier::REVERSED);
            let frame = t
                .draw(|f| {
                    title(
                        f,
                        wrap_and_truncate_title(s, 40, 2),
                        Rect::new(2, 2, 40, 2),
                        style,
                    )
                })
                .unwrap();
            for y in 2..4 {
                for x in 2..42 {
                    assert!(
                        frame.buffer[(x, y)].modifier.contains(Modifier::REVERSED),
                        "{s}: {x},{y}"
                    );
                }
            }
        }
    }
    #[test]
    fn text_width_is_only_owned_here() {
        fn scan(p: &std::path::Path) {
            for e in std::fs::read_dir(p).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    scan(&p);
                } else if p.extension().is_some_and(|e| e == "rs")
                    && p.file_name().unwrap() != "text.rs"
                {
                    let s = std::fs::read_to_string(&p).unwrap();
                    assert!(!s.contains("unicode_width::"), "{}", p.display());
                }
            }
        }
        scan(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    }
    #[test]
    fn explicit_cluster_position_keeps_following_border_intact() {
        let mut b = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 20, 2));
        b.set_string(1, 0, "क्ष", Style::default());
        b[(19, 0)].set_symbol("│");
        position_risky(&mut b);
        assert!(b[(1, 0)].symbol().contains("\x1b[1;2H"));
        assert_eq!(b[(19, 0)].symbol(), "│");
    }
    #[test]
    fn forced_width_trailing_cells_are_marked_for_future_clear() {
        use ratatui::buffer::CellDiffOption;
        let mut b = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 8, 1));
        let mut frame_like = b.clone();
        frame_like[(1, 0)]
            .set_symbol("ज्ञा")
            .set_diff_option(CellDiffOption::ForcedWidth(
                std::num::NonZeroU16::new(2).unwrap(),
            ));
        mark_forced_trailing(&mut frame_like, 1, 0, 2);
        assert_eq!(frame_like[(2, 0)].diff_option, CellDiffOption::AlwaysUpdate);
        b[(2, 0)].set_symbol(" ");
    }
}
