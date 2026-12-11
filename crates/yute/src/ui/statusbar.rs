use crate::app::{App, Focus};
use crate::ui::text::DisplayWidth;
use ratatui::{layout::Rect, widgets::Paragraph, Frame};

pub fn render_statusbar(f: &mut Frame, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    if app.screen == crate::app::Screen::Help {
        let hint = if app.help_filtering {
            "Type to filter · Enter done · Esc close"
        } else {
            "Esc close · / filter · h/l tabs · j/k scroll"
        };
        f.render_widget(
            Paragraph::new(hint).style(app.theme.style("action_hint")),
            area,
        );
        return;
    }
    if app.screen == crate::app::Screen::Watch && app.focus == Focus::CommentInput {
        f.render_widget(
            Paragraph::new("Enter submit · Esc cancel").style(app.theme.style("action_hint")),
            area,
        );
        return;
    }
    if matches!(
        app.focus,
        Focus::CommandLine | Focus::SearchInput | Focus::CommentInput
    ) {
        super::cmdline::render_input(f, app, area);
        return;
    }
    let count = app.filtered_count();
    let pos = if count == 0 {
        0
    } else {
        (app.selected_index + 1).min(count)
    };
    let left = if app.screen == crate::app::Screen::Subscriptions
        && app.focus == Focus::SubscriptionsStrip
    {
        let total = app.subscribed_channels.len().saturating_add(1);
        format!(
            " Strip {}/{}",
            (app.subscriptions_strip_index + 1).min(total),
            total
        )
    } else if matches!(
        app.screen,
        crate::app::Screen::Watch | crate::app::Screen::Settings | crate::app::Screen::Accounts
    ) || count == 0
    {
        String::new()
    } else {
        let pane = if app.screen == crate::app::Screen::Subscriptions {
            "Feed "
        } else {
            ""
        };
        format!(" {pane}{pos}/{count}")
    };
    let state = if let Some(error) = &app.feed_error {
        error.as_str()
    } else if app.screen == crate::app::Screen::Search && app.is_loading {
        "Searching…"
    } else if app.screen == crate::app::Screen::Search && app.is_loading_more {
        "Finding more results…"
    } else if app.is_loading_more {
        "Loading more…"
    } else if app.is_loading && !app.items.is_empty() {
        "Refreshing…"
    } else if app.is_loading {
        "Loading…"
    } else if app.status_text.starts_with("Loaded ") || app.status_text == "Ready" {
        ""
    } else {
        &app.status_text
    };
    let hints = if app.screen == crate::app::Screen::Search {
        "/ search · f filters · v view · ? help"
    } else if matches!(app.focus, Focus::Sidebar) {
        "j/k move · Enter open · b close · ? help"
    } else {
        "/ search · b sidebar · ? help"
    };
    let status = if state.is_empty() {
        hints.into()
    } else {
        format!("{state} · {hints}")
    };
    let right = status.as_str();
    let right = super::text::truncate_str(right, area.width.saturating_sub(2) as usize);
    let right_width = right.width().min(area.width.saturating_sub(2) as usize) as u16;
    let left_width = if state.is_empty() {
        area.width.saturating_sub(right_width + 2)
    } else {
        (left.width() as u16).min(area.width / 2)
    };
    f.render_widget(
        Paragraph::new(left).style(app.theme.style("text_dim")),
        Rect::new(area.x, area.y, left_width, 1),
    );
    let right_area = Rect::new(
        area.x + left_width + 1,
        area.y,
        area.width.saturating_sub(left_width + 2),
        1,
    );
    f.render_widget(
        Paragraph::new(super::text::truncate_str(&right, right_area.width as usize))
            .alignment(ratatui::layout::Alignment::Right)
            .style(app.theme.style("text")),
        right_area,
    );
}
