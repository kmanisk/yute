use crate::app::{App, Screen};
use crate::keymap::{self, Action};
use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpRow {
    pub group: &'static str,
    pub key: String,
    pub description: String,
}

pub fn context_screen(app: &App) -> Screen {
    app.nav_history
        .last()
        .map_or(Screen::Home, |state| state.screen)
}

pub fn rows(app: &App) -> Vec<HelpRow> {
    let registry = keymap::configured_registry(&app.config.keys);
    let mut rows = Vec::with_capacity(15);
    let mut add = |action: Action, preferred: &str, description: &str| {
        let binding = registry
            .iter()
            .find(|b| b.action == action && b.key == preferred)
            .or_else(|| {
                registry
                    .iter()
                    .find(|b| b.action == action && !b.watch_only)
            });
        if let Some(binding) = binding {
            rows.push(HelpRow {
                group: "Daily",
                key: binding.key.clone(),
                description: description.into(),
            });
        }
    };
    add(Action::FocusSearch, "/", "Search videos");
    add(Action::NavHome, "gh", "Home");
    add(Action::NavSubs, "gs", "Subscriptions");
    add(Action::First, "gg", "First item");

    add(Action::AddToWatchLater, "w", "Add to Watch Later");
    add(Action::RemoveFromWatchLater, "W", "Remove from Watch Later");
    add(Action::SaveToPlaylist, "s", "Save to playlist");
    add(Action::QueueAppend, "a", "Add to queue");
    if context_screen(app) == Screen::Watch {
        add(Action::FocusSuggestions, "gW", "Video suggestions");
    } else {
        add(Action::Download, "d", "Download");
    }
    add(Action::ItemActions, "Shift-Enter", "Item actions");
    add(Action::YankUrl, "yy", "Copy video URL");
    add(Action::ToggleSidebar, "b", "Toggle sidebar");
    add(Action::Quit, "q", "Quit confirmation");
    if let Some(row) = rows.iter_mut().find(|row| row.key == "gg") {
        row.key = "gg / G".into();
        row.description = "First / last item".into();
    }
    rows.push(HelpRow {
        group: "Daily",
        key: "gw / gp".into(),
        description: "Watch Later / Playlists".into(),
    });
    rows.push(HelpRow {
        group: "Daily",
        key: if matches!(context_screen(app), Screen::Settings | Screen::Watch) {
            "1 / 2 / 3"
        } else {
            "Alt-1/2/3"
        }
        .into(),
        description: "Focus panes".into(),
    });
    if app.shorts.is_some() && context_screen(app) == Screen::Watch {
        rows.retain(|row| !matches!(row.key.as_str(), "gg / G" | "gW" | "gw / gp"));
        rows.insert(
            0,
            HelpRow {
                group: "Shorts",
                key: "j/k · Up/Down".into(),
                description: "Next / previous Short".into(),
            },
        );
        rows.insert(
            1,
            HelpRow {
                group: "Shorts",
                key: "Space / Esc".into(),
                description: "Pause / return to feed".into(),
            },
        );
    }
    if app.player.has_session() || context_screen(app) == Screen::Watch {
        if rows.len() >= 15 {
            rows.retain(|row| row.key != "gw / gp");
        }
        rows.insert(
            0,
            HelpRow {
                group: "Playback",
                key: "C".into(),
                description: "Toggle playing video subtitles".into(),
            },
        );
    }
    if app.player.has_session() {
        // Make the player-specific help discoverable without a full key dump.
        rows.retain(|row| row.key != "Alt-1/2/3" && row.key != "1 / 2 / 3");
        rows.push(HelpRow {
            group: "Playback",
            key: "? (MPV)".into(),
            description: "Player account actions, chat, playback".into(),
        });
    }
    let query = app.help_filter.trim().to_lowercase();
    if !query.is_empty() {
        rows.retain(|r| {
            format!("{} {}", r.key, r.description)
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
    let inner = super::pane::Pane::new("", true).render(f, area, &app.theme);
    let all = rows(app);
    let filter = if app.help_filtering {
        format!("Filter: {}_", app.help_filter)
    } else if !app.help_filter.is_empty() {
        format!("Filter: {}", app.help_filter)
    } else {
        String::new()
    };
    let mut top = inner.y;
    if !filter.is_empty() {
        f.render_widget(
            Paragraph::new(super::text::truncate_str(&filter, inner.width as usize))
                .style(app.theme.style("accent")),
            Rect::new(inner.x, top, inner.width, 1),
        );
        top += 1;
    }
    let height = inner.bottom().saturating_sub(top).saturating_sub(1) as usize;
    let scroll = usize::from(app.help_scroll).min(all.len().saturating_sub(height));
    let key_w = 15.min(inner.width.saturating_sub(1));
    for (i, row) in all.iter().skip(scroll).take(height).enumerate() {
        let key = super::text::truncate_str(&row.key, key_w.saturating_sub(1) as usize);
        let description =
            super::text::truncate_str(&row.description, inner.width.saturating_sub(key_w) as usize);
        let line = Line::from(vec![
            Span::styled(
                format!("{key:<width$}", width = key_w as usize),
                app.theme.style("accent").add_modifier(Modifier::BOLD),
            ),
            Span::styled(description, app.theme.style("text")),
        ]);
        f.render_widget(
            Paragraph::new(line),
            Rect::new(inner.x, top + i as u16, inner.width, 1),
        );
    }
    if all.is_empty() && height > 0 {
        f.render_widget(
            Paragraph::new("No matching shortcuts").style(app.theme.style("text_dim")),
            Rect::new(inner.x, top, inner.width, 1),
        );
    }
    f.render_widget(
        Paragraph::new("Full reference: docs/keys.md").style(app.theme.style("text_dim")),
        Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
    );
}
