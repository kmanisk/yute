use crate::{
    app::{App, Focus, Screen},
    backend::models::Card,
};
use ratatui::{
    layout::{Alignment, Rect},
    style::Modifier,
    widgets::Paragraph,
    Frame,
};

const SLOT_WIDTH: u16 = 16;
const GUTTER: u16 = 2;
const EDGE_RESERVE: u16 = 2;

pub fn height(app: &App, area: Rect) -> u16 {
    if app.screen != Screen::Subscriptions
        || app.subscribed_channels.is_empty()
        || app.config.ui.subscriptions_strip == "off"
    {
        return 0;
    }
    let terminal_height = if app.terminal_height > 0 {
        app.terminal_height
    } else {
        area.height.saturating_add(5)
    };
    if terminal_height < 28 {
        return 0;
    }
    if app.config.ui.subscriptions_strip == "compact" || terminal_height < 36 {
        3
    } else {
        4
    }
}

pub fn visible_slots(area: Rect) -> usize {
    let available = area.width.saturating_sub(EDGE_RESERVE * 2);
    ((available.saturating_add(GUTTER)) / (SLOT_WIDTH + GUTTER)).max(1) as usize
}

pub fn total_slots(app: &App) -> usize {
    app.subscribed_channels.len().saturating_add(1) // trailing All →
}

pub fn render(f: &mut Frame, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let total = total_slots(app);
    app.subscriptions_strip_index = app.subscriptions_strip_index.min(total.saturating_sub(1));
    let visible = visible_slots(area).min(total.max(1));
    let selected = app.subscriptions_strip_index;
    let start = selected
        .saturating_add(1)
        .saturating_sub(visible)
        .min(total.saturating_sub(visible));
    let left_overflow = start > 0;
    let right_overflow = start + visible < total;
    if left_overflow {
        f.render_widget(
            Paragraph::new("◀").style(app.theme.style("text_dim")),
            Rect::new(area.x, area.y + area.height / 2, 1, 1),
        );
    }
    if right_overflow {
        f.render_widget(
            Paragraph::new("▶")
                .alignment(Alignment::Right)
                .style(app.theme.style("text_dim")),
            Rect::new(
                area.right().saturating_sub(1),
                area.y + area.height / 2,
                1,
                1,
            ),
        );
    }

    let channels = app.subscribed_channels.clone();
    let content_x = area.x.saturating_add(EDGE_RESERVE);
    for slot in 0..visible {
        let index = start + slot;
        let x = content_x.saturating_add(slot as u16 * (SLOT_WIDTH + GUTTER));
        if x >= area.right().saturating_sub(EDGE_RESERVE) {
            break;
        }
        let width = SLOT_WIDTH.min(area.right().saturating_sub(EDGE_RESERVE).saturating_sub(x));
        let selected_slot = app.focus == Focus::SubscriptionsStrip && index == selected;
        if index == channels.len() {
            let style = if selected_slot {
                app.theme.style("selection").add_modifier(Modifier::BOLD)
            } else {
                app.theme.style("text_dim")
            };
            f.render_widget(
                Paragraph::new("All →")
                    .alignment(Alignment::Center)
                    .style(style),
                Rect::new(x, area.y + area.height.saturating_sub(1) / 2, width, 1),
            );
            continue;
        }
        let Some(Card::Channel(channel)) = channels.get(index) else {
            continue;
        };
        let avatar_h = if area.height >= 4 { 3 } else { 2 };
        let avatar_w = if area.height >= 4 { 6 } else { 4 }.min(width);
        let avatar_x = x + width.saturating_sub(avatar_w) / 2;
        super::thumbnail::avatar(
            f,
            app,
            channel.avatar_url.as_deref(),
            &channel.title,
            Rect::new(avatar_x, area.y, avatar_w, avatar_h.min(area.height)),
        );
        if app.subscription_new_channels.contains(&channel.id) && width > 1 {
            f.render_widget(
                Paragraph::new("•").style(app.theme.style("accent")),
                Rect::new(x + width - 1, area.y, 1, 1),
            );
        }
        if avatar_h < area.height {
            let mut label = super::text::truncate_str(&channel.title, width as usize);
            if app.subscription_filter_channel.as_deref() == Some(channel.id.as_str()) {
                let budget = width.saturating_sub(2) as usize;
                label = format!("◆ {}", super::text::truncate_str(&channel.title, budget));
            }
            let style = if selected_slot {
                app.theme.style("selection").add_modifier(Modifier::BOLD)
            } else {
                app.theme.style("text_dim")
            };
            f.render_widget(
                Paragraph::new(label)
                    .alignment(Alignment::Center)
                    .style(style),
                Rect::new(x, area.y + avatar_h, width, 1),
            );
        }
    }
}
