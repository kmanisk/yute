use crate::ui::text::DisplayWidth;
use crate::{
    app::{App, Focus},
    commands,
};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

pub fn render_input(f: &mut Frame, app: &App, area: Rect) {
    let (mode, prefix, text) = if app.focus == Focus::CommentInput {
        (
            if app.comment_draft.as_ref().is_some_and(|d| d.reply) {
                "REPLY"
            } else {
                "COMMENT"
            },
            "",
            app.comment_input.as_str(),
        )
    } else if app.focus == Focus::CommandLine {
        ("COMMAND", ":", app.cmd_input.as_str())
    } else {
        (
            if app.screen == crate::app::Screen::ChannelView && app.search_origin != Focus::Sidebar
            {
                "CHANNEL FILTER"
            } else {
                "SEARCH"
            },
            "/",
            app.search_input.as_str(),
        )
    };
    let label = format!(" {mode}  {prefix}");
    let label_width = (label.width() as u16).min(area.width);
    f.render_widget(
        Paragraph::new(label).style(app.theme.style("accent").add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y, label_width, area.height),
    );
    let hint = match app.focus {
        Focus::SearchInput => app
            .search_notice
            .unwrap_or("Enter search | Up/Down history | Esc cancel"),
        Focus::CommandLine => "Enter run · Esc cancel",
        _ => "",
    };
    let hint_width = if area.width >= 80 {
        hint.width().min(u16::MAX as usize) as u16
    } else {
        0
    };
    let hint_width = hint_width.min(area.width.saturating_sub(label_width + 20));
    let input = Rect::new(
        area.x + label_width,
        area.y,
        area.width
            .saturating_sub(label_width + hint_width + u16::from(hint_width > 0)),
        area.height,
    );
    if hint_width > 0 {
        f.render_widget(
            Paragraph::new(super::text::truncate_str(hint, hint_width as usize))
                .style(app.theme.style("text_dim")),
            Rect::new(area.right() - hint_width, area.y, hint_width, area.height),
        );
    }
    let requested = app.input_cursor.unwrap_or(text.len()).min(text.len());
    let boundary = super::text::grapheme_indices(text)
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .take_while(|offset| *offset <= requested)
        .last()
        .unwrap_or(0);
    // Window starts on a grapheme boundary; wide characters cannot be split.
    let cursor_width = text[..boundary].width();
    let desired = cursor_width.saturating_sub(input.width.saturating_sub(1) as usize);
    let mut start = 0;
    let mut skipped = 0;
    for (offset, g) in super::text::grapheme_indices(&text[..boundary]) {
        if skipped >= desired {
            break;
        }
        skipped += g.width();
        start = offset + g.len();
    }
    let selection = if app.focus == Focus::SearchInput {
        app.search_anchor.map(|a| a.min(boundary)..a.max(boundary))
    } else {
        None
    };
    let mut spans = Vec::new();
    let mut width = 0;
    for (offset, g) in super::text::grapheme_indices(&text[start..]) {
        let w = g.width();
        if width + w > input.width as usize {
            break;
        }
        width += w;
        let style = if selection
            .as_ref()
            .is_some_and(|r| r.contains(&(start + offset)))
        {
            app.theme.style("text").add_modifier(Modifier::REVERSED)
        } else {
            app.theme.style("text")
        };
        spans.push(Span::styled(g, style));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), input);
    if !input.is_empty() {
        f.set_cursor_position((
            input.x
                + text[start..boundary]
                    .width()
                    .min(input.width.saturating_sub(1) as usize) as u16,
            input.y,
        ));
    }
}

pub fn popup_area(app: &App, area: Rect) -> Option<Rect> {
    if app.which_key {
        let h = 7.min(area.height.saturating_sub(2));
        return Some(Rect::new(
            area.x,
            area.bottom().saturating_sub(h + 1),
            area.width.min(62),
            h,
        ));
    }
    if let Some(text) = &app.command_help {
        let width = area.width.saturating_sub(2).max(1);
        let lines = text
            .lines()
            .map(|line| line.width().max(1).div_ceil(width as usize))
            .sum::<usize>();
        let height = (lines + 2).min(area.height.saturating_sub(2) as usize) as u16;
        return Some(Rect::new(
            area.x + 1,
            area.bottom().saturating_sub(height + 1),
            width,
            height,
        ));
    }
    if app.focus == Focus::SearchInput
        && (app.search_input.is_empty() || app.search_history.is_browsing())
        && !app.search_history.is_empty()
    {
        let height =
            (app.search_history.len().min(7) as u16 + 2).min(area.height.saturating_sub(2));
        return Some(Rect::new(
            area.x + 1,
            area.bottom().saturating_sub(height + 1),
            area.width.saturating_sub(2).min(80),
            height,
        ));
    }
    if app.focus != Focus::CommandLine || app.cmd_input.is_empty() {
        return None;
    }
    let choices = app.command_choices();
    if choices.is_empty() || (choices.len() == 1 && choices[0] == app.cmd_input) {
        return None;
    }
    let height = (choices.len().min(5) as u16 * 2 + 2).min(area.height.saturating_sub(2));
    Some(Rect::new(
        area.x + 1,
        area.bottom().saturating_sub(height + 1),
        area.width.saturating_sub(2).min(80),
        height,
    ))
}

pub fn render_cmdline(f: &mut Frame, app: &App) {
    if app.which_key {
        if let Some(rect) = app.overlay_area {
            f.render_widget(Clear, rect);
            let lines = crate::keymap::G_BINDINGS
                .chunks(2)
                .map(|pair| {
                    pair.iter()
                        .map(|(key, _, name)| format!("{key} {name:<22}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("\n");
            f.render_widget(
                Paragraph::new(lines).style(app.theme.style("text").bg(app.theme.surface)),
                rect,
            );
        }
        return;
    }
    if let Some(text) = &app.command_help {
        let Some(rect) = app.overlay_area else {
            return;
        };
        f.render_widget(Clear, rect);
        f.render_widget(
            Paragraph::new(text.as_str())
                .wrap(ratatui::widgets::Wrap { trim: false })
                .style(app.theme.style("text").bg(app.theme.surface)),
            rect,
        );
        return;
    }
    if app.focus == Focus::SearchInput
        && (app.search_input.is_empty() || app.search_history.is_browsing())
        && !app.search_history.is_empty()
    {
        let Some(rect) = app.overlay_area else {
            return;
        };
        f.render_widget(Clear, rect);
        let block = Block::default()
            .title(" Recent searches - Delete removes ")
            .borders(Borders::ALL)
            .border_style(app.theme.style("accent"))
            .style(Style::default().bg(app.theme.surface));
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        let len = app.search_history.len();
        let selected = app.search_history.selected_index();
        // History is stored oldest-first. Anchor the newest page at the
        // bottom, next to the prompt; scroll toward older entries on Up.
        let visible = inner.height as usize;
        let start = history_window_start(len, visible, selected);
        let lines = app
            .search_history
            .entries()
            .enumerate()
            .skip(start)
            .take(visible)
            .map(|(index, entry)| {
                let style = if selected == Some(index) {
                    app.theme.style("selection").add_modifier(Modifier::BOLD)
                } else {
                    app.theme.style("text")
                };
                Line::from(Span::styled(
                    super::text::truncate_str(entry, inner.width as usize),
                    style,
                ))
            })
            .collect::<Vec<_>>();
        f.render_widget(Paragraph::new(lines), inner);
        return;
    }
    if app.focus != Focus::CommandLine || app.cmd_input.is_empty() {
        return;
    }
    let choices = app.command_choices();
    let Some(rect) = app.overlay_area else {
        return;
    };
    if choices.is_empty() {
        return;
    }
    f.render_widget(Clear, rect);
    let block = Block::default()
        .title(" Commands ")
        .borders(Borders::ALL)
        .border_style(app.theme.style("accent"))
        .style(Style::default().bg(app.theme.surface));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let rows = (inner.height / 2).max(1) as usize;
    let start = app.completion_index.saturating_sub(rows - 1);
    let mut lines = Vec::new();
    for (i, name) in choices.iter().enumerate().skip(start).take(rows) {
        let selected = i == app.completion_index;
        let style = if selected {
            app.theme.style("accent").add_modifier(Modifier::BOLD)
        } else {
            app.theme.style("text")
        };
        lines.push(Line::from(Span::styled(
            super::text::truncate_str(
                &format!(" {}{name}", if selected { "▸ " } else { "  " }),
                inner.width as usize,
            ),
            style,
        )));
        let description = commands::spec(name.split_whitespace().next().unwrap_or(name))
            .map_or("Account or command argument", |s| s.description);
        lines.push(Line::from(Span::styled(
            super::text::truncate_str(description, inner.width as usize),
            style.remove_modifier(Modifier::BOLD),
        )));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

// Keep the latest page visible until the selection crosses its top edge.
fn history_window_start(len: usize, visible: usize, selected: Option<usize>) -> usize {
    let latest = len.saturating_sub(visible);
    selected.map_or(latest, |index| latest.min(index))
}

#[cfg(test)]
mod history_popup_tests {
    use super::history_window_start;
    use crate::commands::History;

    #[test]
    fn newest_selection_starts_at_bottom_and_up_moves_toward_top() {
        let mut history = History::default();
        for i in 0..12 {
            history.record(&format!("query {i}"));
        }
        let row = |h: &History| {
            let selected = h.selected_index().unwrap();
            selected - history_window_start(h.len(), 7, Some(selected))
        };
        assert_eq!(history_window_start(12, 7, None), 5);
        let mut input = history.previous("");
        assert_eq!(input, "query 11");
        assert_eq!(row(&history), 6);
        for expected in (0..6).rev() {
            input = history.previous(&input);
            assert_eq!(row(&history), expected);
        }
        input = history.previous(&input);
        assert_eq!(input, "query 4");
        assert_eq!(row(&history), 0);
        assert_eq!(history_window_start(12, 7, history.selected_index()), 4);
        for _ in 0..7 {
            input = history.next_entry();
        }
        assert_eq!(input, "query 11");
        assert_eq!(row(&history), 6);
        assert_eq!(history.next_entry(), "");
        assert_eq!(history_window_start(3, 7, None), 0);
        assert_eq!(history_window_start(0, 0, None), 0);
    }
}
