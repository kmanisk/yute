use crate::app::{App, Focus};
use crate::backend::models::{Card, LiveState, MembershipState};
use crate::ui::text::{format_meta_line, truncate_str, wrap_and_truncate_title};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

/// Content width includes the scrollbar column and two-cell gutters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardDensity {
    Comfortable,
    Search,
    Compact,
    Dense,
}

impl CardDensity {
    pub fn resolve(config: &crate::config::GridConfig, height: u16) -> Self {
        match config.density.as_str() {
            "comfortable" => Self::Comfortable,
            "compact" => Self::Compact,
            "dense" => Self::Dense,
            _ if height < 25 => Self::Dense,
            _ => Self::Compact,
        }
    }

    fn text_rows(self) -> u16 {
        match self {
            Self::Comfortable | Self::Search => 4,
            Self::Compact => 3,
            Self::Dense => 2,
        }
    }

    fn title_rows(self) -> u16 {
        match self {
            Self::Dense => 1,
            _ => 2,
        }
    }

    fn target_card_width(self, config: &crate::config::GridConfig) -> u16 {
        match self {
            Self::Comfortable => config.min_card_width.clamp(28, 40),
            Self::Compact | Self::Search => 24,
            Self::Dense => 20,
        }
    }
}

/// Content width includes the scrollbar column and two-cell gutters.
pub fn column_count(width: u16, config: &crate::config::GridConfig) -> usize {
    column_count_for(width, config, CardDensity::resolve(config, 32))
}

fn column_count_for(width: u16, config: &crate::config::GridConfig, density: CardDensity) -> usize {
    if config.columns > 0 {
        return config
            .columns
            .min(width.saturating_sub(1).max(1) / 2)
            .max(1) as usize;
    }
    let min_width = density.target_card_width(config);
    let width = width.saturating_sub(1); // dedicated scrollbar column
    (width.saturating_add(2) / min_width.saturating_add(2)).clamp(1, 8) as usize
}

/// Shared geometry for complete rows. Rows consume the full height: any integer
/// remainder is distributed across thumbnail rows instead of becoming a dead strip.
#[derive(Clone, Copy, Debug)]
pub struct GridGeometry {
    pub density: CardDensity,
    pub columns: usize,
    pub card_width: u16,
    pub column_stride: u16,
    pub first_column_offset: u16,
    pub thumbnail_width: u16,
    pub thumbnail_height: u16,
    pub title_rows: u16,
    pub text_rows: u16,
    pub card_height: u16,
    pub visible_rows: usize,
    pub complete_rows: usize,
    pub row_stride: u16,
    row_extra_start: usize,
}
impl GridGeometry {
    pub fn for_app(area: Rect, app: &App) -> Self {
        if app.screen == crate::app::Screen::Search && app.config.grid.density == "auto" {
            // Search emphasizes identification, not maximum thumbnail density.
            // Explicit density and column settings continue to take precedence.
            Self::with_density(
                area,
                &app.config.grid,
                app.cell_w_px,
                app.cell_h_px,
                CardDensity::Search,
            )
        } else {
            Self::new(area, &app.config.grid, app.cell_w_px, app.cell_h_px)
        }
    }

    pub fn new(area: Rect, config: &crate::config::GridConfig, cell_w: f32, cell_h: f32) -> Self {
        Self::with_density(
            area,
            config,
            cell_w,
            cell_h,
            CardDensity::resolve(config, area.height),
        )
    }

    fn with_density(
        area: Rect,
        config: &crate::config::GridConfig,
        cell_w: f32,
        cell_h: f32,
        density: CardDensity,
    ) -> Self {
        let columns = column_count_for(area.width, config, density);
        let gutters = 2 * columns.saturating_sub(1) as u16;
        let usable = area.width.saturating_sub(1 + gutters);
        let card_width = (usable / columns as u16).max(1);
        let column_stride = card_width.saturating_add(2);
        let thumbnail_width = card_width;
        let aspect_height = ((thumbnail_width as f32 * cell_w / cell_h.max(1.0) * 9.0 / 16.0)
            .round() as u16)
            .max(1);
        let natural_thumb = match density {
            CardDensity::Dense => 4.min(area.height.max(1)),
            _ => aspect_height,
        };
        let title_rows = density.title_rows();
        let text_rows = density.text_rows();
        let natural_card_height = natural_thumb.saturating_add(text_rows).max(1);
        let complete_rows = ((area.height.saturating_add(1))
            / natural_card_height.saturating_add(1))
        .max(1) as usize;
        let gaps = complete_rows.saturating_sub(1) as u16;
        let height_for_cards = area.height.saturating_sub(gaps).max(1);
        let card_height =
            (height_for_cards / complete_rows as u16).max(text_rows.saturating_add(1));
        let extra = height_for_cards.saturating_sub(card_height * complete_rows as u16) as usize;
        let row_extra_start = complete_rows.saturating_sub(extra);
        let thumbnail_height = natural_thumb;
        Self {
            density,
            columns,
            card_width,
            column_stride,
            first_column_offset: 0,
            thumbnail_width,
            thumbnail_height,
            title_rows,
            text_rows,
            card_height,
            visible_rows: complete_rows,
            complete_rows,
            row_stride: card_height.saturating_add(1),
            row_extra_start,
        }
    }

    pub fn card_height_for(&self, row: usize) -> u16 {
        self.card_height
            + u16::from(row >= self.row_extra_start && self.row_extra_start < self.complete_rows)
    }

    pub fn thumbnail_height_for(&self, row: usize) -> u16 {
        self.card_height_for(row)
            .saturating_sub(self.text_rows)
            .max(1)
    }

    pub fn row_offset(&self, row: usize) -> u16 {
        let extras_before = row.saturating_sub(self.row_extra_start.min(row));
        (row as u16)
            .saturating_mul(self.card_height.saturating_add(1))
            .saturating_add(extras_before as u16)
    }

    pub fn visible_range(&self, scroll_row: usize, count: usize) -> std::ops::Range<usize> {
        let start = (scroll_row * self.columns).min(count);
        start..(start + self.visible_rows * self.columns).min(count)
    }
}

fn distributed_column_widths(width: u16, columns: usize) -> Vec<u16> {
    let gutters = 2 * columns.saturating_sub(1) as u16;
    let usable = width.saturating_sub(1 + gutters);
    let base = usable / columns.max(1) as u16;
    let extra = usable % columns.max(1) as u16;
    let extra_start = columns.saturating_sub(extra as usize);
    (0..columns)
        .map(|index| base + u16::from(index >= extra_start))
        .collect()
}

pub fn selection_scroll(
    selected: usize,
    total: usize,
    visible: usize,
    mut scroll: usize,
    scrolloff: usize,
) -> usize {
    let margin = scrolloff.min(visible.saturating_sub(1) / 2);
    if selected < scroll.saturating_add(margin) {
        scroll = selected.saturating_sub(margin);
    } else if selected.saturating_add(margin) >= scroll + visible {
        scroll = selected.saturating_add(margin + 1).saturating_sub(visible);
    }
    scroll.min(total.saturating_sub(visible))
}

pub fn prepare_viewport(app: &mut App, area: Rect) -> GridGeometry {
    let geometry = GridGeometry::for_app(area, app);
    let total_items = app.filtered_count();
    let num_cols = geometry.columns;
    let visible_rows = geometry.visible_rows;
    let total_rows = total_items.div_ceil(num_cols);
    let selected = app.selected_index.min(total_items.saturating_sub(1));
    let selected_row = selected / num_cols;
    app.rendered_columns = num_cols;
    app.rendered_rows = visible_rows;
    app.scroll_row = selection_scroll(
        selected_row,
        total_rows,
        visible_rows,
        app.scroll_row,
        usize::from(app.config.ui.scrolloff),
    );
    geometry
}

pub fn render_grid(f: &mut Frame, app: &mut App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    let total_items = app.filtered_count();
    if total_items == 0 {
        let msg = app.empty_feed_message();
        let p = Paragraph::new(msg)
            .alignment(Alignment::Center)
            .style(app.theme.style("text_dim"));
        f.render_widget(p, area);
        if app.is_loading && area.height >= 10 {
            let geometry = GridGeometry::for_app(area, app);
            let widths = distributed_column_widths(area.width, geometry.columns);
            let mut x = area.x;
            for width in widths {
                let rect = Rect::new(
                    x + 1,
                    area.y + 3,
                    width.saturating_sub(2),
                    geometry.thumbnail_height.min(area.height.saturating_sub(3)),
                );
                f.render_widget(
                    Block::default().style(Style::default().bg(app.theme.surface)),
                    rect,
                );
                x = x.saturating_add(width + 2);
            }
        }
        return;
    }
    if area.width < 40 {
        super::list::render_list(f, app, area);
        return;
    }

    let geometry = prepare_viewport(app, area);
    if geometry.card_height > area.height {
        super::list::render_list(f, app, area);
        return;
    }
    let num_cols = geometry.columns;
    app.rendered_columns = num_cols;
    let col_widths = distributed_column_widths(area.width, num_cols);
    let visible_rows = geometry.complete_rows;
    app.rendered_rows = geometry.visible_rows;
    let total_rows = total_items.div_ceil(num_cols);

    let selected = app.selected_index.min(total_items.saturating_sub(1));

    let start_row = app.scroll_row;
    let start_idx = start_row * num_cols;
    let visible_count = geometry.visible_rows * num_cols;

    let cards_to_render: Vec<Card> = app
        .filtered_cards()
        .skip(start_idx)
        .take(visible_count)
        .cloned()
        .collect();

    let mut selected_card = None;
    // Render inactive cards first so a selected text background is never
    // overwritten by a neighboring card.
    for r in 0..geometry.visible_rows {
        let card_y = area.y + geometry.row_offset(r);
        let card_h = geometry.card_height_for(r);
        let thumb_h = geometry.thumbnail_height_for(r);
        if card_y.saturating_add(card_h) > area.bottom() {
            break;
        }

        let mut card_x = area.x;
        for (c, &card_w) in col_widths.iter().enumerate() {
            let i = r * num_cols + c;
            let card_rect = Rect::new(card_x, card_y, card_w, card_h);
            card_x = card_x.saturating_add(card_w + 2);

            if i < cards_to_render.len() {
                let item_idx = start_idx + i;
                let is_selected = item_idx == selected
                    && matches!(app.focus, Focus::Content | Focus::CommandLine);
                if is_selected {
                    selected_card = Some((i, card_rect, thumb_h));
                } else {
                    render_grid_card(
                        f,
                        app,
                        &cards_to_render[i],
                        card_rect,
                        false,
                        (thumb_h, geometry.title_rows, geometry.density),
                    );
                }
            }
        }
    }

    if let Some((index, rect, thumb_h)) = selected_card {
        render_grid_card(
            f,
            app,
            &cards_to_render[index],
            rect,
            true,
            (thumb_h, geometry.title_rows, geometry.density),
        );
    }

    // Scrollbar on the right edge if there are more rows than visible
    if total_rows > visible_rows && area.width > 2 {
        let sb_x = area.x + area.width - 1;
        let sb_height = area.height.saturating_sub(2);
        if sb_height > 2 {
            let thumb_size = ((visible_rows as f32 / total_rows as f32) * (sb_height as f32))
                .round()
                .max(1.0) as u16;
            let thumb_pos = if start_row == 0 || total_rows <= visible_rows {
                0
            } else {
                ((start_row as f32 / (total_rows.saturating_sub(visible_rows).max(1) as f32))
                    * ((sb_height.saturating_sub(thumb_size)) as f32))
                    .round() as u16
            };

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

fn render_grid_card(
    f: &mut Frame,
    app: &mut App,
    card: &Card,
    area: Rect,
    is_selected: bool,
    layout: (u16, u16, CardDensity),
) {
    let (thumb_h, title_h, density) = layout;
    if area.width < 8 || area.height < 3 {
        return;
    }

    let is_shorts = matches!(card, Card::Video(v) if v.badges.iter().any(|b| b == "SHORTS"));
    let is_channel = matches!(card, Card::Channel(_));
    let channel_implied = app.screen == crate::app::Screen::ChannelView;
    let effective_title_h = if is_channel { 1 } else { title_h };
    let separate_channel = matches!(density, CardDensity::Comfortable | CardDensity::Search)
        && !channel_implied
        && !is_channel;
    let text_rows = if is_channel {
        2
    } else {
        effective_title_h + 1 + u16::from(separate_channel)
    };
    let available_art_h = area.height.saturating_sub(text_rows).max(1);
    let actual_thumb_h = if is_channel {
        let square_h =
            ((area.width as f32 * app.cell_w_px / app.cell_h_px.max(1.0)).round() as u16).max(1);
        available_art_h.min(square_h)
    } else {
        available_art_h.min(thumb_h.max(1))
    };
    let mut thumb_area = Rect::new(area.x, area.y, area.width, actual_thumb_h);
    if is_channel {
        let width = ((actual_thumb_h as f32 * app.cell_h_px / app.cell_w_px.max(1.0)).round()
            as u16)
            .min(area.width)
            .max(1);
        thumb_area.x += (area.width - width) / 2;
        thumb_area.width = width;
    }

    let text_y = area.y + actual_thumb_h;
    let text_area = Rect::new(
        area.x,
        text_y,
        area.width,
        area.bottom().saturating_sub(text_y),
    );
    if is_selected && !text_area.is_empty() {
        f.render_widget(
            Block::default().style(app.theme.style("selection")),
            text_area,
        );
    }

    // Modal overlap suppression.
    let screen_size = f.area();
    let dialog_w = 44.min(screen_size.width.saturating_sub(4));
    let dialog_h = 7.min(screen_size.height.saturating_sub(2));
    let modal_x = (screen_size.width.saturating_sub(dialog_w)) / 2;
    let modal_y = (screen_size.height.saturating_sub(dialog_h)) / 2;
    let overlaps_modal = app
        .overlay_area
        .is_some_and(|overlay| overlay.intersects(thumb_area))
        || app.screen == crate::app::Screen::Help
        || (app.confirming_quit || app.confirming_logout)
            && thumb_area.x < modal_x + dialog_w
            && thumb_area.right() > modal_x
            && thumb_area.y < modal_y + dialog_h
            && thumb_area.bottom() > modal_y;

    let thumb_url = yute_core::media::thumbs::card_thumbnail_url(card).into_owned();
    if overlaps_modal {
        f.render_widget(
            Paragraph::new("").style(Style::default().bg(app.theme.surface)),
            thumb_area,
        );
    } else if is_channel && thumb_url.is_empty() {
        render_monogram(f, app, card, thumb_area);
    } else if !thumb_url.is_empty() && crate::terminal::images_enabled(&app.config.general.graphics)
    {
        let protocol = if is_channel {
            app.thumbs
                .get_avatar_protocol(&thumb_url, thumb_area.as_size(), !is_selected)
        } else {
            app.thumbs
                .get_card_cover_protocol(&thumb_url, thumb_area.as_size(), !is_selected)
        };
        if let Some(proto) = protocol {
            f.render_widget(proto, thumb_area);
        } else if is_channel {
            render_monogram(f, app, card, thumb_area);
        } else {
            render_skeleton(f, app, thumb_area);
        }
    } else if !overlaps_modal {
        render_skeleton(f, app, thumb_area);
    }

    if let Card::Video(video) = card {
        if let Some(percent) = video.progress_pct.filter(|p| *p > 0) {
            let filled =
                (usize::from(thumb_area.width) * usize::from(percent.min(100))).div_ceil(100);
            if filled > 0 {
                f.render_widget(
                    Paragraph::new("━".repeat(filled)).style(app.theme.style("progress")),
                    Rect::new(
                        thumb_area.x,
                        thumb_area.bottom().saturating_sub(1),
                        filled as u16,
                        1,
                    ),
                );
            }
        }
    }

    let now_playing = app.player.is_alive()
        && app.player.status.file_loaded
        && app.player.current_video_id() == Some(card.id());
    if now_playing {
        render_badge_right(
            f,
            app,
            thumb_area,
            " ▶ Now playing ",
            app.theme.style("accent").add_modifier(Modifier::BOLD),
            true,
        );
    } else {
        match card {
            Card::Video(v) => {
                match v.membership() {
                    MembershipState::MembersOnly => {
                        render_badge_left(f, app, thumb_area, " MEMBERS ", "badge_members");
                    }
                    MembershipState::MembersFirst => {
                        render_badge_left(f, app, thumb_area, " MEMBERS FIRST ", "badge_members");
                    }
                    MembershipState::None if v.live == LiveState::Live => {
                        render_badge_left(f, app, thumb_area, " LIVE ", "badge_live");
                    }
                    MembershipState::None if v.live == LiveState::Upcoming => {
                        render_badge_left(f, app, thumb_area, " UPCOMING ", "badge");
                    }
                    MembershipState::None if is_shorts => {
                        render_badge_left(f, app, thumb_area, " SHORTS ", "badge_live");
                    }
                    MembershipState::None => {}
                }
                if v.live == LiveState::None {
                    if let Some(duration) = &v.duration {
                        render_badge_right(
                            f,
                            app,
                            thumb_area,
                            &format!(" {duration} "),
                            app.theme.style("badge").add_modifier(Modifier::BOLD),
                            false,
                        );
                    }
                }
            }
            Card::Playlist(p) => {
                let text = if p.is_mix {
                    " MIX ".to_string()
                } else {
                    format!(
                        " {} ",
                        p.video_count
                            .as_deref()
                            .unwrap_or("PLAYLIST")
                            .to_uppercase()
                    )
                };
                render_badge_left(f, app, thumb_area, &text, "badge");
            }
            Card::Channel(_) => {}
        }
    }

    let member_dimmed = matches!(card, Card::Video(v) if v.membership() != MembershipState::None)
        && app.config.content.members == crate::config::MembersVisibility::Dim;
    let normal_text = if is_selected {
        app.theme.style("selection")
    } else {
        app.theme.style("text")
    };
    let title_style = if is_selected {
        let style = app.theme.style("selection").add_modifier(Modifier::BOLD);
        if member_dimmed {
            style.add_modifier(Modifier::DIM)
        } else {
            style
        }
    } else if member_dimmed {
        normal_text.add_modifier(Modifier::DIM)
    } else {
        normal_text
    };
    let secondary = if is_selected {
        app.theme.style("selection")
    } else {
        app.theme.style("text_dim")
    };

    let mut title_x = area.x;
    let mut title_width = area.width;
    let show_avatar = matches!(card, Card::Video(_))
        && !channel_implied
        && area.width >= 32
        && match app.config.grid.card_avatars.as_str() {
            "off" => false,
            "on" => true,
            _ => true,
        };
    if show_avatar && text_area.height >= 2 {
        if let Card::Video(video) = card {
            let avatar_url = video.channel_id.as_deref().and_then(|id| {
                app.subscribed_channels
                    .iter()
                    .find_map(|channel| match channel {
                        Card::Channel(channel) if channel.id == id => channel.avatar_url.clone(),
                        _ => None,
                    })
            });
            super::thumbnail::avatar(
                f,
                app,
                avatar_url.as_deref(),
                &video.channel,
                Rect::new(area.x, text_y, 2, 2.min(text_area.height)),
            );
            title_x = title_x.saturating_add(3);
            title_width = title_width.saturating_sub(3);
        }
    }

    let raw_title = card.title();
    let clean = crate::ui::text::title_for_card(raw_title, &app.config, card.id());
    let title_area = Rect::new(
        title_x,
        text_y,
        title_width,
        effective_title_h.min(text_area.height),
    );
    let title_lines = wrap_and_truncate_title(
        &clean,
        title_area.width as usize,
        title_area.height.max(1) as usize,
    );
    crate::ui::text::title(f, title_lines, title_area, title_style);

    let mut next_y = text_y.saturating_add(effective_title_h);
    match card {
        Card::Video(v) => {
            if separate_channel && next_y < area.bottom() {
                f.render_widget(
                    Paragraph::new(truncate_str(
                        &if v.channel.trim().is_empty() {
                            "Uploader unknown".to_owned()
                        } else if v.verified {
                            format!("{} [v]", v.channel)
                        } else {
                            v.channel.clone()
                        },
                        area.width as usize,
                    ))
                    .style(secondary),
                    Rect::new(area.x, next_y, area.width, 1),
                );
                next_y += 1;
            }
            if next_y < area.bottom() {
                let channel = if channel_implied || separate_channel {
                    ""
                } else {
                    v.channel.as_str()
                };
                let member_label = v
                    .membership_label()
                    .map(|label| super::icons::Icon::Member.label(app.config.icons(), label));
                let reserve = member_label
                    .as_ref()
                    .map_or(0, |label| label.chars().count() + 3);
                let mut meta = format_meta_line(
                    channel,
                    v.verified,
                    v.views.as_deref(),
                    v.published.as_deref(),
                    (area.width as usize).saturating_sub(if area.width >= 32 {
                        reserve
                    } else {
                        0
                    }),
                    secondary,
                );
                if area.width >= 32 {
                    if let Some(label) = member_label {
                        if !meta.is_empty() {
                            meta.push(Span::raw(" · "));
                        }
                        meta.push(Span::styled(label, app.theme.style("badge_members")));
                    }
                }
                f.render_widget(
                    Paragraph::new(Line::from(meta)),
                    Rect::new(area.x, next_y, area.width, 1),
                );
            }
        }
        Card::Playlist(p) => {
            if next_y < area.bottom() {
                let owner = if p.channel.is_empty() {
                    ""
                } else {
                    p.channel.as_str()
                };
                let line = match (owner.is_empty(), p.updated.as_deref()) {
                    (false, Some(updated)) if !updated.is_empty() => format!("{owner} · {updated}"),
                    (false, _) => owner.to_string(),
                    (true, Some(updated)) => updated.to_string(),
                    _ => String::new(),
                };
                f.render_widget(
                    Paragraph::new(truncate_str(&line, area.width as usize)).style(secondary),
                    Rect::new(area.x, next_y, area.width, 1),
                );
            }
        }
        Card::Channel(c) => {
            if next_y < area.bottom() {
                let meta = match (c.handle.as_deref(), c.subscribers.as_deref()) {
                    (Some(handle), Some(subs)) if !handle.is_empty() && !subs.is_empty() => {
                        format!("{handle} · {subs}")
                    }
                    (Some(handle), _) => handle.to_string(),
                    (_, Some(subs)) => subs.to_string(),
                    _ => String::new(),
                };
                f.render_widget(
                    Paragraph::new(truncate_str(&meta, area.width as usize)).style(secondary),
                    Rect::new(area.x, next_y, area.width, 1),
                );
            }
        }
    }
}

fn render_skeleton(f: &mut Frame, app: &App, area: Rect) {
    let skeleton_line = "▒".repeat(area.width as usize);
    let lines = (0..area.height)
        .map(|_| {
            Line::from(Span::styled(
                skeleton_line.clone(),
                app.theme.style("border"),
            ))
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(lines), area);
}

fn render_badge_left(f: &mut Frame, app: &App, area: Rect, text: &str, role: &str) {
    let width = (text.chars().count() as u16).min(area.width);
    if width == 0 {
        return;
    }
    super::thumbnail::badge(
        f,
        Paragraph::new(text).style(app.theme.style(role).add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y, width, 1),
    );
}

fn render_badge_right(f: &mut Frame, _app: &App, area: Rect, text: &str, style: Style, top: bool) {
    let width = (text.chars().count() as u16).min(area.width);
    if width == 0 {
        return;
    }
    super::thumbnail::badge(
        f,
        Paragraph::new(text).style(style),
        Rect::new(
            area.right().saturating_sub(width),
            if top {
                area.y
            } else {
                area.bottom().saturating_sub(1)
            },
            width,
            1,
        ),
    );
}

fn render_monogram(f: &mut Frame, app: &App, card: &Card, area: Rect) {
    let initial = card
        .title()
        .chars()
        .find(|c| !c.is_whitespace())
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    f.render_widget(
        Paragraph::new(initial)
            .alignment(Alignment::Center)
            .style(app.theme.style("accent").add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y + area.height / 2, area.width, 1),
    );
}
