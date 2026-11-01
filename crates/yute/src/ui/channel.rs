use crate::app::{App, DetailRoute, Focus};
use crate::ui::pane::Pane;
use crate::ui::text::{truncate_str, wrap_and_truncate_title};
use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

pub fn header_height(app: &App, width: u16) -> u16 {
    let Some(DetailRoute::Channel(route)) = &app.detail_route else {
        return 0;
    };
    let chip_row = u16::from(!app.chips.is_empty());
    if width < 100 {
        // Border + one summary row + tabs + optional server chip row.
        return (4 + chip_row).min(app.terminal_height.saturating_sub(6));
    }
    let description_rows = route
        .details
        .as_ref()
        .filter(|details| !details.description.trim().is_empty())
        .map_or(0, |_| if route.description_expanded { 4 } else { 2 });
    // Border + name/meta + description + tabs + optional server chip row.
    (5 + description_rows + chip_row).min(app.terminal_height.saturating_sub(8))
}

pub fn render_channel(f: &mut Frame, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let h = header_height(app, area.width).min(area.height);
    let header_area = Rect::new(area.x, area.y, area.width, h);
    render_header(f, app, header_area);
    let grid = Rect::new(
        area.x,
        area.y.saturating_add(h),
        area.width,
        area.height.saturating_sub(h),
    );
    if app.current_view_mode() == crate::app::ViewMode::List || grid.width < 40 {
        super::list::render_list(f, app, grid);
    } else {
        super::grid::render_grid(f, app, grid);
    }
}

fn render_header(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(DetailRoute::Channel(route)) = &app.detail_route else {
        return;
    };
    let route = (**route).clone();
    if area.height < 3 || area.width < 10 {
        return;
    }
    let focused = app.focus == Focus::Chips;
    let inner = Pane::new("Channel", focused).render(f, area, &app.theme);
    if inner.is_empty() {
        return;
    }

    if area.width < 100 {
        render_compact_header(f, app, inner);
        return;
    }

    let avatar_w = 6.min(inner.width);
    let avatar_h = 3.min(inner.height);
    let avatar = Rect::new(inner.x, inner.y, avatar_w, avatar_h);
    let avatar_url = route.channel.avatar_url.clone();
    let channel_title = route.channel.title.clone();
    super::thumbnail::avatar(f, app, avatar_url.as_deref(), &channel_title, avatar);

    let details_x = inner.x.saturating_add(avatar_w + 2);
    let details_w = inner.right().saturating_sub(details_x);
    if details_w == 0 {
        return;
    }
    let subscribed = route.subscribed;
    let details = route.details.clone().unwrap_or_default();
    let button_text = match subscribed {
        Some(true) => "[S Subscribed ▾]",
        Some(false) => "[S Subscribe]",
        None => "[S Subscribe]",
    };
    let join_text = "[o Join]";
    let button_width = button_text.len() + 1 + join_text.len();
    let name_budget = details_w.saturating_sub(button_width as u16 + 1) as usize;
    let name = truncate_str(&route.channel.title, name_budget.max(1));
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(name, app.theme.style("text").add_modifier(Modifier::BOLD)),
            Span::raw(" "),
            Span::styled(button_text, app.theme.style("accent")),
            Span::raw(" "),
            Span::styled(join_text, app.theme.style("text_dim")),
        ])),
        Rect::new(details_x, inner.y, details_w, 1),
    );

    let mut meta = Vec::new();
    if let Some(handle) = route.channel.handle.as_deref() {
        if !handle.trim().is_empty() {
            meta.push(handle.trim().to_string());
        }
    }
    if let Some(subs) = route.channel.subscribers.as_deref() {
        if !subs.trim().is_empty() {
            meta.push(subs.trim().to_string());
        }
    }
    if let Some(videos) = details.video_count.as_deref() {
        if !videos.trim().is_empty() {
            meta.push(videos.trim().to_string());
        }
    }
    f.render_widget(
        Paragraph::new(truncate_str(&meta.join(" · "), details_w as usize))
            .style(app.theme.style("text_dim")),
        Rect::new(details_x, inner.y.saturating_add(1), details_w, 1),
    );

    let y = inner.y.saturating_add(2);
    if !details.description.trim().is_empty() && y < inner.bottom() {
        let max_lines = if route.description_expanded { 4 } else { 2 };
        let mut lines =
            wrap_and_truncate_title(details.description.trim(), details_w as usize, max_lines);
        if !route.description_expanded && lines.len() == max_lines {
            if let Some(last) = lines.last_mut() {
                let suffix = " …more";
                let budget = details_w.saturating_sub(suffix.len() as u16) as usize;
                *last = format!("{}{}", truncate_str(last, budget), suffix);
            }
        }
        let height = lines.len().min(inner.bottom().saturating_sub(y) as usize) as u16;
        f.render_widget(
            Paragraph::new(lines.join("\n")).style(app.theme.style("text_dim")),
            Rect::new(details_x, y, details_w, height),
        );
        let _ = height;
    }

    let footer_rows = 1 + u16::from(!app.chips.is_empty());
    let tab_y = inner.bottom().saturating_sub(footer_rows);
    render_tabs(f, app, Rect::new(inner.x, tab_y, inner.width, 1));
    if !app.chips.is_empty() && tab_y + 1 < inner.bottom() {
        render_server_chips(f, app, Rect::new(inner.x, tab_y + 1, inner.width, 1));
    }
}

fn render_compact_header(f: &mut Frame, app: &App, inner: Rect) {
    let Some(DetailRoute::Channel(route)) = &app.detail_route else {
        return;
    };
    let subscribed = if route.subscribed == Some(true) {
        "Subscribed"
    } else {
        "Subscribe"
    };
    let info = [
        Some(route.channel.title.as_str()),
        route.channel.subscribers.as_deref(),
        Some(subscribed),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    f.render_widget(
        Paragraph::new(truncate_str(&info, inner.width as usize)).style(app.theme.style("text")),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    if inner.height > 1 {
        render_tabs(f, app, Rect::new(inner.x, inner.y + 1, inner.width, 1));
    }
    if inner.height > 2 && !app.chips.is_empty() {
        render_server_chips(f, app, Rect::new(inner.x, inner.y + 2, inner.width, 1));
    }
}

fn render_tabs(f: &mut Frame, app: &App, area: Rect) {
    let Some(DetailRoute::Channel(route)) = &app.detail_route else {
        return;
    };
    let tabs = route
        .tabs
        .iter()
        .enumerate()
        .map(|(i, tab)| {
            Span::styled(
                format!(" {} ", tab.title),
                if i == route.active {
                    app.theme
                        .style("accent")
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    app.theme.style("text_dim")
                },
            )
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(Line::from(tabs)), area);
}

fn render_server_chips(f: &mut Frame, app: &App, area: Rect) {
    let spans = app
        .chips
        .iter()
        .enumerate()
        .map(|(index, chip)| {
            let selected = chip.active || index == app.active_chip_index;
            Span::styled(
                format!(" {} ", chip.title),
                if selected {
                    app.theme.style("selection").add_modifier(Modifier::BOLD)
                } else {
                    app.theme.style("text_dim")
                },
            )
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}
