use ratatui::{backend::TestBackend, layout::Rect, Terminal};
use yute::{
    app::{App, Screen, WatchPane},
    config::Config,
    ui::{self, pane::Pane, watch::WatchLayout},
};
fn app() -> App {
    let mut app = App::new(
        Config::default(),
        ratatui_image::picker::Picker::halfblocks(),
    );
    app.config.general.graphics = "off".into();
    app.screen = Screen::Watch;
    let video = serde_json::json!({"id":"fixture0001","title":"रजनीकांत को पता चल गया इंडिया में 20 लाख करोड़ का काला धन है","channel":"Fixture channel","verified":true,"duration":"12:34","thumb_url":"","live":"None","badges":[]});
    app.watch_data=Some(serde_json::from_value(serde_json::json!({"video":video,"description":"A description with a link https://example.com/","chapters":[[0,"Introduction"],[20,"Details"]],"up_next":[],"comments":[],"description_links":[]})).unwrap());
    app
}
#[test]
fn panes_and_watch_dashboard_stay_inside_bounds() {
    for (w, h) in [(50, 15), (80, 24), (120, 40), (200, 60), (320, 90)] {
        for sidebar in [false, true] {
            let mut app = app();
            app.sidebar_expanded = sidebar;
            for pane in [
                WatchPane::Video,
                WatchPane::Description,
                WatchPane::Comments,
                WatchPane::Suggestions,
            ] {
                app.watch_pane = pane;
                for state in 0..4 {
                    let old = app.watch_data.clone();
                    match state {
                        0 => app.watch_data = None,
                        1 => {}
                        2 => {
                            app.watch_data = None;
                            app.watch_error = Some("Network error · r retry".into());
                        }
                        _ => {
                            app.watch_data.as_mut().unwrap().comments=vec![serde_json::from_value(serde_json::json!({"id":"comment-fixture","author":"Fixture author","text":"日本語のタイトル 안녕하세요 हिन्दी"})).unwrap()];
                        }
                    }
                    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                    t.draw(|f| ui::draw(f, &mut app)).unwrap();
                    let shell = ui::ShellLayout::new(Rect::new(0, 0, w, h), &app);
                    assert_eq!(
                        t.backend().buffer()[(shell.pane.x, shell.pane.y)].symbol(),
                        "┌"
                    );
                    assert_eq!(
                        t.backend().buffer()[(shell.pane.right() - 1, shell.pane.bottom() - 1)]
                            .symbol(),
                        "┘"
                    );
                    app.watch_data = old;
                }
            }
            let outer = Rect::new(1, 1, w - 2, h - 2);
            let layout = WatchLayout::new(outer, w >= 120, false);
            for r in [
                layout.header,
                layout.video,
                layout.playback,
                layout.description,
                layout.comments,
                layout.compose,
                layout.right,
            ] {
                if !r.is_empty() {
                    assert!(
                        r.x >= outer.x
                            && r.y >= outer.y
                            && r.right() <= outer.right()
                            && r.bottom() <= outer.bottom(),
                        "{w}x{h}: {r:?}"
                    );
                }
            }
        }
    }
}
#[test]
fn pane_padding_and_border_geometry_are_shared() {
    for (w, h) in [(50, 15), (80, 24), (120, 40), (200, 60), (320, 90)] {
        let area = Rect::new(0, 0, w, h);
        let p = Pane::new("Long हिन्दी title", true);
        let inner = p.inner(area);
        assert_eq!(inner.x, 2);
        assert!(inner.right() < area.right());
        let mut a = app();
        a.screen = Screen::Settings;
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| ui::draw(f, &mut a)).unwrap();
        let text = t
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(!text.contains("0/0"));
    }
}

#[test]
fn compact_watch_comments_render_in_shallow_dashboard_panel() {
    let mut app = app();
    app.watch_data.as_mut().unwrap().comments = vec![serde_json::from_value(serde_json::json!({
        "id":"comment-fixture",
        "author":"Fixture author",
        "text":"Visible compact comment body",
        "published":"1 hour ago",
        "likes":"7",
        "is_liked":true
    }))
    .unwrap()];
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| ui::draw(f, &mut app)).unwrap();
    let text = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(text.contains("Fixture author"));
    assert!(text.contains("Visible compact comment body"));
}

#[test]
fn appearance_settings_put_sidebar_startup_next_to_sidebar_control() {
    let mut app = app();
    app.screen = Screen::Settings;
    app.settings_index = 14;
    let indices = yute::ui::settings::indices(&app);
    assert!(indices.len() >= 2);
    assert_eq!(&indices[..2], &[14, 42]);
}

#[test]
fn channel_header_collapses_and_renders_shared_pane_at_target_sizes() {
    use ratatui::{backend::TestBackend, Terminal};
    use yute::app::{ChannelState, DetailRoute, Focus, Screen};
    use yute::backend::models::{
        Card, ChannelCard, ChannelDetails, ChannelLink, Chip, LiveState, VideoCard,
    };
    use yute::ui;

    fn text(terminal: &Terminal<TestBackend>) -> String {
        let area = terminal.backend().buffer().area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    for (width, height) in [(80, 24), (135, 32), (200, 50)] {
        let mut app = app();
        app.screen = Screen::ChannelView;
        app.focus = Focus::Chips;
        app.items = vec![Card::Video(VideoCard {
            id: "video000001".into(),
            title: "Space Radiation Explained in HINDI".into(),
            channel: "Science to Technology".into(),
            channel_id: Some("UCfixture".into()),
            verified: false,
            duration: Some("8:00".into()),
            views: Some("4.4M views".into()),
            published: Some("1 month ago".into()),
            thumb_url: String::new(),
            progress_pct: None,
            live: LiveState::None,
            badges: vec![],
            resume_time_sec: None,
        })];
        app.chips = vec![
            Chip {
                title: "All".into(),
                token: None,
                active: true,
            },
            Chip {
                title: "Members only".into(),
                token: Some("members".into()),
                active: false,
            },
            Chip {
                title: "Public".into(),
                token: Some("public".into()),
                active: false,
            },
        ];
        app.detail_route = Some(DetailRoute::Channel(Box::new(ChannelState {
            channel: ChannelCard {
                id: "UCfixture".into(),
                title: "Science to Technology".into(),
                handle: Some("@science".into()),
                subscribers: Some("391K subscribers".into()),
                avatar_url: None,
                verified: true,
            },
            tabs: vec![
                ChannelLink {
                    title: "Home".into(),
                    params: Some("home".into()),
                    selected: false,
                },
                ChannelLink {
                    title: "Videos".into(),
                    params: Some("videos".into()),
                    selected: true,
                },
                ChannelLink {
                    title: "Shorts".into(),
                    params: Some("shorts".into()),
                    selected: false,
                },
                ChannelLink {
                    title: "Live".into(),
                    params: Some("live".into()),
                    selected: false,
                },
                ChannelLink {
                    title: "Playlists".into(),
                    params: Some("playlists".into()),
                    selected: false,
                },
                ChannelLink {
                    title: "Posts".into(),
                    params: Some("posts".into()),
                    selected: false,
                },
            ],
            active: 1,
            subscribed: Some(true),
            details: Some(ChannelDetails {
                description:
                    "Science, engineering and space explained in Hindi for curious people.".into(),
                video_count: Some("2.7K videos".into()),
                join_url: Some("https://www.youtube.com/channel/UCfixture/join".into()),
                notification_state: Some("ALL".into()),
            }),
            description_expanded: false,
            pages: Default::default(),
        })));
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        let output = text(&terminal);
        assert!(output.contains("Science to Technology"));
        assert!(output.contains("391K subscribers"));
        assert!(output.contains("Videos"));
        assert!(output.contains("Members only"));
        if width >= 100 {
            assert!(output.contains("2.7K videos"));
            assert!(output.contains("Join"));
            assert!(output.contains("space explained"));
        } else {
            assert!(
                !output.contains("space explained"),
                "narrow header collapses description"
            );
        }
    }
}
