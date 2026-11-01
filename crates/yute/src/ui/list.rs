use crate::app::{App, Focus};
use crate::backend::models::{Card, LiveState, MembershipState};
use crate::ui::text::{format_meta_line, wrap_and_truncate_title};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

pub fn prepare_viewport(app: &mut App, area: Rect) {
    let thumb_h = (24.0 * app.cell_w_px / app.cell_h_px.max(1.0) * 9.0 / 16.0).round() as u16;
    let rows = ((area.height + 1) / (thumb_h.clamp(3, 6) + 3)).max(1) as usize;
    let count = app.filtered_count();
    let selected = app.selected_index.min(count.saturating_sub(1));
    app.rendered_columns = 1;
    app.rendered_rows = rows;
    app.scroll_row = super::grid::selection_scroll(
        selected,
        count,
        rows,
        app.scroll_row,
        usize::from(app.config.ui.scrolloff),
    );
}

pub fn render_list(f: &mut Frame, app: &mut App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    let total_items = app.filtered_count();
    if total_items == 0 {
        let msg = app.empty_feed_message();
        let p = Paragraph::new(msg).style(app.theme.style("text_dim"));
        f.render_widget(p, area);
        return;
    }

    let cell_w = app.cell_w_px;
    let cell_h = app.cell_h_px;

    // Fixed 24 columns for thumbnail on left
    let thumb_w = 24u16;
    let thumb_rows = ((thumb_w as f32) * cell_w * 9.0 / (16.0 * cell_h)).round() as u16;
    let thumb_h = thumb_rows.clamp(3, 6);

    // Row height = thumbnail height + 1 (reserved gutter)
    let row_h = thumb_h + 2;
    let gutter_y = 1u16;

    let visible_rows = ((area.height + gutter_y) / (row_h + gutter_y)).max(1) as usize;
    prepare_viewport(app, area);
    let selected = app.selected_index.min(total_items.saturating_sub(1));

    let start_idx = app.scroll_row;
    let cards_to_render: Vec<Card> = app
        .filtered_cards()
        .skip(start_idx)
        .take(visible_rows)
        .cloned()
        .collect();

    for (r, card) in cards_to_render.iter().enumerate() {
        let idx = start_idx + r;
        let card_y = area.y + (r as u16) * (row_h + gutter_y);
        if card_y + row_h > area.y + area.height {
            break;
        }

        let row_rect = Rect {
            x: area.x + 1,
            y: card_y,
            width: area.width.saturating_sub(2),
            height: row_h,
        };

        let is_selected =
            idx == selected && matches!(app.focus, Focus::Content | Focus::CommandLine);
        render_list_row(f, app, card, row_rect, is_selected, thumb_w, thumb_h);
    }

    // Scrollbar on right edge
    if total_items > visible_rows && area.width > 2 {
        let sb_x = area.x + area.width - 1;
        let sb_height = area.height.saturating_sub(2);
        if sb_height > 2 {
            let thumb_size = ((visible_rows as f32 / total_items as f32) * (sb_height as f32))
                .round()
                .max(1.0) as u16;
            let thumb_pos = ((start_idx as f32
                / (total_items.saturating_sub(visible_rows).max(1) as f32))
                * ((sb_height.saturating_sub(thumb_size)) as f32))
                .round() as u16;

            for y_off in 0..sb_height {
                let y = area.y + 1 + y_off;
                let (ch, style) = if y_off >= thumb_pos && y_off < thumb_pos + thumb_size {
                    ("█", app.theme.style("accent"))
                } else {
                    ("│", app.theme.style("border"))
                };
                f.render_widget(
                    Paragraph::new(ch).style(style),
                    Rect {
                        x: sb_x,
                        y,
                        width: 1,
                        height: 1,
                    },
                );
            }
        }
    }
}

fn render_list_row(
    f: &mut Frame,
    app: &mut App,
    card: &Card,
    area: Rect,
    is_selected: bool,
    thumb_w: u16,
    thumb_h: u16,
) {
    if area.width < 35 || area.height < 4 {
        return;
    }

    if is_selected {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(app.theme.style("accent"));
        f.render_widget(block, area);
    }

    let inner = Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    };

    let actual_thumb_w = thumb_w.min(inner.width.saturating_sub(20));
    let actual_thumb_h = thumb_h.min(inner.height);

    let mut thumb_area = Rect {
        x: inner.x,
        y: inner.y,
        width: actual_thumb_w,
        height: actual_thumb_h,
    };

    if matches!(card, Card::Channel(_)) {
        let square_h = ((actual_thumb_w as f32 * app.cell_w_px / app.cell_h_px.max(1.0)).round()
            as u16)
            .max(1);
        thumb_area.height = actual_thumb_h.min(square_h);
        let width = ((thumb_area.height as f32 * app.cell_h_px / app.cell_w_px.max(1.0)).round()
            as u16)
            .min(actual_thumb_w)
            .max(1);
        thumb_area.x += (actual_thumb_w - width) / 2;
        thumb_area.width = width;
    }

    let details_x = inner.x + actual_thumb_w + 2;
    let details_w = inner.width.saturating_sub(actual_thumb_w + 2);

    let is_shorts = match card {
        Card::Video(v) => v.badges.iter().any(|b| b == "SHORTS"),
        _ => false,
    };

    // Render thumbnail or skeleton
    let thumb_url = yute_core::media::thumbs::card_thumbnail_url(card).into_owned();
    if matches!(card, Card::Channel(_)) && thumb_url.is_empty() {
        f.render_widget(
            Paragraph::new(card.title().chars().next().unwrap_or('?').to_string())
                .alignment(ratatui::layout::Alignment::Center)
                .style(app.theme.style("accent")),
            thumb_area,
        );
    } else if !thumb_url.is_empty()
        && crate::terminal::images_enabled(&app.config.general.graphics)
        && !app
            .overlay_area
            .is_some_and(|area| area.intersects(thumb_area))
    {
        if let Some(proto) =
            app.thumbs
                .get_card_cover_protocol(&thumb_url, thumb_area.as_size(), !is_selected)
        {
            f.render_widget(proto, thumb_area);
        } else {
            let skeleton_line = "▒".repeat(thumb_area.width as usize);
            let mut skel_lines = Vec::new();
            for _ in 0..thumb_area.height {
                skel_lines.push(Line::from(Span::styled(
                    skeleton_line.clone(),
                    app.theme.style("border"),
                )));
            }
            f.render_widget(Paragraph::new(skel_lines), thumb_area);
        }
    } else {
        let skeleton_line = "▒".repeat(thumb_area.width as usize);
        let mut skel_lines = Vec::new();
        for _ in 0..thumb_area.height {
            skel_lines.push(Line::from(Span::styled(
                skeleton_line.clone(),
                app.theme.style("border"),
            )));
        }
        f.render_widget(Paragraph::new(skel_lines), thumb_area);
    }

    // Corner badges on thumbnail
    match card {
        Card::Video(v) => {
            if v.membership() != MembershipState::None {
                let text = match v.membership() {
                    MembershipState::MembersOnly => " MEMBERS ",
                    MembershipState::MembersFirst => " MEMBERS FIRST ",
                    MembershipState::None => unreachable!(),
                };
                let badge_w = (text.chars().count() as u16).min(thumb_area.width);
                super::thumbnail::badge(
                    f,
                    Paragraph::new(text).style(app.theme.style("badge_members")),
                    Rect::new(thumb_area.x, thumb_area.y, badge_w, 1),
                );
            } else if v.live == LiveState::Live {
                let badge_text = " LIVE ";
                let badge_w = 6u16.min(thumb_area.width);
                let badge_rect = Rect {
                    x: thumb_area.x + thumb_area.width.saturating_sub(badge_w),
                    y: thumb_area.y + thumb_area.height.saturating_sub(1),
                    width: badge_w,
                    height: 1,
                };
                let p = Paragraph::new(badge_text).style(
                    Style::default()
                        .bg(app.theme.live_badge_bg)
                        .fg(app.theme.badge_fg)
                        .add_modifier(Modifier::BOLD),
                );
                super::thumbnail::badge(f, p, badge_rect);
            } else if is_shorts {
                let badge_text = " SHORTS ";
                let badge_w = 8u16.min(thumb_area.width);
                let badge_rect = Rect {
                    x: thumb_area.x,
                    y: thumb_area.y,
                    width: badge_w,
                    height: 1,
                };
                let p = Paragraph::new(badge_text).style(
                    Style::default()
                        .bg(app.theme.live_badge_bg)
                        .fg(app.theme.badge_fg)
                        .add_modifier(Modifier::BOLD),
                );
                super::thumbnail::badge(f, p, badge_rect);
            } else if let Some(ref dur) = v.duration {
                let badge_text = format!(" {dur} ");
                let badge_w = (badge_text.len() as u16).min(thumb_area.width);
                let badge_rect = Rect {
                    x: thumb_area.x + thumb_area.width.saturating_sub(badge_w),
                    y: thumb_area.y + thumb_area.height.saturating_sub(1),
                    width: badge_w,
                    height: 1,
                };
                let p = Paragraph::new(badge_text).style(
                    Style::default()
                        .bg(app.theme.badge_bg)
                        .fg(app.theme.badge_fg)
                        .add_modifier(Modifier::BOLD),
                );
                super::thumbnail::badge(f, p, badge_rect);
            }
        }
        Card::Playlist(p) => {
            let badge_text = if p.is_mix { " MIX " } else { " PLAYLIST " };
            let badge_w = (badge_text.len() as u16).min(thumb_area.width);
            let badge_rect = Rect {
                x: thumb_area.x + thumb_area.width.saturating_sub(badge_w),
                y: thumb_area.y + thumb_area.height.saturating_sub(1),
                width: badge_w,
                height: 1,
            };
            let p_w = Paragraph::new(badge_text).style(
                Style::default()
                    .bg(app.theme.badge_bg)
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            );
            super::thumbnail::badge(f, p_w, badge_rect);
        }
        _ => {}
    }

    let member_dimmed = matches!(card, Card::Video(v) if v.membership() != MembershipState::None)
        && app.config.content.members == crate::config::MembersVisibility::Dim;
    let sec_style = if is_selected {
        app.theme.style("text")
    } else {
        app.theme.style("text_dim")
    };

    // Render details right
    let raw_title = card.title();
    let clean = crate::ui::text::title_for_card(raw_title, &app.config, card.id());
    let title_lines = wrap_and_truncate_title(&clean, details_w as usize, 2);

    let mut details_lines = Vec::new();
    for tl in title_lines {
        details_lines.push(Line::from(Span::styled(
            tl,
            if is_selected {
                let style = app.theme.style("selection").add_modifier(Modifier::BOLD);
                if member_dimmed {
                    style.add_modifier(Modifier::DIM)
                } else {
                    style
                }
            } else {
                app.theme.style("text_dim").add_modifier(Modifier::DIM)
            },
        )));
    }

    match card {
        Card::Video(v) => {
            let member_label = v
                .membership_label()
                .map(|label| super::icons::Icon::Member.label(app.config.icons(), label));
            let reserve = member_label
                .as_ref()
                .map_or(0, |label| label.chars().count() + 3);
            let mut meta_spans = format_meta_line(
                &v.channel,
                v.verified,
                v.views.as_deref(),
                v.published.as_deref(),
                (details_w as usize).saturating_sub(reserve),
                sec_style,
            );
            if let Some(label) = member_label {
                if !meta_spans.is_empty() {
                    meta_spans.push(Span::raw(" · "));
                }
                meta_spans.push(Span::styled(label, app.theme.style("badge_members")));
            }
            details_lines.push(Line::from(meta_spans));
        }
        Card::Playlist(p) => {
            let meta_text = if p.is_mix {
                "YouTube Mix".to_string()
            } else {
                let count = p.video_count.as_deref().unwrap_or("Playlist");
                format!("{} · {}", p.channel, count)
            };
            details_lines.push(Line::from(Span::styled(meta_text, sec_style)));
        }
        Card::Channel(c) => {
            let meta = match (c.handle.as_deref(), c.subscribers.as_deref()) {
                (Some(handle), Some(subs)) if !handle.is_empty() && !subs.is_empty() => {
                    format!("{handle} · {subs}")
                }
                (Some(handle), _) => handle.to_string(),
                (_, Some(subs)) => subs.to_string(),
                _ => String::new(),
            };
            details_lines.push(Line::from(Span::styled(meta, sec_style)));
        }
    }

    let details_area = Rect {
        x: details_x,
        y: inner.y,
        width: details_w,
        height: inner.height,
    };
    f.render_widget(Paragraph::new(details_lines), details_area);
    if is_selected {
        let a = Rect::new(
            details_area.x,
            details_area.y,
            details_area.width,
            details_area.height.min(2),
        );
        super::text::fill_title_rect(
            f,
            a,
            app.theme.style("selection").add_modifier(Modifier::BOLD),
        );
    }
}
