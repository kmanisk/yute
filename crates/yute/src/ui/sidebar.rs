use super::icons::Icon;
use crate::app::{App, Focus, Screen};
use crate::ui::text::DisplayWidth;
use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

pub const SIDEBAR_ITEMS: &[(&str, Screen, &str)] = &[
    ("Home", Screen::Home, "gh"),
    ("Search", Screen::Search, "/"),
    ("Subscriptions", Screen::Subscriptions, "gs"),
    ("History", Screen::History, "gy"),
    ("Watch Later", Screen::WatchLater, "gw"),
    ("Liked", Screen::Liked, "gl"),
    ("Playlists", Screen::Playlists, "gp"),
    ("Queue", Screen::Queue, "gq"),
    ("Local", Screen::LocalVideos, "gv"),
    ("Account", Screen::Accounts, "ga"),
    ("Settings", Screen::Settings, "g,"),
];
const ICONS: &[Icon] = &[
    Icon::Home,
    Icon::Search,
    Icon::Subscriptions,
    Icon::History,
    Icon::WatchLater,
    Icon::Like,
    Icon::Playlists,
    Icon::Queue,
    Icon::Local,
    Icon::Account,
    Icon::Settings,
];
pub fn index_of(screen: Screen) -> Option<usize> {
    let screen = if screen == Screen::PlaylistView {
        Screen::Playlists
    } else {
        screen
    };
    SIDEBAR_ITEMS.iter().position(|(_, s, _)| *s == screen)
}
pub fn sidebar_width(expanded: bool) -> u16 {
    if expanded {
        20
    } else {
        0
    }
}
pub fn width_for(app: &App) -> u16 {
    if !app.sidebar_expanded {
        return 0;
    }
    let widest = SIDEBAR_ITEMS
        .iter()
        .map(|(name, _, hint)| {
            name.width() + hint.width() + 2 + Icon::Home.glyph(app.config.icons()).width() + 5
        })
        .max()
        .unwrap_or(20);
    widest.clamp(20, 30) as u16
}
fn channel_count(app: &App) -> usize {
    if app.config.ui.sidebar_channels && app.terminal_height >= 30 {
        app.subscribed_channels.len()
    } else {
        0
    }
}
pub fn row_count(app: &App) -> usize {
    SIDEBAR_ITEMS.len() + channel_count(app)
}

// Header rows do not participate in keyboard selection.
const GROUPS: &[(usize, &str)] = &[(0, "Browse"), (4, "Library"), (9, "System")];
fn visual_row(index: usize) -> usize {
    if index < SIDEBAR_ITEMS.len() {
        index + GROUPS.iter().filter(|(start, _)| *start <= index).count()
    } else {
        index + GROUPS.len() + 1
    }
}
fn viewport_start(cursor: usize, height: usize, total: usize) -> usize {
    cursor
        .saturating_add(1)
        .saturating_sub(height)
        .min(total.saturating_sub(height))
}
fn row<'a>(
    app: &App,
    label: &str,
    hint: &str,
    current: bool,
    selected: bool,
    width: usize,
) -> Line<'a> {
    let marker = if selected {
        "> "
    } else if current {
        "| "
    } else {
        "  "
    };
    let hint = if width >= label.width().saturating_add(hint.width() + 3) {
        hint
    } else {
        ""
    };
    let name = super::text::truncate_str(
        label,
        width.saturating_sub(2 + hint.width() + usize::from(!hint.is_empty())),
    );
    let pad = width.saturating_sub(2 + name.width() + hint.width());
    let style = if selected {
        app.theme.style("selection").add_modifier(Modifier::BOLD)
    } else if current {
        app.theme.style("accent").add_modifier(Modifier::BOLD)
    } else {
        app.theme.style("text")
    };
    Line::from(vec![
        Span::styled(marker, style),
        Span::styled(name, style),
        Span::raw(" ".repeat(pad)),
        Span::styled(hint.to_owned(), app.theme.style("text_dim")),
    ])
}
pub fn render_sidebar(f: &mut Frame, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let focused = app.focus == Focus::Sidebar;
    let title = if matches!(app.screen, Screen::Settings | Screen::Watch) {
        "1 Navigation"
    } else {
        "Alt-1 Navigation"
    };
    let inner = super::pane::Pane::new(title, focused).render(f, area, &app.theme);
    if inner.is_empty() {
        return;
    }
    let count = channel_count(app);
    let total = SIDEBAR_ITEMS.len() + GROUPS.len() + if count > 0 { count + 1 } else { 0 };
    let selected = app.sidebar_index.min(row_count(app).saturating_sub(1));
    let cursor = if focused {
        selected
    } else {
        index_of(app.screen).unwrap_or(0)
    };
    let start = viewport_start(visual_row(cursor), inner.height as usize, total);
    let end = start.saturating_add(inner.height as usize).min(total);
    let mut lines = Vec::with_capacity(inner.height as usize);
    let width = inner.width as usize;
    let group_style = app.theme.style("text_dim").add_modifier(Modifier::BOLD);
    for (i, (name, screen, hint)) in SIDEBAR_ITEMS.iter().enumerate() {
        let visual = visual_row(i);
        if let Some((_, group)) = GROUPS.iter().find(|(index, _)| *index == i) {
            if (start..end).contains(&visual.saturating_sub(1)) {
                lines.push(Line::from(Span::styled(
                    super::text::truncate_str(group, width),
                    group_style,
                )));
            }
        }
        if (start..end).contains(&visual) {
            let label = ICONS[i].label(app.config.icons(), name);
            let current = index_of(app.screen) == index_of(*screen);
            lines.push(row(
                app,
                &label,
                hint,
                current,
                focused && selected == i,
                width,
            ));
        }
    }
    let channel_header = SIDEBAR_ITEMS.len() + GROUPS.len();
    if count > 0 && (start..end).contains(&channel_header) {
        lines.push(Line::from(Span::styled(
            super::text::truncate_str("Channels", width),
            group_style,
        )));
    }
    let channel_start = channel_header + 1;
    let first = start.saturating_sub(channel_start);
    let last = end.saturating_sub(channel_start).min(count);
    for i in first..last {
        let card = &app.subscribed_channels[i];
        lines.push(row(
            app,
            card.title(),
            "",
            false,
            focused && selected == SIDEBAR_ITEMS.len() + i,
            width,
        ));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewport_keeps_selection_visible_and_is_bounded() {
        assert_eq!(visual_row(0), 1);
        assert_eq!(visual_row(4), 6);
        assert_eq!(visual_row(SIDEBAR_ITEMS.len()), SIDEBAR_ITEMS.len() + 4);
        assert_eq!(viewport_start(1000, 12, 1001), 989);
        assert_eq!(viewport_start(2, 12, 20), 0);
    }
}
