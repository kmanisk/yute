use crate::app::{App, Screen};
use crate::keymap::{self, Action};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub const TABS: [&str; 4] = ["Context", "All keys", "Commands", "Search"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpRow {
    pub group: &'static str,
    pub key: String,
    pub description: String,
}

fn group(action: Action) -> &'static str {
    use Action::*;
    match action {
        Up | Down | Left | Right | First | Last | PageDown | PageUp | HalfPageDown | HalfPageUp
        | CenterSelection | AlignTop | AlignBottom => "Movement",
        NavHome | NavWatch | NavSubs | NavHistory | NavWatchLater | NavPlaylists | NavLiked
        | NavLocal | NavQueue | NavAccounts | NavChannel | NavBackHistory | NavForwardHistory
        | Back | CycleFocusForward | CycleFocusBackward | ToggleSidebar | FocusSidebar
        | FocusPane(_) | PrevChip | NextChip => "Navigation",
        PauseResume | SeekBack5 | SeekForward5 | SeekBack30 | SeekForward30 | NextItem
        | PrevItem | VolumeUp | VolumeDown | ToggleMute | SpeedDown | SpeedUp | PrevChapter
        | NextChapter | CycleSubtitles | ToggleSponsorBlock | ToggleChat | ToggleDescription
        | ToggleFullscreen | ToggleAutoplay | ToggleStats | StopPlayback => "Playback",
        FocusSearch | Filter | PrevFilter | NextFilter => "Search",
        CommandLine => "Command line",
        NavSettings => "Settings",
        AddToWatchLater | MarkWatched => "Library",
        _ => "Content",
    }
}

fn human_screen(screen: Screen) -> &'static str {
    match screen {
        Screen::Home => "Home",
        Screen::Search => "Search",
        Screen::Watch => "Watch",
        Screen::Subscriptions => "Subscriptions",
        Screen::History => "History",
        Screen::WatchLater => "Watch Later",
        Screen::Playlists => "Playlists",
        Screen::PlaylistView => "Playlist",
        Screen::ChannelView => "Channel",
        Screen::Liked => "Liked videos",
        Screen::LocalVideos => "Local videos",
        Screen::Collections => "Collections",
        Screen::Queue => "Queue",
        Screen::Settings => "Settings",
        Screen::Accounts => "Accounts",
        Screen::Help => "Help",
    }
}

pub fn context_screen(app: &App) -> Screen {
    app.nav_history
        .last()
        .map_or(Screen::Home, |state| state.screen)
}

fn binding_rows(app: &App, context_only: bool) -> Vec<HelpRow> {
    let screen = context_screen(app);
    let registry = keymap::configured_registry(&app.config.keys);
    let mut rows = Vec::new();
    if context_only {
        let current = registry.iter().filter(|binding| {
            if matches!(binding.action, Action::FocusPane(_)) {
                return matches!(screen, Screen::Settings | Screen::Watch)
                    || binding.key.starts_with("Alt-");
            }
            if screen == Screen::Watch {
                binding.watch_only
                    || matches!(
                        binding.action,
                        Action::Back | Action::CommandLine | Action::Help
                    )
            } else if screen == Screen::Settings {
                matches!(
                    binding.action,
                    Action::Up
                        | Action::Down
                        | Action::Left
                        | Action::Right
                        | Action::PlayDefault
                        | Action::Back
                        | Action::FocusSearch
                )
            } else {
                !binding.watch_only
                    && matches!(group(binding.action), "Movement" | "Content" | "Search")
            }
        });
        rows.extend(current.map(|binding| HelpRow {
            group: group(binding.action),
            key: binding.key.clone(),
            description: binding.description.into(),
        }));
        rows.push(HelpRow {
            group: "Navigation",
            key: "".into(),
            description: format!("Global keys · current view: {}", human_screen(screen)),
        });
    }
    for binding in registry
        .iter()
        .filter(|binding| !context_only || !binding.watch_only || screen == Screen::Watch)
    {
        if context_only
            && matches!(binding.action, Action::FocusPane(_))
            && !matches!(screen, Screen::Settings | Screen::Watch)
            && !binding.key.starts_with("Alt-")
        {
            continue;
        }
        if context_only
            && rows
                .iter()
                .any(|row| row.key == binding.key && row.description == binding.description)
        {
            continue;
        }
        rows.push(HelpRow {
            group: group(binding.action),
            key: binding.key.clone(),
            description: binding.description.into(),
        });
    }
    rows
}

fn command_rows() -> Vec<HelpRow> {
    crate::commands::REGISTRY
        .iter()
        .map(|spec| {
            let aliases = if spec.aliases.is_empty() {
                String::new()
            } else {
                format!(" · aliases: {}", spec.aliases.join(", "))
            };
            HelpRow {
                group: "Command line",
                key: format!(":{}", spec.usage),
                description: format!("{}{}", spec.description, aliases),
            }
        })
        .collect()
}

fn search_rows() -> Vec<HelpRow> {
    vec![
        HelpRow {
            group: "Search",
            key: "/".into(),
            description: "Open search input".into(),
        },
        HelpRow {
            group: "Search",
            key: "↑/↓ · Ctrl-p/n".into(),
            description: "Cycle matching recent searches; Down past newest restores the draft"
                .into(),
        },
        HelpRow {
            group: "Search",
            key: "Delete".into(),
            description: "Remove the selected recent search".into(),
        },
        HelpRow {
            group: "Search",
            key: "f".into(),
            description: "Open server-side search filters from Search results".into(),
        },
        HelpRow {
            group: "Search",
            key: "M".into(),
            description: "Disable music-search bias for the current query".into(),
        },
        HelpRow {
            group: "Search",
            key: ":search <query>".into(),
            description: "Search from command mode".into(),
        },
        HelpRow {
            group: "Search",
            key: ":search-filters".into(),
            description: "Edit verified server-side search filters".into(),
        },
        HelpRow {
            group: "Search",
            key: ":history clear search".into(),
            description: "Clear persisted search history for this account".into(),
        },
    ]
}

pub fn rows(app: &App) -> Vec<HelpRow> {
    let mut rows = match app.help_tab.min(3) {
        0 => binding_rows(app, true),
        1 => binding_rows(app, false),
        2 => command_rows(),
        _ => search_rows(),
    };
    let query = app.help_filter.trim().to_lowercase();
    if !query.is_empty() {
        rows.retain(|row| {
            format!("{} {} {}", row.group, row.key, row.description)
                .to_lowercase()
                .contains(&query)
        });
    }
    rows
}

pub fn entry_count(app: &App) -> usize {
    rows(app).len()
}

pub fn render_help(f: &mut Frame, app: &App, area: Rect) {
    if area.width < 10 || area.height < 6 {
        return;
    }
    let inner = super::pane::Pane::new("Help", true).render(f, area, &app.theme);
    if inner.height < 3 {
        return;
    }
    let tab_spans = TABS
        .iter()
        .enumerate()
        .flat_map(|(i, tab)| {
            let style = if i == app.help_tab {
                app.theme
                    .style("accent")
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                app.theme.style("text_dim")
            };
            [Span::styled(format!(" {tab} "), style), Span::raw(" ")]
        })
        .collect::<Vec<_>>();
    f.render_widget(
        Paragraph::new(Line::from(tab_spans)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let query = if app.help_filtering {
        format!("Filter: {}█", app.help_filter)
    } else if app.help_filter.is_empty() {
        String::new()
    } else {
        format!("Filter: {}", app.help_filter)
    };
    if !query.is_empty() {
        f.render_widget(
            Paragraph::new(super::text::truncate_str(&query, inner.width as usize))
                .style(app.theme.style("accent")),
            Rect::new(inner.x, inner.y + 1, inner.width, 1),
        );
    }
    let top = inner.y + if query.is_empty() { 1 } else { 2 };
    let height = inner.bottom().saturating_sub(top).saturating_sub(1);
    if height == 0 {
        return;
    }
    let cols = if app.help_tab >= 2 {
        1
    } else if inner.width >= 100 {
        2
    } else {
        1
    };
    let gap = if cols > 1 { 3 } else { 0 };
    let col_w = inner.width.saturating_sub(gap * (cols - 1) as u16) / cols as u16;
    let all = rows(app);
    let row_count = all.len().div_ceil(cols);
    let max_scroll = row_count.saturating_sub(height as usize);
    let scroll = usize::from(app.help_scroll).min(max_scroll);
    for pos in 0..(height as usize * cols) {
        let visual_row = pos / cols;
        let col = pos % cols;
        let index = (scroll + visual_row) * cols + col;
        let Some(row) = all.get(index) else {
            continue;
        };
        let x = inner.x + col as u16 * (col_w + gap);
        let key_w = if app.help_tab >= 2 {
            (col_w / 3).clamp(12, 42)
        } else {
            (col_w / 4).clamp(10, 18)
        };
        let key_w = key_w.min(col_w.saturating_sub(1));
        let key = super::text::truncate_str(&row.key, key_w.saturating_sub(2) as usize);
        let desc_w = col_w.saturating_sub(key_w + 1);
        let desc = if row.key.is_empty() {
            format!("{} · {}", row.group, row.description)
        } else {
            super::text::truncate_str(&row.description, desc_w as usize)
        };
        let spans = if row.key.is_empty() {
            vec![Span::styled(
                super::text::truncate_str(&desc, col_w as usize),
                app.theme.style("accent").add_modifier(Modifier::BOLD),
            )]
        } else {
            vec![
                Span::styled(
                    format!(" {:<width$}", key, width = key_w.saturating_sub(1) as usize),
                    app.theme.style("accent").add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::styled(desc, app.theme.style("text")),
            ]
        };
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(x, top + visual_row as u16, col_w, 1),
        );
    }
    let indicator = format!(
        "{} · {}/{}",
        human_screen(context_screen(app)),
        scroll.saturating_add(1).min(row_count.max(1)),
        row_count.max(1)
    );
    f.render_widget(
        Paragraph::new(indicator)
            .alignment(ratatui::layout::Alignment::Right)
            .style(app.theme.style("text_dim")),
        Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
    );
}
