#![allow(dead_code)]

mod search_input;
mod terminal_session;
use search_input::{edit_search, handle_search_clipboard, insert_pasted_text, write_clipboard};

use clap::{Parser, Subcommand};
use crossterm::event::{Event, KeyCode};
use crossterm::SynchronizedUpdate;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::stdout;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{channel, Sender};
use yute::app::{App, Focus, Screen};
use yute::backend::models::{Card, SearchFilters, VideoCard};
use yute::backend::Backend;
use yute::config::Config;
use yute::events::AppEvent;
use yute::keymap::{Action, KeymapState};
use yute::local::scan_local_videos;
use yute::player::ipc::IpcCommand;
use yute::player::mpvconf::MpvProfile;
use yute::ui;

#[derive(Parser, Debug)]
#[command(
    name = "yute",
    version,
    about = "Fast, keyboard-driven YouTube terminal client in Rust"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Dump raw JSON for a given screen to cache/debug/
    #[arg(long)]
    dump_raw: Option<String>,

    /// Maximum video resolution for this session (also available as :quality).
    #[arg(long, value_parser=["480p","720p","1080p","1440p","2160p","best"])]
    quality: Option<String>,

    /// Use an isolated temporary guest profile; no saved accounts or history.
    #[arg(long)]
    private: bool,

    /// Enable verbose file logging
    #[arg(long)]
    log: bool,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Diagnose connectivity, session, tools and terminal without displaying secrets.
    Doctor {
        #[arg(long)]
        seek_test: Option<String>,
        #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=5))]
        seek_rounds: u8,
        #[arg(long,value_parser=["auto","mpv","proxy"])]
        seek_engine: Option<String>,
        #[arg(long)]
        seek_cache: Option<u16>,
        #[arg(long,value_parser=["auto","av1","vp9","h264"])]
        seek_codec: Option<String>,
        #[arg(long, default_value_t = 20)]
        seek_threshold: u16,
    },
    /// Measure terminal text widths and font coverage without exposing input.
    TextProbe,
    /// Interactive YouTube device-code login (enter code at google.com/device or youtube.com/activate)
    Login,
    /// Spike: Fetch and dump raw TVHTML5 JSON for browse/home, next, and search
    DumpTv {
        /// Search query to test
        #[arg(default_value = "gaming")]
        query: String,
    },
    /// Download recommended mpv plugins into dedicated profile
    SetupMpv,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let _private_profile = if cli.private {
        anyhow::ensure!(
            cli.command.is_none() && cli.dump_raw.is_none() && !cli.log,
            "--private is for interactive browsing only"
        );
        let profile = yute_core::player::session::private_profile()?;
        // Before starting the runtime or any worker. All Yute and subprocess
        // home-relative paths are isolated, including legacy config and MPV.
        std::env::set_var("HOME", profile.path());
        for (name, subdir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_DATA_HOME", "data"),
        ] {
            std::env::set_var(name, profile.path().join(subdir));
        }
        std::env::set_var("YUTE_TRACE", "0");
        Some(profile)
    } else {
        None
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run(cli));
    // An OS keyring may be waiting for a desktop unlock prompt. Quitting must
    // not wait indefinitely for a non-cancellable blocking credential call.
    runtime.shutdown_timeout(Duration::from_millis(100));
    result
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    yute_core::trace::start();
    init_performance_trace()?;

    if let Some(Commands::Doctor {
        seek_test,
        seek_rounds,
        seek_engine,
        seek_cache,
        seek_codec,
        seek_threshold,
    }) = cli.command
    {
        if let Some(input) = seek_test {
            let mut cfg = Config::load_checked()?;
            if let Some(e) = seek_engine {
                cfg.playback.network_engine = e;
            }
            if let Some(c) = seek_cache {
                cfg.playback.stream_cache_seconds = c.clamp(5, 120);
            }
            if let Some(c) = seek_codec {
                cfg.playback.preferred_codec = c;
            }
            let report = tokio::select! {report=yute_core::player::diagnostics::seek_test(&input,&cfg,seek_rounds,Duration::from_secs(u64::from(seek_threshold.clamp(4,120))))=>report?,_=tokio::signal::ctrl_c()=>{anyhow::bail!("Seek diagnostic cancelled; owned MPV session terminated");}};
            println!("{}", serde_json::to_string_pretty(&report)?);
            eprintln!("round  target   first ms   +2s ms   result");
            for row in &report.seeks {
                eprintln!(
                    "{:>5}  {:>6}  {:>9}  {:>7}   {}",
                    row.round,
                    row.target,
                    row.resume_ms
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "--".into()),
                    row.confirmed_ms
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "--".into()),
                    if row.success { "ok" } else { "STALL" }
                );
            }
            if report.error.is_some()
                || report.seeks.is_empty()
                || report.seeks.iter().any(|s| !s.success)
            {
                anyhow::bail!("Seek diagnostics failed; see the sanitized JSON report");
            }
            return Ok(());
        }
        return run_doctor().await;
    }

    if let Some(Commands::TextProbe) = cli.command {
        return run_text_probe().await;
    }

    if let Some(Commands::SetupMpv) = cli.command {
        let profile = MpvProfile::new();
        profile.install_recommended_scripts().await?;
        return Ok(());
    }

    if let Some(Commands::Login) = cli.command {
        return run_login().await;
    }

    if let Some(Commands::DumpTv { query }) = cli.command {
        return run_dump_tv(&query).await;
    }

    if let Some(ref screen_or_q) = cli.dump_raw {
        return run_dump_tv(screen_or_q).await;
    }

    let mut config = Config::load();
    if cli.private {
        config.backend.auth = "guest".into();
        config.general.start_anonymous = true;
        config.general.stop_mpv_on_quit = true;
        config.playback.mark_watched = false;
        config.playback.use_user_mpv_config = false;
        config.search.remember = false;
    }
    if let Some(quality) = cli.quality {
        config.playback.max_resolution = quality;
    }

    // No stdin query before first paint; cached font and terminal hints are enough.
    let picker = yute::terminal::initial_picker(&config.general.graphics);

    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;

    let session = terminal_session::enter()?;
    let term_backend = CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(term_backend)?;

    let mut app = App::new(config, picker);
    let (tx_event, mut rx_event) = channel::<AppEvent>(64);

    app.private_session = cli.private;
    if app.private_session {
        app.account_name = "Private".into();
        app.account_initial = "P".into();
        app.credentials_loaded = true;
    } else {
        app.load_playback_state();
        hydrate_accounts(&mut app, tx_event.clone());
        tokio::task::spawn_blocking(|| {
            let _ = yute_core::config::migrate_legacy_config();
        });
    }
    tokio::spawn(yute_core::http::prewarm());
    let size_tx = tx_event.clone();
    tokio::spawn(async move {
        if let Some((width, height)) = yute::terminal::cell_size().await {
            let _ = size_tx.send(AppEvent::TerminalCells(width, height)).await;
        }
    });

    // Initial load: load disk cache immediately for fast launch, then fetch fresh
    try_load_feed_cache(&mut app, "feed_home");
    app.is_loading = true;
    if app.account_store.active_id() == yute_core::accounts::ANONYMOUS {
        trigger_home_fetch(&mut app, tx_event.clone(), None);
    }

    // Prune cache in background to prevent disk bloat
    let cache_clone = app.thumbs.cache().clone();
    tokio::task::spawn_blocking(move || {
        let _ = cache_clone.prune_thumbnails();
        let _ = cache_clone.prune_feeds(3);
    });

    let thumbnail_ready = app.thumbs.notifier();
    let mut keymap = KeymapState::new();
    let mut reader = yute::terminal_input::start(tx_event.clone())?;
    yute::live_config::watch(tx_event.clone());
    let tools_tx = tx_event.clone();
    tokio::spawn(async move {
        let check = yute_core::doctor::tool_version("ffmpeg", "-version", false).await;
        let _ = tools_tx
            .send(AppEvent::Ffmpeg(
                check.status == yute_core::doctor::Status::Ok,
            ))
            .await;
    });
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    let mut dirty = true;
    let mut first_frame = true;
    let mut first_home = true;
    let mut graphics_layout = String::new();
    let mut kitty_placements = false;

    while !app.should_quit {
        if dirty {
            app.refresh_channel_items();
            ui::prepare_viewport(
                &mut app,
                ratatui::layout::Rect::new(0, 0, terminal.size()?.width, terminal.size()?.height),
            );
            app.overlay_area = ui::overlay_rect(
                &app,
                ratatui::layout::Rect::new(0, 0, terminal.size()?.width, terminal.size()?.height),
            );
            let next_kitty = yute::terminal::images_enabled(&app.config.general.graphics)
                && matches!(
                    yute::terminal::initial_picker(&app.config.general.graphics).protocol_type(),
                    ratatui_image::picker::ProtocolType::Kitty
                );
            let next_layout = format!(
                "{:?}:{:?}:{:?}:{:?}:{}:{:?}:{}:{}:{}:{:?}:{:?}",
                terminal.size()?,
                app.screen,
                app.focus,
                (app.rendered_columns, app.rendered_rows, app.feed_generation),
                app.sidebar_expanded,
                app.overlay_area,
                app.confirming_quit,
                app.confirming_logout,
                app.scroll_row,
                (
                    app.action_menu.is_some(),
                    app.account_picker,
                    app.login_modal.is_some(),
                    app.command_help.is_some()
                ),
                (&app.config.general.graphics, yute::terminal::report())
            );
            let repaint = next_layout != graphics_layout && !first_frame;
            stdout().sync_update(|_| -> anyhow::Result<()> {
                if repaint {
                    use std::io::Write;
                    if kitty_placements || next_kitty {
                        terminal
                            .backend_mut()
                            .write_all(b"\x1b_Ga=d,d=a,q=2;\x1b\\")?;
                    }
                    app.thumbs.invalidate_placements();
                    yute::terminal::reset_frame(&mut terminal)?;
                }
                terminal.draw(|f| {
                    ui::draw(f, &mut app);
                    yute::ui::text::position_risky(f.buffer_mut());
                })?;
                Ok(())
            })??;
            graphics_layout = next_layout;
            kitty_placements = next_kitty;
            if let Some(start) = app.trace_account_frame.take() {
                yute_core::trace::duration(
                    "account_switch_visible",
                    start.elapsed(),
                    app.items.len(),
                );
            }
            if first_frame {
                yute_core::trace::since_start("first_frame");
                first_frame = false;
                let text_tx = tx_event.clone();
                tokio::spawn(async move {
                    let report = yute::text_probe::run(true).await;
                    let _ = text_tx.send(AppEvent::TextProbed(report)).await;
                });
                yute::terminal::query();
            }
            if first_home && app.screen == Screen::Home && !app.items.is_empty() {
                yute_core::trace::since_start("home_rendered");
                first_home = false;
            }
            if app.screen == Screen::Subscriptions && !app.items.is_empty() {
                if let Some(start) = app.trace_subscriptions.take() {
                    yute_core::trace::duration(
                        "subscriptions_first_page",
                        start.elapsed(),
                        app.items.len(),
                    );
                }
                if app.continuation_token.is_none() {
                    if let Some(start) = app.trace_subscriptions_complete.take() {
                        yute_core::trace::duration(
                            "subscriptions_complete",
                            start.elapsed(),
                            app.items.len(),
                        );
                    }
                }
            }
            maybe_continue_feed(&mut app, tx_event.clone());
            maybe_load_card_metadata(&mut app, tx_event.clone());
            maybe_load_channel_avatars(&mut app, tx_event.clone());
            if ((app.config.ui.sidebar_channels
                && app.sidebar_expanded
                && app.terminal_height >= 30)
                || app.screen == Screen::Subscriptions)
                && app.is_authenticated()
                && !app.channels_loaded
                && !app.channels_loading
            {
                load_subscribed_channels(&mut app, tx_event.clone(), false);
            }
            dirty = false;
        }

        let sleep_deadline = app.sleep_deadline;
        tokio::select! {
            _ = async {
                if let Some(deadline) = sleep_deadline {
                    tokio::time::sleep_until(deadline.into()).await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if sleep_deadline.is_some() => { dirty |= app.expire_sleep_timer(); }
            _ = thumbnail_ready.notified() => {dirty |= app.thumbs.poll_loaded();}
            _ = ticker.tick(), if app.needs_tick() || keymap.has_pending() => {
                dirty |= app.tick();
                dirty |= reconcile_queue_launch(&mut app);
                dirty |= reconcile_subtitle_request(&mut app, tx_event.clone());
                dirty |= handle_subtitle_control(&mut app, tx_event.clone());
                dirty |= handle_player_control(&mut app, tx_event.clone());
                update_shorts_preload(&mut app);
                dirty |= handle_shorts_control(&mut app, tx_event.clone());
                dirty |= advance_queue_at_eof(&mut app, tx_event.clone());
                let hint = app.focus != Focus::SearchInput && keymap.which_key_visible();
                if hint != app.which_key { app.which_key = hint; dirty = true; }
            }

            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
            _ = hangup.recv() => break,

            event_opt = reader.recv() => {
                let mut event = event_opt.ok_or_else(|| anyhow::anyhow!("Terminal input channel closed"))??;
                // Drain a bounded burst before drawing. Repeated deletion or
                // cursor keys must not redraw the entire feed for every byte.
                // Never wait for another key, or batch across leaving search.
                for index in 0..32 {
                    let was_search = app.focus == Focus::SearchInput;
                    match event {
                        Event::Key(key) => {
                            use crossterm::event::KeyEventKind;
                            if key.kind == KeyEventKind::Press || (was_search && key.kind == KeyEventKind::Repeat) {
                                let before = was_search.then(|| search_input::snapshot(&app));
                                handle_key_event(&mut app, &mut keymap, key, tx_event.clone()).await;
                                if let Some(before) = before {
                                    dirty |= app.focus != Focus::SearchInput || before != search_input::snapshot(&app);
                                } else {
                                    dirty = true;
                                }
                                if app.focus != Focus::SearchInput {
                                    maybe_continue_feed(&mut app, tx_event.clone());
                                }
                            }
                        }
                        Event::Paste(text) => {
                            dirty |= insert_pasted_text(&mut app, &text);
                        }
                        Event::Resize(_, _) | Event::FocusGained => {
                            if event == Event::FocusGained {yute::terminal::query();}
                            refresh_terminal_cells(&mut app).await;
                            graphics_layout.clear();
                            dirty = true;
                        }
                        _ => {}
                    }
                    if !was_search || app.focus != Focus::SearchInput || app.should_quit {break;}
                    // The last iteration must not dequeue an unprocessed key.
                    if index == 31 {break;}
                    match reader.try_recv() {
                        Ok(next) => event = next?,
                        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return Err(anyhow::anyhow!("Terminal input channel closed")),
                    }
                }
            }

            app_event_opt = rx_event.recv() => {
                if let Some(app_event) = app_event_opt {
                    handle_app_event(&mut app, app_event, tx_event.clone());
                    dirty = true;
                    maybe_continue_feed(&mut app, tx_event.clone());
                }
            }
        }
    }

    // Clean exit
    app.checkpoint_playback(true);
    if app.private_session || app.config.general.stop_mpv_on_quit {
        app.player.stop();
    }
    let _ = app.thumbs.cache().prune_thumbnails();
    let _ = app.thumbs.cache().prune_feeds(3);
    session.finish()?;

    Ok(())
}

fn trigger_home_fetch(app: &mut App, tx: Sender<AppEvent>, chip_token: Option<String>) {
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    tokio::spawn(async move {
        let res = backend.home(chip_token.as_deref()).await;
        let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
    });
}

fn trigger_search_fetch(app: &mut App, tx: Sender<AppEvent>, query: String) {
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    let cancelled = app.metadata_cancelled.clone();
    let (options, _) =
        app.search_options
            .biased(&query, &app.config.search, app.music_bias_disabled);
    app.continuation_token = None;
    app.items.clear();
    app.selected_index = 0;
    app.scroll_row = 0;
    tokio::spawn(async move {
        let res = tokio::select! {_=cancelled.cancelled()=>return,result=backend.search_options(&query,&options,None)=>result};
        let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
    });
}

fn trigger_watch_fetch(app: &App, tx: Sender<AppEvent>, video_id: String) {
    let generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    let backend = Arc::clone(&app.backend);
    tokio::spawn(async move {
        let res = backend.watch(&video_id).await;
        let _ = tx
            .send(AppEvent::AccountResult(
                generation,
                Box::new(AppEvent::WatchDataLoaded(video_id, res)),
            ))
            .await;
    });
}

fn init_performance_trace() -> anyhow::Result<()> {
    if !yute_core::trace::enabled() {
        return Ok(());
    }
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| yute::config::resolve_path("~/.local/state"))
        .join("yute");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(format!("trace-{}.log", std::process::id())))?;
    use tracing_subscriber::prelude::*;
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .without_time()
        .with_writer(std::sync::Mutex::new(file))
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .with_filter(tracing_subscriber::filter::filter_fn(|m| {
            m.target() == "yute_perf"
        }));
    let _ = tracing_subscriber::registry().with(layer).try_init();
    Ok(())
}

fn hydrate_accounts(app: &mut App, tx: Sender<AppEvent>) {
    if app.private_session || app.credentials_pending {
        return;
    }
    app.credentials_pending = true;
    let generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    let config = app.config.clone();
    let auth = app.auth.lock().unwrap().clone();
    tokio::spawn(async move {
        let mut work = tokio::task::spawn_blocking(move || {
            yute_core::accounts::Accounts::load_session(&config, auth)
        });
        let result = tokio::select! {
            result=&mut work=>result,
            _=tokio::time::sleep(Duration::from_secs(2))=>{
                let _=tx.send(AppEvent::CredentialsWaiting(generation)).await;
                work.await
            }
        }
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Credential worker failed")));
        let _ = tx
            .send(AppEvent::CredentialsLoaded(generation, result))
            .await;
    });
}

fn refresh_account_profiles(app: &App, tx: Sender<AppEvent>) {
    if app.auth.lock().unwrap().access_token.is_none() {
        return;
    }
    let auth = app.auth.clone();
    let generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    tokio::spawn(async move {
        let result = yute_core::accounts::fetch_profiles(auth).await;
        let _ = tx.send(AppEvent::AccountProfiles(generation, result)).await;
    });
}
fn activate_account(app: &mut App, index: usize, tx: Sender<AppEvent>) {
    if app.switch_account(index) {
        let _ = app.config.save();
        try_load_feed_cache(app, "feed_home");
        trigger_home_fetch(app, tx, None);
    }
}
fn handle_account_picker(app: &mut App, key: crossterm::event::KeyEvent, tx: Sender<AppEvent>) {
    match key.code {
        KeyCode::Esc => {
            app.account_picker = false;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            app.accounts_cursor =
                (app.accounts_cursor + 1).min(app.accounts.len().saturating_sub(1))
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.accounts_cursor = app.accounts_cursor.saturating_sub(1)
        }
        KeyCode::Enter => activate_account(app, app.accounts_cursor, tx),
        KeyCode::Char(c @ '1'..='9') => {
            let index = c as usize - '1' as usize;
            if index < app.accounts.len() {
                activate_account(app, index, tx);
            }
        }
        KeyCode::Char('a') => {
            app.account_picker = false;
            trigger_oauth_device_flow(app, tx);
        }
        KeyCode::Char('d') if app.accounts_cursor != 0 => {
            app.pending_remove = Some(app.accounts_cursor);
            app.confirming_logout = true;
        }
        _ => (),
    }
}

fn handle_command_input(app: &mut App, key: crossterm::event::KeyEvent, tx: Sender<AppEvent>) {
    use crossterm::event::KeyModifiers;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let choices = app.command_choices();
    match key.code {
        KeyCode::Esc | KeyCode::Char('c') if key.code == KeyCode::Esc || ctrl => {
            app.focus = Focus::Content;
            app.cmd_input.clear();
            app.command_history.reset();
            app.completion_base = None;
            app.completion_index = 0;
            app.input_cursor = None;
        }
        KeyCode::Backspace if app.cmd_input.is_empty() => {
            app.focus = Focus::Content;
            app.command_history.reset();
            app.completion_base = None;
            app.input_cursor = None;
        }
        KeyCode::Enter => {
            let choosing = app
                .completion_base
                .as_ref()
                .is_some_and(|base| app.cmd_input.starts_with(base))
                || choices.iter().any(|choice| choice == &app.cmd_input);
            if choosing || yute::commands::parse(&app.cmd_input).is_err() {
                if let Some(choice) =
                    choices.get(app.completion_index.min(choices.len().saturating_sub(1)))
                {
                    app.cmd_input = choice.clone();
                }
            }
            app.focus = Focus::Content;
            execute_command(app, tx);
            app.cmd_input.clear();
            app.completion_base = None;
            app.completion_index = 0;
            app.input_cursor = None;
            app.command_history.reset();
        }
        KeyCode::Up | KeyCode::Char('p') if key.code == KeyCode::Up || ctrl => {
            if key.code == KeyCode::Up && app.completion_base.is_some() && !choices.is_empty() {
                app.completion_index = (app.completion_index + choices.len() - 1) % choices.len();
                app.cmd_input = choices[app.completion_index].clone();
            } else {
                app.cmd_input = app.command_history.previous(&app.cmd_input);
                app.completion_base = None;
                app.completion_index = 0;
            }
            app.input_cursor = None;
        }
        KeyCode::Down | KeyCode::Char('n') if key.code == KeyCode::Down || ctrl => {
            if key.code == KeyCode::Down && app.completion_base.is_some() && !choices.is_empty() {
                app.completion_index = (app.completion_index + 1) % choices.len();
                app.cmd_input = choices[app.completion_index].clone();
            } else {
                app.cmd_input = app.command_history.next_entry();
                app.completion_base = None;
                app.completion_index = 0;
            }
            app.input_cursor = None;
        }
        KeyCode::Char('r' | 's') if ctrl => {
            app.cmd_input = if key.code == KeyCode::Char('r') {
                app.command_history.previous(&app.cmd_input)
            } else {
                app.command_history.next_entry()
            };
            app.completion_base = None;
            app.completion_index = 0;
            app.input_cursor = None;
        }
        KeyCode::Tab | KeyCode::BackTab => {
            if !choices.is_empty() {
                let previous = key.code == KeyCode::BackTab;
                let started = app.completion_base.is_some();
                app.completion_base
                    .get_or_insert_with(|| app.cmd_input.clone());
                app.completion_index = if previous {
                    (app.completion_index + choices.len() - 1) % choices.len()
                } else if started {
                    (app.completion_index + 1) % choices.len()
                } else {
                    0
                };
                app.cmd_input = choices[app.completion_index].clone();
            }
            app.input_cursor = None;
        }
        _ => {
            app.command_history.reset();
            edit_input(app, key);
        }
    }
}

async fn refresh_terminal_cells(app: &mut App) {
    if let Some((width, height)) = yute::terminal::cell_size().await {
        app.cell_w_px = width as f32;
        app.cell_h_px = height as f32;
        app.thumbs.refresh_cell_size(width, height);
        yute::terminal::remember_cells(width, height);
    }
}

async fn handle_key_event(
    app: &mut App,
    keymap: &mut KeymapState,
    key: crossterm::event::KeyEvent,
    tx: Sender<AppEvent>,
) {
    let key = yute::keymap::normalize_key(key);
    if app.screen == Screen::Settings && app.settings_filtering {
        match key.code {
            KeyCode::Esc => {
                app.settings_filtering = false;
                app.settings_query.clear();
            }
            KeyCode::Enter => app.settings_filtering = false,
            KeyCode::Char(c) => app.settings_query.push(c),
            KeyCode::Backspace => {
                app.settings_query.pop();
            }
            _ => {}
        }
        let hits = ui::settings::indices(app);
        if !hits.contains(&app.settings_index) {
            if let Some(i) = hits.first() {
                app.settings_index = *i;
            }
        }
        return;
    }
    if let Some(modal) = &mut app.search_modal {
        use yute::ui::search_filters::rows;
        match key.code {
            KeyCode::Esc => app.search_modal = None,
            KeyCode::Char('h') | KeyCode::BackTab => modal.section = (modal.section + 4) % 5,
            KeyCode::Char('l') | KeyCode::Tab => modal.section = (modal.section + 1) % 5,
            KeyCode::Char('j') | KeyCode::Down => {
                let c = &mut modal.cursor[modal.section];
                *c = (*c + 1) % rows(modal.section).len();
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let c = &mut modal.cursor[modal.section];
                *c = (*c + rows(modal.section).len() - 1) % rows(modal.section).len();
            }
            KeyCode::Char(' ') | KeyCode::Enter => modal.choose(),
            KeyCode::Char('x') => modal.draft = Default::default(),
            KeyCode::Char('a') => {
                let m = app.search_modal.take().unwrap();
                app.search_options = m.draft;
                app.filter_kind = yute::app::FilterKind::All;
                app.music_bias_disabled = true;
                trigger_search_fetch(app, tx, app.search_query.clone());
            }
            _ => {}
        }
        return;
    }
    if app.screen == Screen::Search && app.focus == Focus::Content && app.action_menu.is_none() {
        if key.code == KeyCode::Char('f') {
            app.search_modal = Some(yute::ui::search_filters::Modal {
                draft: app.search_options.clone(),
                ..Default::default()
            });
            return;
        }
        if key.code == KeyCode::Char('M') {
            app.music_bias_disabled = true;
            trigger_search_fetch(app, tx, app.search_query.clone());
            return;
        }
        if key.code == KeyCode::Backspace {
            if app.search_options.features.pop().is_none()
                && app.search_options.date.take().is_none()
                && app.search_options.duration.take().is_none()
            {
                app.search_options.kind = None;
                app.search_options.popularity = false;
                app.music_bias_disabled = true;
            }
            trigger_search_fetch(app, tx, app.search_query.clone());
            return;
        }
    }
    if let Some(modal) = &app.login_modal {
        if key.code == KeyCode::Esc
            || (key.code == KeyCode::Char('c')
                && key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL))
        {
            modal.cancelled.cancel();
            app.login_modal = None;
            app.auth_generation
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            app.status_text = "Sign-in cancelled".into();
        }
        return;
    }
    if app.focus == Focus::CommandLine {
        handle_command_input(app, key, tx);
        return;
    }
    if app.action_menu.is_some() {
        handle_item_menu(app, key, tx);
        return;
    }
    if app.setting_editor.is_some() {
        if let Some(saved) = ui::settings::handle_editor_key(app, key) {
            if saved {
                apply_stream_cache(app);
                app.theme = yute::theme::Theme::load(&app.config.general.theme);
                app.thumbs
                    .set_picker(yute::terminal::initial_picker(&app.config.general.graphics));
            }
            return;
        }
    }
    if app.focus == Focus::CommentInput {
        if key.code == KeyCode::Esc {
            app.focus = Focus::Content;
            app.comment_draft = None;
            return;
        }
        if key.code == KeyCode::Enter
            || (key.code == KeyCode::Char('s')
                && key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL))
        {
            post_comment_draft(app, tx);
            return;
        }
        if !app.comment_posting {
            edit_input(app, key);
        }
        return;
    }
    if app.pending_comment_delete.is_some() {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                confirm_delete_comment(app, tx);
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                app.pending_comment_delete = None;
                app.status_text = "Comment deletion cancelled".into();
            }
            _ => {}
        }
        return;
    }
    if app.focus == Focus::CommandLine {
        handle_command_input(app, key, tx);
        return;
    }
    if app.confirming_logout {
        app.confirming_logout = false;
        if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
            if let Some(index) = app.pending_remove.take() {
                if index == app.active_account_index {
                    activate_account(app, 0, tx.clone());
                }
                if let Some(account) = app.accounts.get(index) {
                    let id = account.id.clone();
                    match app.account_store.removal_job(index) {
                        Ok(job) => {
                            tokio::spawn(async move {
                                let result =
                                    tokio::task::spawn_blocking(job).await.unwrap_or_else(|_| {
                                        Err(anyhow::anyhow!("Credential worker failed"))
                                    });
                                let _ = tx.send(AppEvent::AccountRemoved(id, result)).await;
                            });
                            app.status_text = "Removing saved account…".into();
                        }
                        Err(_) => app.status_text = "Cannot remove this account".into(),
                    }
                }
            } else {
                logout(app);
            }
        } else {
            app.pending_remove = None;
        }
        return;
    }
    if app.account_picker {
        handle_account_picker(app, key, tx);
        return;
    }
    if app.screen == Screen::Accounts
        && app.focus == Focus::Content
        && matches!(key.code, KeyCode::Char('a' | 'd' | '1'..='9'))
    {
        handle_account_picker(app, key, tx);
        return;
    }

    if key
        .modifiers
        .contains(crossterm::event::KeyModifiers::CONTROL)
        && key.code == KeyCode::Char('c')
        && app.focus != Focus::SearchInput
    {
        request_quit(app);
        return;
    }
    if app.command_help.is_some() {
        if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
            app.command_help = None;
        } else if key.code == KeyCode::Char(':') {
            app.command_help = None;
            app.focus = Focus::CommandLine;
            app.cmd_input.clear();
        }
        return;
    }
    if app.members_modal.is_some() {
        match key.code {
            KeyCode::Esc => app.members_modal = None,
            KeyCode::Char('o') | KeyCode::Char('O') => {
                if let Some(modal) = app.members_modal.take() {
                    open_system_url(yute::actions::url(&Card::Video(modal.video)), tx);
                }
            }
            _ => {}
        }
        return;
    }

    // Quit confirmation is shared by explicit q and active-work :q/Ctrl-C.
    if app.confirming_quit {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                app.should_quit = true;
            }
            KeyCode::Enter if app.quit_confirm_yes => {
                app.should_quit = true;
            }
            KeyCode::Enter
            | KeyCode::Char('n')
            | KeyCode::Char('N')
            | KeyCode::Esc
            | KeyCode::Char('q') => {
                app.confirming_quit = false;
                app.quit_confirm_yes = false;
            }
            KeyCode::Left | KeyCode::Char('h') => app.quit_confirm_yes = true,
            KeyCode::Right | KeyCode::Char('l') => app.quit_confirm_yes = false,
            KeyCode::Tab | KeyCode::BackTab => app.quit_confirm_yes = !app.quit_confirm_yes,
            _ => {}
        }
        return;
    }

    if app.focus == Focus::CommandLine {
        handle_command_input(app, key, tx);
        return;
    }
    if app.focus == Focus::SearchInput {
        *keymap = KeymapState::new();
        app.which_key = false;
        if handle_search_clipboard(app, key).await {
            return;
        }
        use crossterm::event::KeyModifiers;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                app.focus = app.search_origin;
                app.search_origin = Focus::Content;
                app.search_input.clear();
                app.search_history.reset();
                app.input_cursor = None;
                app.search_anchor = None;
            }
            KeyCode::Up | KeyCode::Char('p' | 'P') if key.code == KeyCode::Up || ctrl => {
                app.search_input = app.search_history.previous(&app.search_input);
                app.search_notice = None;
                app.suggestion_index = None;
                app.input_cursor = None;
                app.search_anchor = None;
            }
            KeyCode::Down | KeyCode::Char('n' | 'N') if key.code == KeyCode::Down || ctrl => {
                if app.search_history.is_browsing() {
                    app.search_input = app.search_history.next_entry();
                }
                app.search_notice = None;
                app.suggestion_index = None;
                app.input_cursor = None;
                app.search_anchor = None;
            }
            KeyCode::Delete
                if app.search_history.is_browsing()
                    && app.search_anchor.is_none()
                    && app.input_cursor.is_none()
                    && !ctrl =>
            {
                if app.search_history.remove_current() {
                    app.search_input.clear();
                    persist_histories(app);
                }
                app.input_cursor = None;
                app.search_anchor = None;
            }
            KeyCode::Enter => {
                let query = app.search_input.trim().to_string();
                if !query.is_empty() {
                    app.search_history.record(&query);
                    persist_histories(app);
                    let local_filter =
                        app.screen == Screen::ChannelView && app.search_origin != Focus::Sidebar;
                    app.focus = Focus::Content;
                    app.search_origin = Focus::Content;
                    app.search_input.clear();
                    app.input_cursor = None;
                    app.search_anchor = None;
                    if local_filter {
                        app.filter_text = query.clone();
                        app.selected_index = 0;
                        app.scroll_row = 0;
                        app.status_text = format!("Channel filter: {query}");
                    } else {
                        dispatch_command(app, yute::commands::Command::Search(query), tx);
                    }
                }
            }
            _ => {
                edit_search(app, key);
            }
        }
        return;
    }

    if !keymap.has_pending()
        && key.code == KeyCode::Char('C')
        && !key.modifiers.intersects(
            crossterm::event::KeyModifiers::CONTROL | crossterm::event::KeyModifiers::ALT,
        )
        && !(app.screen == Screen::Help && app.help_filtering)
    {
        toggle_subtitles(app, tx);
        return;
    }
    if app.screen == Screen::Subscriptions {
        if key.code == KeyCode::Esc && app.subscription_filter_channel.is_some() {
            app.subscription_filter_channel = None;
            app.selected_index = 0;
            app.scroll_row = 0;
            app.status_text = "Subscription channel filter cleared".into();
            return;
        }
        if app.focus == Focus::SubscriptionsStrip {
            let channel_count = app.subscribed_channels.len();
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    app.subscriptions_strip_index = app.subscriptions_strip_index.saturating_sub(1);
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    app.subscriptions_strip_index =
                        (app.subscriptions_strip_index + 1).min(channel_count);
                }
                KeyCode::Char('j') | KeyCode::Down => app.focus = Focus::Content,
                KeyCode::Char('k') | KeyCode::Up => {}
                KeyCode::Esc => app.focus = Focus::Content,
                KeyCode::Enter => {
                    if app.subscriptions_strip_index == channel_count {
                        app.subscription_filter_channel = None;
                        app.focus = Focus::Content;
                        load_subscribed_channels(app, tx, true);
                    } else if let Some(card) = app
                        .subscribed_channels
                        .get(app.subscriptions_strip_index)
                        .cloned()
                    {
                        if let Card::Channel(channel) = &card {
                            mark_subscription_seen(app, &channel.id);
                        }
                        dispatch_open(app, yute::actions::activation(&card), tx);
                    }
                }
                KeyCode::Char('S') => {
                    if app.subscriptions_strip_index < channel_count {
                        dispatch_command(app, yute::commands::Command::Subscribe(false), tx);
                    }
                }
                KeyCode::Char(' ') => {
                    if let Some(Card::Channel(channel)) =
                        app.subscribed_channels.get(app.subscriptions_strip_index)
                    {
                        app.subscription_filter_channel = Some(channel.id.clone());
                        app.selected_index = 0;
                        app.scroll_row = 0;
                        app.status_text = format!("Subscriptions: {}", channel.title);
                    }
                }
                _ => {}
            }
            return;
        }
    }

    if app.screen == Screen::Watch
        && app.shorts.is_some()
        && app.focus == Focus::Content
        && key.modifiers.is_empty()
        && app.watch_pane == yute::app::WatchPane::Video
        && key.code == KeyCode::Char(' ')
    {
        app.player.send_command(IpcCommand::TogglePause);
        return;
    }
    // Explicit quit on every route; preserve gq and text entry.
    if key.code == KeyCode::Char('q')
        && key.modifiers.is_empty()
        && !keymap.has_pending()
        && !(app.screen == Screen::Help && app.help_filtering)
        && matches!(
            app.focus,
            Focus::Content | Focus::Sidebar | Focus::Chips | Focus::SubscriptionsStrip
        )
    {
        *keymap = KeymapState::new();
        confirm_explicit_quit(app);
        return;
    }

    if app.screen == Screen::Help {
        use crossterm::event::KeyModifiers;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
            app.help_filtering = false;
            app.help_filter.clear();
            app.nav_back();
            ensure_screen_loaded(app, tx);
            return;
        }
        if app.help_filtering {
            match key.code {
                KeyCode::Enter => app.help_filtering = false,
                KeyCode::Backspace => {
                    app.help_filter.pop();
                    app.help_scroll = 0;
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    app.help_filter.push(c);
                    app.help_scroll = 0;
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('/') => {
                app.help_filtering = true;
                app.help_scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.help_scroll = app.help_scroll.saturating_add(1)
            }
            KeyCode::Up | KeyCode::Char('k') => app.help_scroll = app.help_scroll.saturating_sub(1),
            KeyCode::Char('d') if ctrl => app.help_scroll = app.help_scroll.saturating_add(10),
            KeyCode::Char('u') if ctrl => app.help_scroll = app.help_scroll.saturating_sub(10),
            KeyCode::Char('g') => app.help_scroll = 0,
            KeyCode::Char('G') => {
                app.help_scroll = ui::help::entry_count(app)
                    .saturating_sub(1)
                    .min(u16::MAX as usize) as u16
            }
            _ => {}
        }
        return;
    }

    // Direct pane focus; retain numeric counts in ordinary feeds.
    if let Some(c) =
        yute::keymap::direct_pane(key, matches!(app.screen, Screen::Settings | Screen::Watch))
    {
        if matches!(
            app.focus,
            Focus::Sidebar | Focus::Content | Focus::Chips | Focus::SubscriptionsStrip
        ) {
            *keymap = KeymapState::new();
            app.which_key = false;
            match c {
                1 => {
                    app.sidebar_expanded = true;
                    app.focus = Focus::Sidebar;
                }
                2 | 3 => {
                    app.focus = Focus::Content;
                    if app.screen == Screen::Settings {
                        app.settings_group_focus = c == 2;
                    } else if app.screen == Screen::Watch {
                        app.watch_right_queue = false;
                        app.watch_pane = if c == 2 {
                            yute::app::WatchPane::Video
                        } else {
                            yute::app::WatchPane::Comments
                        };
                        if c == 3 {
                            ensure_comments(app, tx.clone());
                        }
                    }
                }
                _ => unreachable!(),
            }
            return;
        }
    }
    app.which_key = false;
    let in_watch = app.screen == Screen::Watch && app.focus != Focus::Sidebar;
    let Some((action, count)) = keymap.handle_key_with_config(key, in_watch, &app.config.keys)
    else {
        return;
    };

    if action == Action::CycleSubtitles {
        toggle_subtitles(app, tx);
        return;
    }
    if action == Action::ItemActions {
        open_item_menu(app);
        return;
    }
    if key.code == KeyCode::Char('T') && app.focus == Focus::Content && app.screen != Screen::Watch
    {
        if let Some(card) = app.selected_card() {
            yute::ui::text::toggle_selected(card.id());
        }
        app.status_text = "Selected title: original/transliterated toggle".into();
        return;
    }
    if action == Action::Quit {
        if key.code == KeyCode::Char('q') {
            confirm_explicit_quit(app);
        } else {
            request_quit(app);
        }
        return;
    }
    if matches!(action, Action::NavBackHistory | Action::NavForwardHistory) {
        if action == Action::NavBackHistory {
            if app.nav_history.is_empty() && app.screen == Screen::Home {
                return;
            }
            app.nav_back();
        } else {
            if app.nav_future.is_empty() {
                return;
            }
            app.nav_forward();
        }
        app.focus = Focus::Content;
        app.settings_group_focus = false;
        ensure_screen_loaded(app, tx);
        return;
    }
    if matches!(
        action,
        Action::SaveToPlaylist | Action::AddToWatchLater | Action::RemoveFromWatchLater
    ) && app.focus == Focus::Content
        && !matches!(
            app.screen,
            Screen::Settings | Screen::Accounts | Screen::Help
        )
    {
        if action == Action::SaveToPlaylist {
            let video = if app.screen == Screen::Watch
                && app.watch_pane != yute::app::WatchPane::Suggestions
            {
                app.player.current_video.is_some()
            } else {
                matches!(app.selected_card(), Some(Card::Video(_)))
            };
            if !video {
                app.status_text = "Select a video first".into();
                return;
            }
            open_item_menu(app);
            if app.action_menu.is_some() {
                handle_item_menu(
                    app,
                    crossterm::event::KeyEvent::new(
                        KeyCode::Char('s'),
                        crossterm::event::KeyModifiers::NONE,
                    ),
                    tx,
                );
            }
        } else {
            let card = if app.screen == Screen::Watch
                && app.watch_pane != yute::app::WatchPane::Suggestions
            {
                app.player.current_video.clone().map(Card::Video)
            } else {
                app.selected_card().cloned()
            };
            if let Some(card @ Card::Video(_)) = card {
                mutate_card(
                    app,
                    card,
                    if action == Action::RemoveFromWatchLater {
                        yute::actions::ItemAction::RemoveWatchLater
                    } else {
                        yute::actions::ItemAction::WatchLater
                    },
                    tx,
                );
            } else {
                app.status_text = "Select a video first".into();
            }
        }
        return;
    }
    if app.screen == Screen::Watch
        && app.focus != Focus::Sidebar
        && handle_watch_action(app, action, count, tx.clone())
    {
        return;
    }

    let destination = match action {
        Action::NavHome => Some(Screen::Home),
        Action::NavWatch => Some(Screen::Watch),
        Action::NavSubs => Some(Screen::Subscriptions),
        Action::NavHistory => Some(Screen::History),
        Action::NavWatchLater => Some(Screen::WatchLater),
        Action::NavLiked => Some(Screen::Liked),
        Action::NavPlaylists => Some(Screen::Playlists),
        Action::NavQueue => Some(Screen::Queue),
        Action::NavLocal => Some(Screen::LocalVideos),
        Action::NavAccounts => Some(Screen::Accounts),
        Action::NavSettings => Some(Screen::Settings),
        _ => None,
    };
    if let Some(screen) = destination {
        navigate_to_screen(app, screen, tx);
        return;
    }
    if action == Action::CommandLine {
        app.focus = Focus::CommandLine;
        app.cmd_input.clear();
        app.completion_base = None;
        app.completion_index = 0;
        app.command_history.reset();
        return;
    }
    if action == Action::FocusSearch {
        begin_search(app);
        return;
    }
    if app.screen == Screen::Settings {
        if matches!(
            action,
            Action::CenterSelection | Action::AlignTop | Action::AlignBottom
        ) {
            return;
        }
        if matches!(
            action,
            Action::CycleFocusForward | Action::CycleFocusBackward
        ) {
            let current = if app.focus == Focus::Sidebar {
                0
            } else if app.settings_group_focus {
                1
            } else {
                2
            };
            let first = if app.sidebar_expanded { 0 } else { 1 };
            let next = if action == Action::CycleFocusForward {
                if current >= 2 {
                    first
                } else {
                    current + 1
                }
            } else if current <= first {
                2
            } else {
                current - 1
            };
            app.focus = if next == 0 {
                Focus::Sidebar
            } else {
                Focus::Content
            };
            app.settings_group_focus = next == 1;
            return;
        }
    }
    if action == Action::CenterSelection && app.focus == Focus::Content {
        let columns = app.rendered_columns.max(1);
        let row = app.selected_index / columns;
        let half = app.rendered_rows.saturating_sub(1) / 2;
        app.scroll_row = row.saturating_sub(half);
        return;
    }
    if app.focus == Focus::Content && app.screen != Screen::Watch {
        if let Some(card) = app.selected_card().cloned() {
            let menu_action = match action {
                Action::LikeVideo => Some(yute::actions::ItemAction::Like),
                Action::DislikeVideo => Some(yute::actions::ItemAction::Dislike),
                Action::ToggleSubscribe => Some(yute::actions::ItemAction::Subscribe),
                Action::AddToWatchLater => Some(yute::actions::ItemAction::WatchLater),
                Action::RemoveFromWatchLater => Some(yute::actions::ItemAction::RemoveWatchLater),
                _ => None,
            };
            if let Some(a) = menu_action {
                mutate_card(app, card, a, tx);
                return;
            }
            if action == Action::Download {
                open_item_menu(app);
                if let Some(m) = &mut app.action_menu {
                    m.download = true;
                    m.stage = yute::actions::MenuStage::DownloadKind;
                }
                return;
            }
            if action == Action::PlayAll && matches!(card, Card::Playlist(_)) {
                queue_playlist(app, card, true, tx);
                return;
            }
            if action == Action::QueueAppend && matches!(card, Card::Playlist(_)) {
                queue_playlist(app, card, false, tx);
                return;
            }
        }
    }
    if app.screen == Screen::ChannelView
        && app.focus == Focus::Chips
        && action == Action::OpenBrowser
    {
        if let Some(yute::app::DetailRoute::Channel(route)) = &app.detail_route {
            let url = route
                .details
                .as_ref()
                .and_then(|details| details.join_url.clone())
                .unwrap_or_else(|| {
                    format!("https://www.youtube.com/channel/{}/join", route.channel.id)
                });
            open_system_url(url, tx);
        }
        return;
    }
    use yute::commands::{Command as AppCommand, CopyTarget};
    let command = match action {
        Action::NavChannel => Some(AppCommand::Channel),
        Action::OpenBrowser => Some(AppCommand::Open(false)),
        Action::YankUrl => Some(AppCommand::Copy(CopyTarget::Url)),
        Action::QueueAppend => Some(AppCommand::QueueAdd(false)),
        Action::QueuePrepend => Some(AppCommand::QueueAdd(true)),
        Action::NextItem => Some(AppCommand::Next),
        Action::PrevItem => Some(AppCommand::Prev),
        Action::ToggleMute => Some(AppCommand::Mute),
        _ => None,
    };
    if let Some(command) = command {
        dispatch_command(app, command, tx);
        return;
    }
    if app.focus == Focus::Sidebar {
        match action {
            Action::Up => {
                app.sidebar_index = app.sidebar_index.saturating_sub(count);
                return;
            }
            Action::Down => {
                app.sidebar_index = app
                    .sidebar_index
                    .saturating_add(count)
                    .min(ui::sidebar::row_count(app).saturating_sub(1));
                return;
            }
            Action::First => {
                app.sidebar_index = 0;
                return;
            }
            Action::Last => {
                app.sidebar_index = ui::sidebar::row_count(app).saturating_sub(1);
                return;
            }
            Action::Back => {
                app.focus = Focus::Content;
                return;
            }
            _ => {}
        }
    }
    if app.screen == Screen::ChannelView
        && matches!(action, Action::NextFilter | Action::PrevFilter)
        && !app.chips.is_empty()
    {
        switch_channel_server_chip(app, action == Action::NextFilter, tx);
        return;
    }
    if matches!(action, Action::NextFilter | Action::PrevFilter) {
        if !matches!(
            app.screen,
            Screen::Watch
                | Screen::Settings
                | Screen::Accounts
                | Screen::Help
                | Screen::ChannelView
        ) {
            let kinds = yute::app::FilterKind::all();
            let current = kinds
                .iter()
                .position(|kind| *kind == app.filter_kind)
                .unwrap_or(0);
            let next = if action == Action::NextFilter {
                (current + 1) % kinds.len()
            } else {
                (current + kinds.len() - 1) % kinds.len()
            };
            set_content_filter(app, kinds[next], tx.clone());
        }
        return;
    }
    if app.screen == Screen::ChannelView && matches!(action, Action::PrevChip | Action::NextChip) {
        switch_channel_tab(app, action == Action::NextChip, tx);
        return;
    }
    if action == Action::FocusSidebar {
        focus_sidebar(app);
        return;
    }
    if action == Action::ToggleSidebar {
        app.sidebar_expanded = !app.sidebar_expanded;
        app.focus = if app.sidebar_expanded {
            Focus::Sidebar
        } else {
            Focus::Content
        };
        persist_sidebar_state(app);
        return;
    }
    if action == Action::Help {
        app.help_scroll = 0;
        app.help_filter.clear();
        app.help_filtering = false;
        app.set_screen(Screen::Help);
        return;
    }

    if app.focus == Focus::Chips {
        match action {
            Action::PlayDefault if app.screen == Screen::ChannelView => {
                if let Some(yute::app::DetailRoute::Channel(route)) = &mut app.detail_route {
                    route.description_expanded = !route.description_expanded;
                }
                return;
            }
            Action::PlayDefault | Action::Down | Action::Back => {
                app.focus = Focus::Content;
                return;
            }
            Action::Left | Action::Right => {
                if app.screen == Screen::ChannelView {
                    switch_channel_tab(app, action == Action::Right, tx);
                } else {
                    let filters = yute::app::FilterKind::all();
                    let current = filters
                        .iter()
                        .position(|filter| *filter == app.filter_kind)
                        .unwrap_or(0);
                    let next = if action == Action::Right {
                        (current + 1) % filters.len()
                    } else {
                        (current + filters.len() - 1) % filters.len()
                    };
                    set_content_filter(app, filters[next], tx.clone());
                }
                return;
            }
            _ => {}
        }
    }
    for _ in 0..count {
        if app.screen == Screen::Settings && app.focus != Focus::Sidebar {
            match action {
                Action::Up => ui::settings::move_selection(app, false),
                Action::Down => ui::settings::move_selection(app, true),
                Action::Left => {
                    if app.settings_group_focus {
                        if app.sidebar_expanded {
                            app.focus = Focus::Sidebar;
                        }
                        return;
                    }
                    ui::settings::cycle_setting(app, false);
                    apply_stream_cache(app);
                    if app.config.save().is_err() {
                        app.status_text = "Could not save setting".into();
                    }
                }
                Action::Right => {
                    if app.settings_group_focus {
                        app.settings_group_focus = false;
                        return;
                    }
                    ui::settings::cycle_setting(app, true);
                    apply_stream_cache(app);
                    if app.config.save().is_err() {
                        app.status_text = "Could not save setting".into();
                    }
                }
                Action::PlayDefault => {
                    if app.settings_group_focus {
                        app.settings_group_focus = false;
                        return;
                    }
                    if !ui::settings::open_editor(app) {
                        ui::settings::cycle_setting(app, true);
                        apply_stream_cache(app);
                        if app.config.save().is_err() {
                            app.status_text = "Could not save setting".into();
                        }
                    }
                }
                Action::Back => {
                    app.nav_back();
                    ensure_screen_loaded(app, tx.clone());
                }
                Action::Quit | Action::ForceQuit => request_quit(app),
                Action::FocusSearch => {
                    app.settings_filtering = true;
                    app.settings_query.clear();
                    app.settings_group_focus = false;
                }
                _ => {}
            }
            return;
        }

        if app.screen == Screen::Accounts && app.focus != Focus::Sidebar {
            match action {
                Action::Up => {
                    app.accounts_cursor = app.accounts_cursor.saturating_sub(1);
                }
                Action::Down => {
                    app.accounts_cursor =
                        (app.accounts_cursor + 1).min(app.accounts.len().saturating_sub(1));
                }
                Action::PlayDefault | Action::Right => {
                    activate_account(app, app.accounts_cursor, tx.clone());
                }
                Action::Back => {
                    app.nav_back();
                    ensure_screen_loaded(app, tx.clone());
                }
                Action::Quit | Action::ForceQuit => request_quit(app),
                Action::FocusSearch => begin_search(app),
                _ => {}
            }
            return;
        }

        let grid_cols = app.rendered_columns;

        match action {
            Action::Quit => request_quit(app),
            Action::Back => {
                if app.screen == Screen::Watch {
                    app.nav_back();
                    ensure_screen_loaded(app, tx.clone());
                } else if app.focus == Focus::Sidebar {
                    app.focus = Focus::Content;
                } else {
                    app.nav_back();
                    ensure_screen_loaded(app, tx.clone());
                }
            }
            Action::ForceQuit => request_quit(app),
            Action::Up => {
                if app.screen == Screen::Subscriptions
                    && app.focus == Focus::Content
                    && app.selected_index < grid_cols.max(1)
                    && !app.subscribed_channels.is_empty()
                    && app.config.ui.subscriptions_strip != "off"
                    && app.terminal_height >= 28
                {
                    app.focus = Focus::SubscriptionsStrip;
                    app.subscriptions_strip_index = app
                        .subscriptions_strip_index
                        .min(app.subscribed_channels.len());
                } else if app.screen == Screen::ChannelView
                    && app.focus == Focus::Content
                    && app.selected_index < grid_cols.max(1)
                {
                    app.focus = Focus::Chips;
                } else if app.screen == Screen::Watch {
                    if app.watch_right_mode == yute::app::WatchRightMode::Comments {
                        app.comments_cursor = app.comments_cursor.saturating_sub(1);
                    } else {
                        app.selected_index = app.selected_index.saturating_sub(1);
                    }
                } else if app.focus == Focus::Sidebar {
                    app.sidebar_index = app.sidebar_index.saturating_sub(1);
                } else {
                    app.selected_index = app.selected_index.saturating_sub(grid_cols);
                }
            }
            Action::Down => {
                if app.screen == Screen::Watch {
                    if app.watch_right_mode == yute::app::WatchRightMode::Comments {
                        let total_comments = app
                            .watch_data
                            .as_ref()
                            .map(|w| w.comments.len())
                            .unwrap_or(0);
                        if total_comments > 0 {
                            app.comments_cursor =
                                (app.comments_cursor + 1).min(total_comments.saturating_sub(1));
                        }
                    } else if let Some(watch) = &app.watch_data {
                        app.selected_index =
                            (app.selected_index + 1).min(watch.up_next.len().saturating_sub(1));
                    }
                } else if app.focus == Focus::Sidebar {
                    app.sidebar_index =
                        (app.sidebar_index + 1).min(ui::sidebar::row_count(app).saturating_sub(1));
                } else {
                    let total = app.filtered_count();
                    if total > 0 {
                        app.selected_index = (app.selected_index + grid_cols).min(total - 1);
                    }
                }
            }
            Action::Left => {
                if app.focus == Focus::Content && !app.selected_index.is_multiple_of(grid_cols) {
                    app.selected_index = app.selected_index.saturating_sub(1);
                }
            }
            Action::Right => {
                let total = app.filtered_count();
                if app.focus == Focus::Content
                    && app.selected_index % grid_cols + 1 < grid_cols
                    && app.selected_index + 1 < total
                {
                    app.selected_index += 1;
                }
            }
            Action::PageDown | Action::PageUp | Action::HalfPageDown | Action::HalfPageUp => {
                let rows = if matches!(action, Action::HalfPageDown | Action::HalfPageUp) {
                    (app.rendered_rows / 2).max(1)
                } else {
                    app.rendered_rows
                };
                let step = rows
                    .saturating_mul(app.rendered_columns)
                    .saturating_mul(count);
                if matches!(action, Action::PageUp | Action::HalfPageUp) {
                    app.selected_index = app.selected_index.saturating_sub(step);
                } else {
                    app.selected_index = app
                        .selected_index
                        .saturating_add(step)
                        .min(app.filtered_count().saturating_sub(1));
                }
            }
            Action::First => {
                if app.focus == Focus::Sidebar {
                    app.sidebar_index = 0;
                } else {
                    app.selected_index = 0;
                }
            }
            Action::Last => {
                if app.focus == Focus::Sidebar {
                    app.sidebar_index = ui::sidebar::row_count(app).saturating_sub(1);
                } else {
                    let total = app.filtered_count();
                    if total > 0 {
                        app.selected_index = total - 1;
                    }
                }
            }
            Action::CycleFocusForward | Action::CycleFocusBackward => {
                let mut panes = Vec::with_capacity(3);
                if app.sidebar_expanded {
                    panes.push(Focus::Sidebar);
                }
                let show_filters = !matches!(
                    app.screen,
                    Screen::Watch | Screen::Settings | Screen::Accounts | Screen::Help
                );
                if show_filters {
                    panes.push(Focus::Chips);
                }
                if app.screen == Screen::Subscriptions && !app.subscribed_channels.is_empty() {
                    panes.push(Focus::SubscriptionsStrip);
                }
                panes.push(Focus::Content);
                let current = panes
                    .iter()
                    .position(|focus| *focus == app.focus)
                    .unwrap_or(0);
                let next = if action == Action::CycleFocusForward {
                    (current + 1) % panes.len()
                } else {
                    (current + panes.len() - 1) % panes.len()
                };
                app.focus = panes[next];
            }
            Action::PrevChip => {
                if !app.chips.is_empty() {
                    app.active_chip_index = app.active_chip_index.saturating_sub(1);
                    switch_chip(app, tx.clone());
                }
            }
            Action::NextChip => {
                if !app.chips.is_empty() {
                    app.active_chip_index = (app.active_chip_index + 1).min(app.chips.len() - 1);
                    switch_chip(app, tx.clone());
                }
            }
            Action::FocusSearch => begin_search(app),
            Action::Filter => {
                set_content_filter(app, app.filter_kind.next(), tx.clone());
            }
            Action::ToggleViewMode => {
                app.toggle_view_mode();
                app.status_text = format!("View: {:?}", app.current_view_mode());
            }
            Action::CommandLine => {
                app.focus = Focus::CommandLine;
                app.cmd_input.clear();
                app.completion_base = None;
                app.completion_index = 0;
                app.command_history.reset();
            }
            Action::Refresh | Action::HardRefresh => {
                if app.continuation_failed && action == Action::Refresh {
                    app.continuation_failed = false;
                    maybe_continue_feed(app, tx.clone());
                } else {
                    refresh_current_feed(app, tx.clone());
                }
            }
            Action::PlayDefault => {
                if app.focus == Focus::Sidebar {
                    activate_sidebar_item(app, tx.clone());
                } else {
                    play_selected_card(app, tx.clone());
                }
            }
            Action::PlayWindow => {
                play_selected_card(app, tx.clone());
            }
            Action::PauseResume => {
                app.player.send_command(IpcCommand::TogglePause);
            }
            Action::SeekBack5 => {
                send_player_command(app, IpcCommand::Seek(-5.0, true));
            }
            Action::SeekForward5 => {
                send_player_command(app, IpcCommand::Seek(5.0, true));
            }
            Action::SeekBack30 => {
                send_player_command(app, IpcCommand::Seek(-30.0, true));
            }
            Action::SeekForward30 => {
                send_player_command(app, IpcCommand::Seek(30.0, true));
            }
            Action::VolumeUp => {
                app.player.send_command(IpcCommand::AdjustVolume(5.0));
            }
            Action::VolumeDown => {
                app.player.send_command(IpcCommand::AdjustVolume(-5.0));
            }
            Action::SpeedUp => adjust_channel_speed(app, 0.25),
            Action::SpeedDown => adjust_channel_speed(app, -0.25),
            Action::ToggleDescription => {
                app.show_description = !app.show_description;
            }
            Action::ToggleFullscreen => {
                app.player.send_command(IpcCommand::ToggleFullscreen);
            }
            Action::NavBackHistory => {
                app.nav_back();
                ensure_screen_loaded(app, tx.clone());
            }
            Action::NavForwardHistory => {
                app.nav_forward();
                ensure_screen_loaded(app, tx.clone());
            }
            Action::ToggleChat => {
                dispatch_command(app, AppCommand::Chat("hide".into()), tx.clone());
            }
            Action::ToggleStats => {
                dispatch_command(app, AppCommand::Stats, tx.clone());
            }
            Action::StopPlayback => {
                stop_live_chat(app);
                app.cancel_caption_request();
                app.shorts = None;
                app.checkpoint_playback(true);
                app.sponsor_generation = app.sponsor_generation.wrapping_add(1);
                if let Some(task) = app.sponsor_request.take() {
                    task.abort();
                }
                app.sponsor_tracker = None;
                app.watch_tracker = None;
                app.player.stop_playback();
            }
            Action::LikeVideo => {
                dispatch_command(app, yute::commands::Command::Like(true), tx.clone())
            }
            Action::DislikeVideo => {
                if !authenticated(app) {
                    app.status_text = "Login required for ratings — use :login".into();
                } else if let Some(video) = &app.player.current_video {
                    perform_mutation(
                        app,
                        yute::actions::AccountMutation::Dislike {
                            video_id: video.id.clone(),
                        },
                        tx.clone(),
                    );
                }
            }
            Action::ToggleSubscribe => {
                let current =
                    if let Some(yute::app::DetailRoute::Channel(route)) = &app.detail_route {
                        route.subscribed
                    } else {
                        app.watch_data.as_ref().and_then(|w| w.is_subscribed)
                    };
                if let Some(current) = current {
                    dispatch_command(
                        app,
                        yute::commands::Command::Subscribe(!current),
                        tx.clone(),
                    );
                } else {
                    app.status_text =
                        "Subscription state unavailable — use :subscribe or :unsubscribe".into();
                }
            }
            Action::ToggleComments => {
                ensure_comments(app, tx.clone());
            }

            _ => {}
        }
    }
}

fn set_content_filter(app: &mut App, kind: yute::app::FilterKind, tx: Sender<AppEvent>) {
    use yute::app::{FilterKind, TabState};
    if app.screen == Screen::Search {
        use yute_core::search::{Feature, Kind};
        app.filter_kind = kind;
        app.search_options.kind = match kind {
            FilterKind::Videos | FilterKind::Shorts | FilterKind::Live => Some(Kind::Video),
            FilterKind::Channels => Some(Kind::Channel),
            FilterKind::Playlists => Some(Kind::Playlist),
            _ => None,
        };
        app.search_options.features.retain(|f| *f != Feature::Live);
        if kind == FilterKind::Live {
            app.search_options.features.push(Feature::Live);
        }
        trigger_search_fetch(app, tx, app.search_query.clone());
        return;
    }
    let source = if matches!(
        kind,
        FilterKind::Shorts | FilterKind::Live | FilterKind::Channels
    ) {
        kind
    } else {
        FilterKind::All
    };
    let mut fetch = false;
    let mut restored = false;
    if app.screen == Screen::Home && source != app.home_source {
        // The Channels tab is account-backed state, not another Home browse page.
        // Keep it out of the Home page cache so a late/default Home response can
        // never replace subscribed channels (or vice versa).
        if app.home_source != FilterKind::Channels && !app.items.is_empty() {
            app.home_pages.insert(
                app.home_source,
                TabState {
                    items: std::mem::take(&mut app.items),
                    continuation: app.continuation_token.take(),
                    selected: app.selected_index,
                    scroll: app.scroll_row,
                },
            );
        }
        app.feed_generation = app.feed_generation.wrapping_add(1);
        app.home_source = source;
        app.is_loading = false;
        app.is_loading_more = false;
        app.continuation_failed = false;
        if source == FilterKind::Channels {
            app.items.clear();
            app.continuation_token = None;
        } else if let Some(page) = app.home_pages.remove(&source) {
            app.items = page.items;
            app.continuation_token = page.continuation;
            app.selected_index = page.selected;
            app.scroll_row = page.scroll;
            restored = true;
        } else {
            app.items.clear();
            fetch = true;
        }
    }
    app.filter_kind = kind;
    app.filter_text.clear();
    if !restored {
        app.selected_index = 0;
        app.scroll_row = 0;
    }
    app.refresh_channel_items();
    app.status_text = format!("Filter: {}", kind.label());
    if app.screen == Screen::Home && source == FilterKind::Channels {
        app.channel_items.clear();
        load_subscribed_channels(app, tx, true);
        return;
    }
    if fetch {
        let backend = Arc::clone(&app.backend);
        let generation = app.begin_feed_request();
        tokio::spawn(async move {
            let result = match source {
                FilterKind::Shorts => {
                    backend
                        .home_category(yute::backend::models::HomeCategory::Shorts)
                        .await
                }
                FilterKind::Live => {
                    backend
                        .home_category(yute::backend::models::HomeCategory::Live)
                        .await
                }
                _ => backend.home(None).await,
            };
            let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
        });
    }
}

fn open_item_menu(app: &mut App) {
    let card = if app.screen == Screen::Watch && app.watch_pane != yute::app::WatchPane::Suggestions
    {
        app.player.current_video.clone().map(Card::Video)
    } else if app.focus == Focus::Content {
        app.selected_card().cloned()
    } else {
        None
    };
    let Some(card) = card else {
        app.status_text = "Select a video, playlist or channel first".into();
        return;
    };
    open_card_menu(app, card);
}
fn open_card_menu(app: &mut App, card: Card) {
    app.menu_request = app.menu_request.wrapping_add(1);
    app.action_menu = Some(yute::actions::ActionMenu {
        request: app.menu_request,
        card,
        cursor: 0,
        stage: yute::actions::MenuStage::Actions,
        download: false,
        ffmpeg: app.ffmpeg,
        formats: None,
        cancelled: yute_core::oauth::CancellationToken::new(),
        playlists: vec![],
        message: String::new(),
    });
}
fn resolve_menu_formats(app: &mut App, audio: bool, tx: Sender<AppEvent>) {
    let Some(menu) = &mut app.action_menu else {
        return;
    };
    menu.stage = yute::actions::MenuStage::LoadingFormats;
    menu.cursor = 0;
    menu.message.clear();
    let id = menu.card.id().to_string();
    let request = menu.request;
    let cancelled = menu.cancelled.clone();
    let resolver = app.format_resolver.clone();
    tokio::spawn(async move {
        let result = resolver.resolve(&id, cancelled).await;
        let _ = tx.send(AppEvent::MenuFormats(request, audio, result)).await;
    });
}
fn handle_item_menu(app: &mut App, key: crossterm::event::KeyEvent, tx: Sender<AppEvent>) {
    use crossterm::event::KeyModifiers;
    use yute::actions::{ItemAction, MenuStage};
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        request_quit(app);
        return;
    }
    if key.code == KeyCode::Esc {
        app.action_menu = None;
        return;
    }
    let entries = yute::actions::visible_entries(app, &app.action_menu.as_ref().unwrap().card);
    let menu = app.action_menu.as_mut().unwrap();
    let count = match menu.stage {
        MenuStage::Actions => entries.len(),
        MenuStage::PlayAs => 3,
        MenuStage::VideoFormats
        | MenuStage::AudioFormats
        | MenuStage::DownloadKind
        | MenuStage::PlaylistVideo
        | MenuStage::PlaylistAudio => menu.media_rows().len(),
        _ => menu.playlists.len(),
    };
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => {
            menu.cursor = (menu.cursor + 1).min(count.saturating_sub(1));
            menu.message.clear();
            return;
        }
        KeyCode::Char('k') | KeyCode::Up => {
            menu.cursor = menu.cursor.saturating_sub(1);
            menu.message.clear();
            return;
        }
        KeyCode::Enter => {}
        KeyCode::Char(c) if menu.stage == MenuStage::Actions => {
            if let Some(i) = entries.iter().position(|e| e.key == c) {
                menu.cursor = i;
            } else {
                return;
            }
        }
        _ => return,
    }
    if matches!(
        menu.stage,
        MenuStage::LoadingPlaylists | MenuStage::LoadingFormats
    ) {
        return;
    }
    if menu.stage == MenuStage::DownloadKind {
        let audio = menu.cursor == 1;
        menu.cursor = 0;
        if matches!(menu.card, Card::Playlist(_)) {
            menu.stage = if audio {
                MenuStage::PlaylistAudio
            } else {
                MenuStage::PlaylistVideo
            };
        } else {
            resolve_menu_formats(app, audio, tx);
        }
        return;
    }
    if matches!(
        menu.stage,
        MenuStage::PlaylistVideo | MenuStage::PlaylistAudio
    ) {
        let Some((_, choice)) = menu.media_rows().get(menu.cursor).cloned() else {
            return;
        };
        let mode = if menu.stage == MenuStage::PlaylistAudio {
            yute_core::downloads::Mode::Audio(choice)
        } else {
            yute_core::downloads::Mode::Video(choice.trim_end_matches('p').parse().ok())
        };
        let card = menu.card.clone();
        app.action_menu = None;
        start_download_mode(app, card, mode, tx);
        return;
    }
    if menu.stage == MenuStage::PlayAs {
        match menu.cursor {
            0 | 1 => {
                let audio = menu.cursor == 1;
                resolve_menu_formats(app, audio, tx);
            }
            _ => {
                let card = menu.card.clone();
                app.action_menu = None;
                dispatch_open(app, yute::actions::activation(&card), tx);
            }
        }
        return;
    }
    if matches!(
        menu.stage,
        MenuStage::VideoFormats | MenuStage::AudioFormats
    ) {
        let Some((_, selector)) = menu.media_rows().get(menu.cursor).cloned() else {
            return;
        };
        let Card::Video(video) = menu.card.clone() else {
            return;
        };
        if menu.download {
            let mode = if let Some(kind) = selector.strip_prefix("convert:") {
                yute_core::downloads::Mode::Audio(kind.into())
            } else {
                if selector.is_empty() {
                    yute_core::downloads::Mode::Video(None)
                } else {
                    yute_core::downloads::Mode::Exact(selector)
                }
            };
            let card = menu.card.clone();
            app.action_menu = None;
            start_download_mode(app, card, mode, tx);
            return;
        }
        let mut config = app.config.clone();
        if !selector.is_empty() {
            config.playback.max_resolution = "manual".into();
            config.playback.ytdl_format = selector;
        }
        app.action_menu = None;
        let mut video = video;
        apply_local_resume(app, &mut video);
        let id = video.id.clone();
        app.status_text = match app.player.play_video(video, &config) {
            Ok(()) => {
                app.watch_tracker = if app.private_session {
                    None
                } else {
                    Some(yute_core::player::tracking::WatchTracker::new(&id))
                };
                request_sponsor_segments(app, tx.clone());
                "Starting external MPV with selected format".into()
            }
            Err(_) => "Could not start MPV; run yute doctor".into(),
        };
        return;
    }
    if menu.stage == MenuStage::Playlists {
        let Some(playlist) = menu.playlists.get(menu.cursor) else {
            return;
        };
        let Card::Video(video) = &menu.card else {
            return;
        };
        let id = video.id.clone();
        let playlist = playlist.id.clone();
        let backend = Arc::clone(&app.backend);
        let generation = app
            .auth_generation
            .load(std::sync::atomic::Ordering::SeqCst);
        app.action_menu = None;
        app.status_text = "Saving to playlist…".into();
        tokio::spawn(async move {
            let result = backend.save_to_playlist(&playlist, &id).await;
            let _ = tx.send(AppEvent::PlaylistSaved(generation, result)).await;
        });
        return;
    }
    let Some(entry) = entries.get(menu.cursor) else {
        return;
    };
    if let Some(reason) = entry.unavailable {
        menu.message = reason.into();
        return;
    }
    let action = entry.action;
    let card = menu.card.clone();
    let request = menu.request;
    if action == ItemAction::PlaySelect {
        menu.stage = MenuStage::PlayAs;
        menu.cursor = 0;
        return;
    }
    if action == ItemAction::Audio {
        resolve_menu_formats(app, true, tx);
        return;
    }
    if action == ItemAction::Download {
        menu.download = true;
        menu.stage = MenuStage::DownloadKind;
        menu.cursor = 0;
        return;
    }
    if action == ItemAction::Save {
        menu.stage = MenuStage::LoadingPlaylists;
        menu.message.clear();
        let backend = Arc::clone(&app.backend);
        let id = card.id().to_string();
        tokio::spawn(async move {
            let result = backend.playlist_destinations(&id).await;
            let _ = tx.send(AppEvent::MenuPlaylists(request, result)).await;
        });
        return;
    }
    app.action_menu = None;
    match action {
        ItemAction::Like
        | ItemAction::Dislike
        | ItemAction::WatchLater
        | ItemAction::RemoveWatchLater
        | ItemAction::Subscribe
        | ItemAction::RemoveHistory => mutate_card(app, card, action, tx),
        ItemAction::QueuePlaylist => queue_playlist(app, card, false, tx),
        ItemAction::PlayAll => queue_playlist(app, card, true, tx),
        ItemAction::PlaySelect | ItemAction::Audio => unreachable!("handled before closing menu"),
        ItemAction::Play => match card {
            Card::Playlist(p) => queue_playlist(app, Card::Playlist(p), true, tx),
            _ => dispatch_open(app, yute::actions::activation(&card), tx),
        },
        ItemAction::Browse => dispatch_open(app, yute::actions::activation(&card), tx),
        ItemAction::Browser => open_system_url(yute::actions::url(&card), tx),
        ItemAction::CopyUrl => copy_to_clipboard(yute::actions::url(&card), tx),
        ItemAction::CopyTitle => copy_to_clipboard(card.title().into(), tx),
        ItemAction::Queue => {
            if let Card::Video(v) = card {
                app.player.queue.push_back(v);
                sync_queue_view(app);
                app.status_text = "Added to queue".into();
            }
        }
        ItemAction::Channel => {
            if let Some(c) = yute::actions::channel_of(&card) {
                dispatch_open(app, yute::actions::OpenAction::OpenChannel(c), tx);
            }
        }
        ItemAction::Download => start_download(app, card, tx),
        ItemAction::CancelDownload => pause_download(app),
        ItemAction::Save => {}
    }
}
fn open_system_url(url: String, tx: Sender<AppEvent>) {
    tokio::spawn(async move {
        let result = tokio::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
        let _ = tx
            .send(AppEvent::StatusMessage(
                if result.is_ok_and(|s| s.success()) {
                    "Opened in system browser"
                } else {
                    "Could not open URL — check xdg-open"
                }
                .into(),
            ))
            .await;
    });
}
fn start_download(app: &mut App, card: Card, tx: Sender<AppEvent>) {
    match yute_core::downloads::parse_mode("video", &app.config) {
        Ok((_, mode)) => start_download_mode(app, card, mode, tx),
        Err(error) => app.status_text = error.to_string(),
    }
}
fn start_download_mode(
    app: &mut App,
    card: Card,
    mode: yute_core::downloads::Mode,
    tx: Sender<AppEvent>,
) {
    start_download_job(app, card, mode, None, tx);
}
fn start_download_job(
    app: &mut App,
    card: Card,
    mode: yute_core::downloads::Mode,
    exact_height: Option<u32>,
    tx: Sender<AppEvent>,
) {
    if app.private_session {
        app.status_text = "Downloads are disabled in private browsing".into();
        return;
    }
    if matches!(card, Card::Channel(_)) {
        app.status_text = "Select a video or playlist to download".into();
        return;
    }
    use yute_core::downloads::{Checkpoint, DownloadPhase, Request};
    let result = (|| -> anyhow::Result<()> {
        let mut options = app.config.downloads.clone();
        let directory = std::path::absolute(yute_core::config::resolve_path(&options.directory))?;
        options.directory = directory
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Download path is not UTF-8"))?
            .to_owned();
        let record = Checkpoint {
            queue_ticket: None,
            request: Request {
                url: yute::actions::url(&card),
                playlist: matches!(card, Card::Playlist(_)),
                mode,
                ffmpeg: app.ffmpeg,
            },
            video_id: card.id().to_owned(),
            exact_height,
            options,
            preferred_codec: app.config.playback.preferred_codec.clone(),
            phase: DownloadPhase::Running,
        };
        let namespace = app.account_store.cache_namespace();
        let path = Checkpoint::path(&namespace)?;
        let _guard = yute_core::state_lock::acquire(&path)?;
        let active = Checkpoint::load(&path)?;
        let queue_path = yute_core::downloads::PendingQueue::path(&namespace)?;
        let mut queue = yute_core::downloads::PendingQueue::load(&queue_path)?;
        if queue.reconcile_active(active.as_ref()) {
            queue.save(&queue_path)?;
        }
        if app.download_active
            || active.is_some_and(|r| r.retryable())
            || !queue.entries().is_empty()
            || app.download_task.as_ref().is_some_and(|t| !t.is_finished())
        {
            queue.push(record)?;
            queue.save(&queue_path)?;
            app.status_text = format!(
                "Download queued · {} pending · :download next",
                queue.entries().len()
            );
            Ok(())
        } else {
            launch_download_checkpoint(app, path, record, tx)
        }
    })();
    if let Err(e) = result {
        app.status_text = format!("Download: {e}");
    }
}

fn update_download_checkpoint(app: &mut App, phase: yute_core::downloads::DownloadPhase) -> bool {
    let Some((path, mut record)) = app.download_checkpoint.take() else {
        return true;
    };
    record.phase = phase;
    let saved = record.save(&path).is_ok();
    app.download_lock = None;
    saved
}

fn pause_download(app: &mut App) {
    app.download_auto = None;
    if !app.download_active {
        app.status_text = "No active download".into();
        return;
    }
    app.download_request = app.download_request.wrapping_add(1);
    // Retain the handle until cancellation completes, preventing overlapping retries.
    if let Some(task) = &app.download_task {
        task.abort();
    }
    app.download_active = false;
    let saved = update_download_checkpoint(app, yute_core::downloads::DownloadPhase::Paused);
    app.status_text = if saved {
        "Download paused · :download resume".into()
    } else {
        "Download stopped; checkpoint update failed".into()
    };
}

fn download_checkpoint_command(
    app: &mut App,
    action: &str,
    tx: Sender<AppEvent>,
) -> anyhow::Result<()> {
    use yute_core::downloads::Checkpoint;
    anyhow::ensure!(
        !app.private_session,
        "Downloads are disabled in private browsing"
    );
    if action == "pause" {
        pause_download(app);
        return Ok(());
    }
    if action == "run" {
        let namespace = app.account_store.cache_namespace();
        if !app.download_active {
            let path = Checkpoint::path(&namespace)?;
            let action = if Checkpoint::load(&path)?.is_some_and(|r| r.retryable()) {
                "resume"
            } else {
                "next"
            };
            download_checkpoint_command(app, action, tx)?;
        } else {
            anyhow::ensure!(
                app.download_checkpoint
                    .as_ref()
                    .is_some_and(|(p, _)| Checkpoint::path(&namespace).is_ok_and(|v| v == *p)),
                "Another account has an active download"
            );
        }
        app.download_auto = Some(namespace);
        return Ok(());
    }
    let namespace = app.account_store.cache_namespace();
    let path = Checkpoint::path(&namespace)?;
    let _guard = yute_core::state_lock::acquire(&path)?;
    if matches!(action, "list" | "next") || action.starts_with("remove ") {
        use yute_core::downloads::PendingQueue;
        let queue_path = PendingQueue::path(&namespace)?;
        let mut queue = PendingQueue::load(&queue_path)?;
        let active = Checkpoint::load(&path)?;
        if queue.reconcile_active(active.as_ref()) {
            queue.save(&queue_path)?;
        }
        if action == "list" {
            let rows = queue
                .entries()
                .iter()
                .enumerate()
                .take(10)
                .map(|(i, r)| format!("{}  {}  {:?}", i + 1, r.video_id, r.request.mode))
                .collect::<Vec<_>>();
            app.command_help = Some(format!("Pending downloads ({} total; first 10)\n\n{}\n\n:download next · :download remove <number>", queue.entries().len(), rows.join("\n")));
        } else if let Some(n) = action.strip_prefix("remove ") {
            queue.remove(n.parse()?)?;
            queue.save(&queue_path)?;
            app.status_text = "Removed pending download (files preserved)".into();
        } else {
            anyhow::ensure!(
                !app.download_active && app.download_task.as_ref().is_none_or(|t| t.is_finished()),
                "A download is running or still stopping"
            );
            anyhow::ensure!(
                !active.is_some_and(|r| r.retryable()),
                "Resume the incomplete download before starting the next"
            );
            let record = queue
                .prepare_head()
                .ok_or_else(|| anyhow::anyhow!("No pending downloads"))?;
            queue.save(&queue_path)?;
            launch_download_checkpoint(app, path.clone(), record, tx)?;
            queue.remove(1)?;
            queue.save(&queue_path)?;
        }
        return Ok(());
    }
    let mut record = Checkpoint::load(&path)?
        .ok_or_else(|| anyhow::anyhow!("No saved download for this account"))?;
    if action == "discard" {
        anyhow::ensure!(
            !app.download_active && app.download_task.as_ref().is_none_or(|t| t.is_finished()),
            "Pause the active download first"
        );
        let _active = yute_core::state_lock::acquire(&path.with_extension("active"))?;
        anyhow::ensure!(record.retryable(), "No incomplete download");
        record.phase = yute_core::downloads::DownloadPhase::Abandoned;
        record.save(&path)?;
        app.download_auto = None;
        app.status_text = "Incomplete request discarded; partial files preserved".into();
        return Ok(());
    }
    if action == "status" {
        app.status_text = format!(
            "Last download · {:?} · {:?}",
            record.phase, record.request.mode
        );
        if record.phase == yute_core::downloads::DownloadPhase::Running && !app.download_active {
            app.status_text = "Interrupted download · :download resume".into();
        }
        return Ok(());
    }
    anyhow::ensure!(
        record.retryable(),
        "Last request already completed or discarded"
    );
    launch_download_checkpoint(app, path, record, tx)
}

fn launch_download_checkpoint(
    app: &mut App,
    path: std::path::PathBuf,
    mut record: yute_core::downloads::Checkpoint,
    tx: Sender<AppEvent>,
) -> anyhow::Result<()> {
    use yute_core::downloads::DownloadPhase;
    anyhow::ensure!(
        !app.download_active && app.download_task.as_ref().is_none_or(|t| t.is_finished()),
        "A download is running or still stopping"
    );
    let active_lock = Arc::new(yute_core::state_lock::acquire(
        &path.with_extension("active"),
    )?);
    record.phase = DownloadPhase::Running;
    record.request.ffmpeg = app.ffmpeg;
    record.save(&path)?;
    let mut config = app.config.clone();
    config.downloads = record.options.clone();
    config.playback.preferred_codec = record.preferred_codec.clone();
    let resolver = app.format_resolver.clone();
    let video_id = record.video_id.clone();
    let exact_height = record.exact_height;
    let mut job = record.request.clone();
    app.download_checkpoint = Some((path, record));
    app.download_lock = Some(active_lock.clone());
    app.download_active = true;
    app.download_request = app.download_request.wrapping_add(1);
    let request = app.download_request;
    app.status_text = if exact_height.is_some() {
        "Resolving download formats...".into()
    } else {
        "Starting download...".into()
    };
    let task = tokio::spawn(async move {
        let _active_lock = active_lock;
        if let Some(height) = exact_height {
            let result = async {
                let formats = resolver.resolve(&video_id, Default::default()).await?;
                let selected = formats.video(Some(height), None, Some(&config.playback.preferred_codec))?;
                if selected.height != Some(height) {
                    anyhow::bail!("{height}p is not available for this video; use the download menu to choose an available quality");
                }
                formats.selector(&selected.id)
            }.await;
            match result {
                Ok(selector) => job.mode = yute_core::downloads::Mode::Exact(selector),
                Err(error) => {
                    drop(_active_lock);
                    let _ = tx
                        .send(AppEvent::DownloadComplete(request, Err(error)))
                        .await;
                    return;
                }
            }
        }
        let (updates, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let run = yute_core::downloads::run(job, config, updates);
        tokio::pin!(run);
        loop {
            tokio::select! {Some(p)=rx.recv()=>{let speed=p.speed_bytes_per_sec.map(|n|format!(" · {:.1} MiB/s",n/1048576.0)).unwrap_or_default();let eta=p.eta_seconds.map(|n|format!(" · ETA {}s",n)).unwrap_or_default();let text=format!("Download · {}/{} · {}{speed}{eta}",p.item.unwrap_or(1),p.total.map(|n|n.to_string()).unwrap_or_else(||"?".into()),p.percent);let _=tx.send(AppEvent::DownloadStatus(request,text)).await;},result=&mut run=>{drop(_active_lock);let _=tx.send(AppEvent::DownloadComplete(request,result)).await;break;}}
        }
    });
    app.download_task = Some(task.abort_handle());
    Ok(())
}

fn handle_watch_action(app: &mut App, action: Action, count: usize, tx: Sender<AppEvent>) -> bool {
    use yute::app::WatchPane;
    if action == Action::CycleSubtitles {
        toggle_subtitles(app, tx);
        return true;
    }

    if app.shorts.is_some() && app.watch_pane == WatchPane::Video {
        match action {
            Action::Down => {
                advance_short(app, true, tx);
                return true;
            }
            Action::Up => {
                advance_short(app, false, tx);
                return true;
            }
            Action::Back => {
                exit_shorts(app, tx);
                return true;
            }
            _ => {}
        }
    }
    match action {
        Action::CycleFocusForward | Action::CycleFocusBackward | Action::Left | Action::Right => {
            if app.watch_pane == WatchPane::Suggestions
                && !app.watch_right_queue
                && matches!(action, Action::CycleFocusForward)
            {
                app.watch_right_queue = true;
                app.selected_index = 0;
                return true;
            }
            if app.watch_right_queue {
                app.watch_right_queue = false;
            }
            let panes = [
                WatchPane::Video,
                WatchPane::Description,
                WatchPane::Comments,
                WatchPane::Suggestions,
            ];
            let current = panes
                .iter()
                .position(|pane| *pane == app.watch_pane)
                .unwrap_or(0);
            let backward = matches!(action, Action::CycleFocusBackward | Action::Left);
            app.watch_pane = panes[(current + if backward { 3 } else { 1 }) % 4];
            if app.watch_pane == WatchPane::Comments {
                ensure_comments(app, tx);
            }
        }
        Action::ToggleDescription => {
            if app.watch_pane == WatchPane::Description {
                app.description_expanded = !app.description_expanded;
            }
            app.watch_pane = WatchPane::Description;
        }
        Action::ToggleComments => {
            app.watch_pane = WatchPane::Comments;
            ensure_comments(app, tx);
        }
        Action::FocusSuggestions => app.watch_pane = WatchPane::Suggestions,
        Action::Up | Action::Down => {
            let down = action == Action::Down;
            match app.watch_pane {
                WatchPane::Video => {
                    app.watch_control = if down {
                        (app.watch_control + 1).min(2)
                    } else {
                        app.watch_control.saturating_sub(1)
                    };
                }
                WatchPane::Description => {
                    let step = count.min(1000) as u16;
                    app.description_scroll = if down {
                        app.description_scroll.saturating_add(step)
                    } else {
                        app.description_scroll.saturating_sub(step)
                    };
                }
                WatchPane::Comments => {
                    let len = app.visible_comments().len();
                    app.comments_cursor = if down {
                        app.comments_cursor
                            .saturating_add(count)
                            .min(len.saturating_sub(1))
                    } else {
                        app.comments_cursor.saturating_sub(count)
                    };
                    ensure_comments(app, tx);
                }
                WatchPane::Suggestions => {
                    let len = app.watch_suggestion_count();
                    app.selected_index = if down {
                        app.selected_index
                            .saturating_add(count)
                            .min(len.saturating_sub(1))
                    } else {
                        app.selected_index.saturating_sub(count)
                    };
                }
            }
        }
        Action::PlayDefault => match app.watch_pane {
            WatchPane::Video => match app.watch_control {
                0 => dispatch_command(
                    app,
                    yute::commands::Command::Subscribe(
                        app.watch_data.as_ref().and_then(|w| w.is_subscribed) != Some(true),
                    ),
                    tx,
                ),
                1 => {
                    handle_watch_action(app, Action::LikeVideo, 1, tx);
                }
                _ => {
                    handle_watch_action(app, Action::DislikeVideo, 1, tx);
                }
            },
            WatchPane::Suggestions => play_selected_card(app, tx),
            WatchPane::Comments => open_comment_thread(app, tx),
            WatchPane::Description => {
                if let Some((time, _)) = app
                    .watch_data
                    .as_ref()
                    .and_then(|w| w.chapters.get(app.watch_link_index))
                {
                    app.player
                        .send_command(IpcCommand::Seek(*time as f64, false));
                } else {
                    open_description_link(app, tx);
                }
            }
        },
        Action::Back if app.watch_pane == WatchPane::Comments && app.close_comment_thread() => {
            app.status_text = "Back to comments".into();
        }
        Action::ComposeComment => compose_comment(app, false),
        Action::ReplyComment => {
            if app.watch_pane == WatchPane::Comments {
                compose_comment(app, true);
            } else if let Some(id) = app.player.current_video_id().map(str::to_string) {
                trigger_watch_fetch(app, tx, id);
            }
        }
        Action::DeleteComment => {
            if app.watch_pane == WatchPane::Comments {
                request_delete_comment(app);
            }
        }
        Action::OpenDescriptionLink => open_description_link(app, tx),
        Action::PrevChip | Action::NextChip => {
            if app.watch_pane == WatchPane::Suggestions {
                app.watch_right_queue = !app.watch_right_queue;
                app.selected_index = 0;
                return true;
            }
            let len = ui::watch::description_links(app).len()
                + app.watch_data.as_ref().map_or(0, |w| w.chapters.len());
            if len > 0 {
                app.watch_link_index = if action == Action::NextChip {
                    (app.watch_link_index + 1) % len
                } else {
                    (app.watch_link_index + len - 1) % len
                };
            }
        }
        Action::LikeVideo | Action::DislikeVideo => {
            if app.watch_pane == WatchPane::Comments {
                react_comment(app, action == Action::LikeVideo, tx);
            } else if action == Action::LikeVideo {
                let liked = app.watch_data.as_ref().and_then(|w| w.is_liked) == Some(true);
                dispatch_command(app, yute::commands::Command::Like(!liked), tx);
            } else if app.watch_data.as_ref().and_then(|w| w.is_disliked) == Some(true) {
                if let Some(video_id) = app.player.current_video_id().map(str::to_string) {
                    perform_mutation(
                        app,
                        yute::actions::AccountMutation::ClearDislike { video_id },
                        tx,
                    );
                }
            } else if !authenticated(app) {
                app.status_text = "Login required for ratings — use :login".into();
            } else if let Some(video_id) = app.player.current_video_id().map(str::to_string) {
                perform_mutation(
                    app,
                    yute::actions::AccountMutation::Dislike { video_id },
                    tx,
                );
            }
        }
        _ => return false,
    }
    true
}

fn ensure_comments(app: &mut App, tx: Sender<AppEvent>) {
    if app.comments_loading {
        return;
    }
    let Some(watch) = &app.watch_data else {
        return;
    };
    if !watch.comments.is_empty() && app.comments_cursor + 2 < watch.comments.len() {
        return;
    }
    let Some(token) = watch.comments_token.clone() else {
        return;
    };
    let id = watch.video.id.clone();
    let backend = Arc::clone(&app.backend);
    app.comments_loading = true;
    let account_generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    tokio::spawn(async move {
        let result = backend.fetch_comments(&token).await;
        let _ = tx
            .send(AppEvent::AccountResult(
                account_generation,
                Box::new(AppEvent::CommentsLoaded(id, result)),
            ))
            .await;
    });
}
fn compose_comment(app: &mut App, reply: bool) {
    if !authenticated(app) {
        app.status_text = "Sign in with :login before posting comments".into();
        return;
    }
    let Some(watch) = &app.watch_data else {
        return;
    };
    let (parent_id, author) = if reply {
        if let Some(thread) = &app.comment_thread {
            (
                Some(thread.parent_id.clone()),
                Some(thread.parent_author.clone()),
            )
        } else {
            let Some(comment) = app.selected_comment() else {
                app.status_text = "Select a comment to reply".into();
                return;
            };
            if comment.id.is_empty() {
                app.status_text = "This comment cannot be replied to".into();
                return;
            }
            (Some(comment.id.clone()), Some(comment.author.clone()))
        }
    } else {
        (None, None)
    };
    app.comment_draft = Some(yute::app::CommentDraft {
        video_id: watch.video.id.clone(),
        parent_id,
        reply,
        author,
    });
    app.focus = Focus::CommentInput;
    app.input_cursor = None;
    app.status_text = if reply {
        "Reply · Enter posts · Esc cancels"
    } else {
        "New comment · Enter posts · Esc cancels"
    }
    .into();
}
fn post_comment_draft(app: &mut App, tx: Sender<AppEvent>) {
    if app.comment_posting {
        return;
    }
    let Some(draft) = app.comment_draft.clone() else {
        return;
    };
    if app.screen != Screen::Watch || app.player.current_video_id() != Some(draft.video_id.as_str())
    {
        app.status_text = "Open the original video before sending this draft".into();
        return;
    }
    if app.comment_input.trim().is_empty() || app.comment_input.chars().count() > 10000 {
        app.status_text = "Comment must contain 1 to 10000 characters".into();
        return;
    }
    let text = app.comment_input.clone();
    let backend = Arc::clone(&app.backend);
    let generation = app.feed_generation;
    let video_id = draft.video_id.clone();
    let parent_id = draft.parent_id.clone();
    app.comment_posting = true;
    app.status_text = if parent_id.is_some() {
        "Posting reply…"
    } else {
        "Posting comment…"
    }
    .into();
    tokio::spawn(async move {
        let result = if let Some(parent) = parent_id.as_deref() {
            backend.create_reply(&video_id, parent, &text).await
        } else {
            backend.create_comment(&video_id, &text).await
        };
        let _ = tx
            .send(AppEvent::CommentCreated(
                generation, video_id, parent_id, result,
            ))
            .await;
    });
}

fn request_delete_comment(app: &mut App) {
    if !authenticated(app) {
        app.status_text = "Sign in before deleting comments".into();
        return;
    }
    let Some(comment) = app.selected_comment().cloned() else {
        app.status_text = "Select a comment first".into();
        return;
    };
    if comment.id.is_empty() || !app.comment_is_own(&comment) {
        app.status_text = "Delete is available only for your comments".into();
        return;
    }
    let Some(video_id) = app.watch_data.as_ref().map(|w| w.video.id.clone()) else {
        return;
    };
    app.pending_comment_delete = Some((video_id, comment.id));
    app.status_text = "Delete this comment? y confirm · n/Esc cancel".into();
}

fn confirm_delete_comment(app: &mut App, tx: Sender<AppEvent>) {
    let Some((video_id, comment_id)) = app.pending_comment_delete.take() else {
        return;
    };
    let generation = app.feed_generation;
    let backend = Arc::clone(&app.backend);
    app.status_text = "Deleting comment…".into();
    tokio::spawn(async move {
        let result = backend.delete_comment(&video_id, &comment_id).await;
        let _ = tx
            .send(AppEvent::CommentDeleted(
                generation, video_id, comment_id, result,
            ))
            .await;
    });
}

fn react_comment(app: &mut App, like: bool, tx: Sender<AppEvent>) {
    if !authenticated(app) {
        app.status_text = "Login required for comment reactions — use :login".into();
        return;
    }
    let Some(comment) = app.selected_comment().cloned() else {
        return;
    };
    let Some(id) = app.watch_data.as_ref().map(|watch| watch.video.id.clone()) else {
        return;
    };
    let generation = app.feed_generation;
    let backend = Arc::clone(&app.backend);
    let direct_action = if like {
        if comment.is_liked {
            comment.unlike_action.clone()
        } else {
            comment.like_action.clone()
        }
    } else if comment.is_disliked {
        comment.undislike_action.clone()
    } else {
        comment.dislike_action.clone()
    };
    let (next_liked, next_disliked) = if like {
        (!comment.is_liked, false)
    } else {
        (false, !comment.is_disliked)
    };
    let comment_id = comment.id.clone();
    let detail_token = comment.detail_token.clone();
    app.status_text = if like {
        if comment.is_liked {
            "Removing comment like…"
        } else {
            "Liking comment…"
        }
    } else if comment.is_disliked {
        "Removing comment dislike…"
    } else {
        "Disliking comment…"
    }
    .into();
    tokio::spawn(async move {
        let result = if let Some(token) = detail_token {
            // Current TV responses omit reaction actions from the list row. Fetch the
            // focused comment first, exactly as SmartTube's comment service does.
            backend.react_comment(&token, !like).await
        } else if let Some(action) = direct_action {
            // Older renderer fallback.
            backend.comment_action(&action).await
        } else {
            Err(anyhow::anyhow!("Comment reaction unavailable"))
        };
        let _ = tx
            .send(AppEvent::CommentUpdated(
                generation,
                id,
                comment_id,
                next_liked,
                next_disliked,
                result,
            ))
            .await;
    });
}

fn open_comment_thread(app: &mut App, tx: Sender<AppEvent>) {
    if app.comment_thread.is_some() {
        return;
    }
    let Some(comment) = app.selected_comment().cloned() else {
        return;
    };
    let Some(token) = comment
        .replies_token
        .clone()
        .or_else(|| comment.detail_token.clone())
    else {
        app.status_text = "No reply thread is available for this comment".into();
        return;
    };
    let Some(video_id) = app.watch_data.as_ref().map(|watch| watch.video.id.clone()) else {
        return;
    };
    let root_cursor = app.comments_cursor;
    let generation = app.feed_generation;
    let backend = Arc::clone(&app.backend);
    app.comments_loading = true;
    app.status_text = format!("Opening replies to {}…", comment.author);
    tokio::spawn(async move {
        let result = backend.fetch_comments(&token).await;
        let _ = tx
            .send(AppEvent::CommentThreadLoaded(
                generation,
                video_id,
                root_cursor,
                comment.id,
                comment.author,
                result,
            ))
            .await;
    });
}

fn open_description_link(app: &mut App, tx: Sender<AppEvent>) {
    let links = ui::watch::description_links(app);
    let Some((_, url)) = links.get(
        app.watch_link_index
            .saturating_sub(app.watch_data.as_ref().map_or(0, |w| w.chapters.len()))
            % links.len().max(1),
    ) else {
        app.status_text = "No description links available".into();
        return;
    };
    let url = url.clone();
    tokio::spawn(async move {
        let result = tokio::process::Command::new("xdg-open")
            .arg(url)
            .status()
            .await;
        let message = if result.is_ok_and(|s| s.success()) {
            "Opened description link"
        } else {
            "Could not open link — check xdg-open"
        };
        let _ = tx.send(AppEvent::StatusMessage(message.into())).await;
    });
}
fn mutation_error_message(error: &anyhow::Error) -> String {
    let diagnostic = error.to_string().to_ascii_lowercase();
    if diagnostic.contains("comment write scope") || diagnostic.contains("re-login") {
        "Comment writing needs a one-time re-login — use :account add".into()
    } else if diagnostic.contains("401")
        || diagnostic.contains("403")
        || diagnostic.contains("expired")
    {
        "YouTube rejected this session — use :login, then retry".into()
    } else if diagnostic.contains("unavailable") || diagnostic.contains("unsupported") {
        "Action unavailable for this YouTube client — use :open".into()
    } else {
        "YouTube could not save the action — check :account and retry".into()
    }
}

fn confirm_explicit_quit(app: &mut App) {
    if app.config.ui.confirm_quit || app.player.is_alive() || app.download_active {
        app.confirming_quit = true;
        app.quit_confirm_yes = !app.player.is_alive() && !app.download_active;
    } else {
        app.should_quit = true;
    }
}

fn request_quit(app: &mut App) {
    if app.player.is_alive() || app.download_active {
        app.confirming_quit = true;
        app.quit_confirm_yes = false;
    } else {
        app.should_quit = true;
    }
}

fn persist_sidebar_state(app: &mut App) {
    app.remember_sidebar_state();
    if app.config.ui.sidebar_at_launch == "remember" {
        #[cfg(not(test))]
        if app.config.save().is_err() {
            app.status_text = "Could not persist sidebar state".into();
        }
    }
}

fn focus_sidebar(app: &mut App) {
    if app.sidebar_expanded && app.focus == Focus::Sidebar {
        app.sidebar_expanded = false;
        app.focus = Focus::Content;
    } else {
        app.sidebar_expanded = true;
        app.focus = Focus::Sidebar;
    }
    persist_sidebar_state(app);
}

fn begin_search(app: &mut App) {
    app.search_anchor = None;
    app.search_notice = None;
    app.which_key = false;
    app.search_origin = app.focus;
    app.focus = Focus::SearchInput;
    app.search_input.clear();
    app.suggestion_index = None;
    app.search_history.reset();
    app.input_cursor = None;
}

fn activate_sidebar_item(app: &mut App, tx: Sender<AppEvent>) {
    // A resize or channel refresh can invalidate the previous cursor.
    app.sidebar_index = app
        .sidebar_index
        .min(ui::sidebar::row_count(app).saturating_sub(1));
    if app.sidebar_index >= ui::sidebar::SIDEBAR_ITEMS.len() {
        if let Some(card) = app
            .subscribed_channels
            .get(app.sidebar_index - ui::sidebar::SIDEBAR_ITEMS.len())
            .cloned()
        {
            dispatch_open(app, yute::actions::activation(&card), tx);
        }
        return;
    }

    if let Some((_, screen, _)) = ui::sidebar::SIDEBAR_ITEMS.get(app.sidebar_index) {
        if *screen == Screen::Search {
            begin_search(app);
        } else {
            navigate_to_screen(app, *screen, tx);
        }
    }
}

fn navigate_to_screen(app: &mut App, screen: Screen, tx: Sender<AppEvent>) {
    app.focus = Focus::Content;
    if screen == Screen::Settings {
        app.settings_group_focus = false;
    }
    if screen == app.screen && !app.items.is_empty() {
        return;
    }
    app.set_screen(screen);
    if app.anonymous_library() {
        app.items.clear();
        app.is_loading = false;
        app.status_text = "Sign in with :account add".into();
        return;
    }
    if let Some(index) = ui::sidebar::index_of(screen) {
        app.sidebar_index = index;
    }
    match screen {
        Screen::LocalVideos => {
            app.items =
                scan_local_videos(&app.config.local.dirs, &app.config.downloads.directory).items;
            return;
        }
        Screen::Queue => {
            sync_queue_view(app);
            return;
        }
        Screen::Settings | Screen::Accounts => {
            app.status_text.clear();
            return;
        }
        Screen::Watch => {
            let Some(id) = app.player.current_video_id().map(str::to_string) else {
                app.status_text = "No active video — select one and press Enter".into();
                app.nav_back();
                return;
            };
            app.watch_pane = yute::app::WatchPane::Video;
            if app
                .watch_data
                .as_ref()
                .is_none_or(|watch| watch.video.id != id)
            {
                trigger_watch_fetch(app, tx, id);
            }
            return;
        }
        _ => {}
    }
    let cache = match screen {
        Screen::Home => match app.home_source {
            yute::app::FilterKind::Shorts => "feed_home_shorts",
            yute::app::FilterKind::Live => "feed_home_live",
            _ => "feed_home",
        },
        Screen::Subscriptions => "feed_subs",
        Screen::History => "feed_history",
        Screen::WatchLater => "feed_watchlater",
        Screen::Liked => "feed_liked",
        Screen::Playlists => "feed_playlists",
        _ => return,
    };
    try_load_feed_cache(app, cache);
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    tokio::spawn(async move {
        let result = match screen {
            Screen::Home => backend.home(None).await,
            Screen::Subscriptions => backend.subscriptions().await,
            Screen::History => backend.history().await,
            Screen::WatchLater => backend.watch_later().await,
            Screen::Liked => backend.playlist("LL").await,
            Screen::Playlists => backend.playlists().await,
            _ => unreachable!(),
        };
        let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
    });
}

fn sync_queue_view(app: &mut App) {
    if app.screen == Screen::Queue {
        app.items = app
            .player
            .queue
            .items()
            .iter()
            .cloned()
            .map(Card::Video)
            .collect();
        app.selected_index = app.selected_index.min(app.items.len().saturating_sub(1));
    }
}

fn switch_chip(app: &mut App, tx: Sender<AppEvent>) {
    if let Some(chip) = app.chips.get(app.active_chip_index) {
        let token = chip.token.clone();
        app.is_loading = true;
        app.status_text = format!("Loading chip: {}...", chip.title);
        trigger_home_fetch(app, tx, token);
    }
}

fn play_selected_card(app: &mut App, tx: Sender<AppEvent>) {
    let Some(card) = app.selected_card().cloned() else {
        return;
    };
    if matches!(
        app.detail_route,
        Some(yute::app::DetailRoute::LocalCollection {
            bookmarks: true,
            ..
        })
    ) {
        if let Card::Video(video) = &card {
            if let Some(position) = video.resume_time_sec {
                // Preserve the normal membership/upcoming activation gate.
                if matches!(
                    yute::actions::activation(&card),
                    yute::actions::OpenAction::Play(_)
                ) && video.membership() != yute::backend::models::MembershipState::MembersOnly
                {
                    try_start_playback_at(app, video.clone(), tx, Some(position));
                    return;
                }
            }
        }
    }
    dispatch_open(app, yute::actions::activation(&card), tx);
}

fn dispatch_open(app: &mut App, action: yute::actions::OpenAction, tx: Sender<AppEvent>) {
    use yute::actions::OpenAction;
    match action {
        OpenAction::Play(video) => {
            if video.membership() == yute::backend::models::MembershipState::MembersOnly {
                app.members_modal = Some(yute::app::MembersModal { video });
            } else if let Some(session) =
                yute::shorts::Session::from_feed(&video, app.filtered_items().into_iter())
            {
                if try_start_playback_mode(app, video, tx, Some(0), true) {
                    app.shorts = Some(session);
                    app.status_text = "Shorts: j/k next/previous | Esc return".into();
                }
            } else {
                start_playback(app, video, tx)
            }
        }
        OpenAction::PlayMix(playlist) => {
            app.transition(Screen::PlaylistView, true);
            let id = playlist.id.clone();
            app.detail_route = Some(yute::app::DetailRoute::Playlist(playlist));
            let backend = Arc::clone(&app.backend);
            let generation = app.begin_feed_request();
            tokio::spawn(async move {
                let result = backend.playlist(&id).await;
                let _ = tx.send(AppEvent::MixLoaded(generation, result)).await;
            });
        }
        OpenAction::OpenPlaylist(playlist) => {
            app.transition(Screen::PlaylistView, true);
            let id = playlist.id.clone();
            app.detail_route = Some(yute::app::DetailRoute::Playlist(playlist));
            let backend = Arc::clone(&app.backend);
            let generation = app.begin_feed_request();
            tokio::spawn(async move {
                let result = backend.playlist(&id).await;
                let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
            });
        }
        OpenAction::OpenChannel(channel) => {
            app.transition(Screen::ChannelView, true);
            app.detail_route = Some(yute::app::DetailRoute::Channel(Box::new(
                yute::app::ChannelState {
                    channel,
                    tabs: Vec::new(),
                    active: 0,
                    subscribed: None,
                    details: None,
                    description_expanded: false,
                    pages: Default::default(),
                },
            )));
            fetch_channel(app, tx);
        }
        OpenAction::Unavailable(message) => app.status_text = message.into(),
    }
}

fn apply_local_resume(app: &mut App, video: &mut VideoCard) {
    app.checkpoint_playback(true);
    if video.live == yute::backend::models::LiveState::None {
        if let Some(seconds) = app.playback_state.resume(&video.id) {
            video.resume_time_sec = Some(seconds);
            video.progress_pct = None;
        }
    }
}

fn request_sponsor_segments(app: &mut App, tx: Sender<AppEvent>) {
    app.sponsor_generation = app.sponsor_generation.wrapping_add(1);
    if let Some(task) = app.sponsor_request.take() {
        task.abort();
    }
    app.sponsor_tracker = None;
    if !app.sponsor_enabled || app.private_session {
        return;
    }
    let Some(video) = app.player.current_video.as_ref() else {
        return;
    };
    if video.live != yute::backend::models::LiveState::None
        || yute_core::player::diagnostics::video_id(&video.id)
            .ok()
            .as_deref()
            != Some(video.id.as_str())
    {
        return;
    }
    let id = video.id.clone();
    let generation = app.sponsor_generation;
    app.sponsor_request = Some(
        tokio::spawn(async move {
            let client = yute_core::backend::sponsorblock::SponsorBlockClient::new(
                None,
                Some(vec!["sponsor".into()]),
            );
            let result = client.fetch_segments(&id).await;
            let _ = tx
                .send(AppEvent::SponsorSegments(generation, id, result))
                .await;
        })
        .abort_handle(),
    );
}

fn append_radio_batch(app: &mut App) -> usize {
    let Some(watch) = app
        .watch_data
        .as_ref()
        .filter(|w| Some(w.video.id.as_str()) == app.player.current_video_id())
    else {
        return 0;
    };
    let mut seen = app
        .player
        .queue
        .items()
        .iter()
        .map(|v| v.id.clone())
        .collect::<std::collections::HashSet<_>>();
    seen.extend(app.radio_recent.iter().cloned());
    seen.insert(watch.video.id.clone());
    let available = 512usize.saturating_sub(app.player.queue.len()).min(20);
    let videos = watch
        .up_next
        .iter()
        .filter_map(|c| match yute::actions::activation(c) {
            yute::actions::OpenAction::Play(v)
                if v.membership() != yute::backend::models::MembershipState::MembersOnly
                    && seen.insert(v.id.clone()) =>
            {
                Some(v)
            }
            _ => None,
        })
        .take(available)
        .collect::<Vec<_>>();
    app.radio_recent.push_back(watch.video.id.clone());
    for video in &videos {
        app.radio_recent.push_back(video.id.clone());
    }
    while app.radio_recent.len() > 128 {
        app.radio_recent.pop_front();
    }
    let count = videos.len();
    for video in videos {
        app.player.queue.push_back(video);
    }
    sync_queue_view(app);
    app.checkpoint_playback(true);
    count
}

fn advance_queue_at_eof(app: &mut App, tx: Sender<AppEvent>) -> bool {
    if !app.player.status_matches_video() {
        return false;
    }
    if !app.player.status.eof_reached {
        if app.player.status.file_loaded {
            app.eof_handled = false;
        }
        return false;
    }
    if app.eof_handled {
        return false;
    }
    app.eof_handled = true;
    app.checkpoint_playback(true);
    if app.shorts.is_some() {
        // An exhausted Shorts session must never consume the regular queue.
        return app.config.playback.shorts_autoplay
            && app.screen == Screen::Watch
            && advance_short(app, true, tx);
    }
    if !app.config.playback.autoplay {
        return false;
    }
    if app.player.queue.items().is_empty() && app.radio_enabled && append_radio_batch(app) == 0 {
        app.radio_enabled = false;
        app.status_text = "Radio finished: no fresh related videos".into();
    }
    if app.player.queue.items().is_empty() {
        return false;
    }
    play_queue_next(app, tx);
    true
}

/// A queue launch is a reservation, not a dequeue. Never mutate a queue
/// edited while the stream was resolving, and never consume a rejected load.
fn reconcile_queue_launch(app: &mut App) -> bool {
    let Some((id, revision)) = app.pending_queue_launch.as_ref() else {
        return false;
    };
    let same_head = app.player.queue.revision() == *revision
        && app
            .player
            .queue
            .items()
            .front()
            .is_some_and(|v| &v.id == id);
    let same_video = app.player.current_video_id() == Some(id.as_str());
    if !same_head || !same_video {
        app.pending_queue_launch = None;
        return true;
    }
    if app.player.status.playback_error.is_some() || app.player.status.stall_error {
        app.pending_queue_launch = None;
        app.status_text = "Queue item retained — playback failed; :next retries".into();
        return true;
    }
    if app.player.status_matches_video() && app.player.status.file_loaded {
        app.pending_queue_launch = None;
        app.player.queue.pop_next();
        sync_queue_view(app);
        app.checkpoint_playback(true);
        return true;
    }
    if !app.player.has_session() {
        app.pending_queue_launch = None;
        app.status_text = "Queue item retained — player closed; :next retries".into();
        return true;
    }
    false
}

fn play_queue_next(app: &mut App, tx: Sender<AppEvent>) {
    reconcile_queue_launch(app);
    if app.pending_queue_launch.is_some() {
        app.status_text = "Queue item is loading".into();
        return;
    }
    let Some(video) = app.player.queue.items().front().cloned() else {
        app.status_text = "Queue is empty — use :queue add".into();
        return;
    };
    match yute::actions::activation(&Card::Video(video)) {
        yute::actions::OpenAction::Play(video) => {
            if video.membership() == yute::backend::models::MembershipState::MembersOnly {
                app.members_modal = Some(yute::app::MembersModal { video });
                return;
            }
            let id = video.id.clone();
            let revision = app.player.queue.revision();
            if try_start_playback(app, video, tx) {
                app.pending_queue_launch = Some((id, revision));
            }
        }
        yute::actions::OpenAction::Unavailable(message) => app.status_text = message.into(),
        _ => app.status_text = "Queue item is not playable".into(),
    }
}

fn update_shorts_preload(app: &mut App) {
    let Some(session) = app.shorts.as_mut() else {
        return;
    };
    let count = if app.private_session
        || app.config.playback.audio_only_enabled()
        || app.config.playback.use_user_mpv_config
        || app.config.playback.audio_language != "auto"
        || app.config.playback.network_engine != "auto"
    {
        0
    } else {
        app.config.playback.shorts_preload.min(3)
    };
    if count > 0 && (!app.player.status_matches_video() || !app.player.status.file_loaded) {
        return;
    }
    let request = (
        session.upcoming(count),
        app.config.playback.resolved_ytdl_format(),
        app.config.playback.enhanced_format_sort(),
    );
    if session.preload_request.as_ref() != Some(&request) {
        app.player.send_command(IpcCommand::PreloadShorts(
            request.0.clone(),
            request.1.clone(),
            request.2,
        ));
        session.preload_request = Some(request);
    }
}

fn advance_short(app: &mut App, forward: bool, tx: Sender<AppEvent>) -> bool {
    if !app.player.status.file_loaded
        && !app.player.status.eof_reached
        && app.player.status.playback_error.is_none()
        && app.player.is_alive()
    {
        app.status_text = "Short is loading".into();
        return false;
    }
    let Some(mut session) = app.shorts.take() else {
        return false;
    };
    let Some((index, video)) = session.target(forward) else {
        app.shorts = Some(session);
        app.status_text = if forward {
            "End of Shorts"
        } else {
            "First Short"
        }
        .into();
        return true;
    };
    if try_start_playback_mode(app, video, tx, Some(0), true) {
        session.select(index);
        session.preload_request = None;
        if app.player.status.shorts_control.is_none() {
            session.last_control = 0;
        }
        app.eof_handled = false;
    }
    app.shorts = Some(session);
    true
}

fn exit_shorts(app: &mut App, tx: Sender<AppEvent>) {
    stop_live_chat(app);
    app.shorts = None;
    app.cancel_caption_request();
    app.checkpoint_playback(true);
    app.player.stop();
    app.player.current_video = None;
    app.watch_tracker = None;
    app.sponsor_generation = app.sponsor_generation.wrapping_add(1);
    if let Some(task) = app.sponsor_request.take() {
        task.abort();
    }
    app.sponsor_tracker = None;
    if app.screen == Screen::Watch {
        app.nav_back();
        ensure_screen_loaded(app, tx);
    }
}

fn handle_shorts_control(app: &mut App, tx: Sender<AppEvent>) -> bool {
    use yute_core::player::ipc::ShortsControl;
    let Some((seq, control)) = app.player.status.shorts_control else {
        return false;
    };
    let Some(session) = app.shorts.as_mut() else {
        return false;
    };
    if app.player.current_video_id() != Some(session.current_id()) {
        return false;
    }
    if seq == session.last_control {
        return false;
    }
    session.last_control = seq;
    match control {
        ShortsControl::Next => advance_short(app, true, tx),
        ShortsControl::Previous => advance_short(app, false, tx),
        ShortsControl::Exit => {
            exit_shorts(app, tx);
            true
        }
    }
}

fn start_playback(app: &mut App, video: VideoCard, tx: Sender<AppEvent>) {
    try_start_playback(app, video, tx);
}

fn try_start_playback(app: &mut App, video: VideoCard, tx: Sender<AppEvent>) -> bool {
    try_start_playback_at(app, video, tx, None)
}

fn try_start_playback_at(
    app: &mut App,
    video: VideoCard,
    tx: Sender<AppEvent>,
    position: Option<u64>,
) -> bool {
    try_start_playback_mode(app, video, tx, position, false)
}

fn try_start_playback_mode(
    app: &mut App,
    mut video: VideoCard,
    tx: Sender<AppEvent>,
    position: Option<u64>,
    shorts: bool,
) -> bool {
    app.pending_queue_launch = None;
    app.pending_subtitle = None;
    app.cancel_caption_request();
    stop_live_chat(app);
    apply_local_resume(app, &mut video);
    if let Some(seconds) = position {
        video.resume_time_sec = Some(seconds);
        video.progress_pct = None;
    }
    let id = video.id.clone();
    let previous = app.player.current_video.clone();
    if let Err(_error) = app.player.play_video_in_mode(video, &app.config, shorts) {
        app.status_text = "Could not start MPV — check that mpv and yt-dlp are installed".into();
        return false;
    }
    if app.player.status.player_control.is_none() {
        app.player_controls.last_seq = 0;
    }
    if app.player.status.subtitle_toggle_count == 0 {
        app.last_subtitle_control = 0;
    }
    if !shorts {
        app.shorts = None;
    }
    app.eof_handled = false;
    if let Some(previous) = previous.filter(|v| v.id != id) {
        if app.playback_history.len() >= 50 {
            app.playback_history.remove(0);
        }
        app.playback_history.push(previous);
    }
    app.watch_data = None;
    app.watch_error = None;
    app.watch_channel = None;
    app.watch_pane = yute::app::WatchPane::Video;
    app.description_scroll = 0;
    app.watch_link_index = 0;
    app.comments_cursor = 0;
    app.comments_loading = false;
    app.comment_thread = None;
    app.comment_draft = None;
    app.comment_input.clear();
    app.comment_posting = false;
    app.watch_tracker = if app.private_session {
        None
    } else {
        Some(yute_core::player::tracking::WatchTracker::new(&id))
    };
    request_sponsor_segments(app, tx.clone());
    app.set_screen(Screen::Watch);
    app.selected_index = 0;
    trigger_watch_fetch(app, tx, id);
    true
}

fn fetch_channel(app: &mut App, tx: Sender<AppEvent>) {
    let Some(yute::app::DetailRoute::Channel(route)) = &app.detail_route else {
        return;
    };
    let route_id = route.channel.id.clone();
    let needs_details = route.details.is_none()
        && yute::backend::models::subscription_tab_params(&route_id).is_none();
    let (browse_id, params) =
        if let Some(params) = yute::backend::models::subscription_tab_params(&route_id) {
            (
                yute::backend::models::SUBSCRIPTIONS_BROWSE_ID.to_string(),
                Some(params.to_string()),
            )
        } else {
            (
                route_id.clone(),
                route.tabs.get(route.active).and_then(|t| t.params.clone()),
            )
        };
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    tokio::spawn(async move {
        let result = backend.channel_page(&browse_id, params.as_deref()).await;
        let _ = tx
            .send(AppEvent::ChannelLoaded(
                generation,
                route_id.clone(),
                result,
            ))
            .await;
        if needs_details {
            let details = backend.channel_details(&route_id).await;
            let _ = tx
                .send(AppEvent::ChannelDetailsLoaded(
                    generation, route_id, details,
                ))
                .await;
        }
    });
}

fn switch_channel_tab(app: &mut App, forward: bool, tx: Sender<AppEvent>) {
    let Some(yute::app::DetailRoute::Channel(route)) = &mut app.detail_route else {
        return;
    };
    if route.tabs.is_empty() || app.is_loading {
        return;
    }
    let old = route.tabs[route.active].params.clone();
    route.pages.insert(
        old,
        yute::app::TabState {
            items: std::mem::take(&mut app.items),
            continuation: app.continuation_token.take(),
            selected: app.selected_index,
            scroll: app.scroll_row,
        },
    );
    route.active = if forward {
        (route.active + 1) % route.tabs.len()
    } else {
        (route.active + route.tabs.len() - 1) % route.tabs.len()
    };
    app.filter_kind = yute::app::FilterKind::All;
    app.filter_text.clear();
    let params = route.tabs[route.active].params.clone();
    if let Some(page) = route.pages.remove(&params) {
        app.items = page.items;
        app.continuation_token = page.continuation;
        app.selected_index = page.selected;
        app.scroll_row = page.scroll;
        app.feed_generation = app.feed_generation.wrapping_add(1);
        app.is_loading_more = false;
    } else {
        app.selected_index = 0;
        app.scroll_row = 0;
        fetch_channel(app, tx);
    }
}

fn switch_channel_server_chip(app: &mut App, forward: bool, tx: Sender<AppEvent>) {
    if app.chips.is_empty() || app.is_loading {
        return;
    }
    let next = if forward {
        (app.active_chip_index + 1) % app.chips.len()
    } else {
        (app.active_chip_index + app.chips.len() - 1) % app.chips.len()
    };
    app.active_chip_index = next;
    for (index, chip) in app.chips.iter_mut().enumerate() {
        chip.active = index == next;
    }
    let Some(token) = app.chips[next].token.clone() else {
        return;
    };
    app.selected_index = 0;
    app.scroll_row = 0;
    app.is_loading = true;
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    tokio::spawn(async move {
        let result = backend.continue_feed(&token).await;
        let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
    });
}

fn execute_command(app: &mut App, tx: Sender<AppEvent>) {
    let input = app.cmd_input.clone();
    match yute::commands::parse(&input) {
        Ok(command) => {
            app.command_history.record(&input);
            persist_histories(app);
            dispatch_command(app, command, tx);
        }
        Err(error) => app.status_text = error,
    }
}

fn handle_app_event(app: &mut App, event: AppEvent, tx: Sender<AppEvent>) {
    match event {
        AppEvent::PlayerAccountDone(generation, id, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.player_controls.pending.remove(&id);
            let message =
                match result {
                    Ok(outcome) => {
                        use yute::player_controls::AccountOutcome;
                        match &outcome {
                            AccountOutcome::Rating(rating) => {
                                app.ratings.insert(id.clone(), *rating);
                                if let Some(watch) =
                                    app.watch_data.as_mut().filter(|w| w.video.id == id)
                                {
                                    watch.is_liked = Some(*rating == 1);
                                    watch.is_disliked = Some(*rating == -1);
                                }
                            }
                            AccountOutcome::Saved { present, .. } => {
                                if *present {
                                    app.watch_later.insert(id.clone());
                                } else {
                                    app.watch_later.remove(&id);
                                    if app.screen == Screen::WatchLater {
                                        app.items.retain(|c| c.id() != id);
                                    }
                                }
                            }
                            AccountOutcome::Subscribed {
                                channel,
                                subscribed,
                            } => {
                                app.subscriptions.insert(channel.clone(), *subscribed);
                                if let Some(watch) = app.watch_data.as_mut().filter(|w| {
                                    w.video.channel_id.as_deref() == Some(channel.as_str())
                                }) {
                                    watch.is_subscribed = Some(*subscribed);
                                }
                            }
                        }
                        outcome.message().to_owned()
                    }
                    Err(error) => mutation_error_message(&error),
                };
            app.status_text = message.clone();
            if app.player.current_video_id() == Some(id.as_str()) {
                player_osd(app, &message);
            }
            app.selected_index = app
                .selected_index
                .min(app.filtered_count().saturating_sub(1));
        }
        AppEvent::PlayerChatFrame(serial, id, text) => {
            if chat_matches(app, serial, &id) {
                app.player
                    .send_command(IpcCommand::LiveChatOverlay(Some(text)));
            }
        }
        AppEvent::PlayerChatEnded(serial, id, result) => {
            if chat_matches(app, serial, &id) {
                stop_live_chat(app);
                player_osd(
                    app,
                    if result.is_ok() {
                        "Live chat ended"
                    } else {
                        "Live chat unavailable"
                    },
                );
            }
        }
        AppEvent::CaptionReady(generation, id, result) => {
            if generation != app.caption_generation {
                return;
            }
            app.caption_task = None;
            if app.player.current_video_id() != Some(id.as_str())
                || !app.player.status_matches_video()
                || !app.player.status.file_loaded
            {
                return;
            }

            match result.and_then(|text| app.player.attach_english_caption(&text)) {
                Ok(()) => app.status_text = "English subtitles on".into(),
                Err(_) => {
                    if let Some(track) = app.player.status.subtitle_tracks.first() {
                        select_subtitle(app, track.id);
                    } else {
                        app.status_text = "No available English captions".into();
                    }
                }
            }
        }

        AppEvent::SponsorSegments(generation, id, result) => {
            if generation != app.sponsor_generation
                || !app.sponsor_enabled
                || app.player.current_video_id() != Some(id.as_str())
            {
                return;
            }
            app.sponsor_request = None;
            match result {
                Ok(segments) => {
                    let count = segments.len();
                    app.sponsor_tracker = Some(
                        yute_core::backend::sponsorblock::SponsorBlockTracker::new(&id, segments),
                    );
                    app.status_text = format!("SponsorBlock: {count} sponsor segments");
                }
                Err(_) => {
                    app.status_text = "SponsorBlock unavailable; normal playback continues".into()
                }
            }
        }
        AppEvent::BrandingLoaded(generation, id, result) => {
            app.dearrow_pending = false;
            if generation != app.feed_generation {
                return;
            }
            match result {
                Ok(branding) => {
                    if branding.title.is_none() && branding.thumbnail.is_none() {
                        app.status_text = "DeArrow: no trusted community replacement".into();
                        return;
                    }
                    let apply = |video: &mut VideoCard| {
                        if video.id == id {
                            if let Some(title) = &branding.title {
                                video.title = title.clone();
                            }
                            if let Some(thumbnail) = &branding.thumbnail {
                                video.thumb_url = thumbnail.clone();
                            }
                        }
                    };
                    for card in &mut app.items {
                        if let Card::Video(video) = card {
                            apply(video);
                        }
                    }
                    if let Some(video) = &mut app.player.current_video {
                        apply(video);
                    }
                    if let Some(watch) = &mut app.watch_data {
                        apply(&mut watch.video);
                        for card in &mut watch.up_next {
                            if let Card::Video(video) = card {
                                apply(video);
                            }
                        }
                    }
                    app.status_text =
                        "DeArrow community branding · refresh restores originals".into();
                }
                Err(_) => app.status_text = "DeArrow unavailable · kept original metadata".into(),
            }
        }
        AppEvent::SubscribedChannels(generation, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.channels_loading = false;
            app.channels_loaded = true;
            match result {
                Ok(page) => {
                    app.subscribed_channels = page.items.clone();
                    if let Ok(json) = serde_json::to_string(&page) {
                        let _ = app.thumbs.cache().save_feed_cache(
                            &feed_cache_key(app, "feed_subscribed_channels"),
                            &json,
                        );
                    }
                    if app.screen == Screen::Home
                        && app.filter_kind == yute::app::FilterKind::Channels
                    {
                        app.items = page.items;
                        app.continuation_token = page.continuation;
                        app.is_loading = false;
                        app.feed_error = None;
                    }
                }
                Err(e) => {
                    app.channels_error = Some(feed_error_message(&e).into());
                    if app.screen == Screen::Home
                        && app.filter_kind == yute::app::FilterKind::Channels
                    {
                        app.is_loading = false;
                        app.feed_error = app.channels_error.clone();
                    }
                }
            }
        }
        AppEvent::QueuePlaylist(generation, play, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            match result {
                Ok(page) => {
                    let mut videos = page.items.into_iter().filter_map(|c| {
                        if let Card::Video(v) = c {
                            Some(v)
                        } else {
                            None
                        }
                    });
                    if play {
                        if let Some(v) = videos.next() {
                            start_playback(app, v, tx.clone());
                        }
                    }
                    let mut count = 0;
                    for video in videos {
                        app.player.queue.push_back(video);
                        count += 1;
                    }
                    app.status_text = format!("Queued {count} playlist videos");
                }
                Err(_) => app.status_text = "Could not load playlist for queue; r retry".into(),
            }
        }

        AppEvent::Ffmpeg(present) => {
            app.ffmpeg = present;
            if let Some(menu) = &mut app.action_menu {
                menu.ffmpeg = present;
            }
        }
        AppEvent::TranscriptLoaded(request, namespace, id, result) => {
            if request == app.transcript_request {
                app.transcript_task = None;
                if !app.private_session
                    && namespace == app.account_store.cache_namespace()
                    && app.player.current_video_id() == Some(id.as_str())
                {
                    show_transcript_result(app, result);
                }
            }
        }
        AppEvent::DownloadStatus(request, text) => {
            if request == app.download_request && app.download_active {
                app.status_text = text;
            }
        }
        AppEvent::DownloadComplete(request, result) => {
            if request != app.download_request {
                return;
            }
            app.download_active = false;
            app.download_task = None;
            let phase = match &result {
                Ok(p) if p.failed == 0 => yute_core::downloads::DownloadPhase::Complete,
                _ => yute_core::downloads::DownloadPhase::Failed,
            };
            let saved = update_download_checkpoint(app, phase);
            app.status_text = match result {
                Ok(p) if p.failed == 0 => format!("Download complete · {} saved", p.completed),
                Ok(p) => format!(
                    "Download incomplete · {} saved · {} failed · :download retry",
                    p.completed, p.failed
                ),
                Err(e) => format!("{e} · :download retry"),
            };
            if !saved {
                app.status_text.push_str(" · checkpoint update failed");
            }
            if saved
                && phase == yute_core::downloads::DownloadPhase::Complete
                && app.download_auto.as_deref()
                    == Some(app.account_store.cache_namespace().as_str())
            {
                if let Err(e) = download_checkpoint_command(app, "next", tx.clone()) {
                    app.download_auto = None;
                    app.status_text.push_str(&format!(" · {e}"));
                }
            } else {
                app.download_auto = None;
            }
        }

        AppEvent::TerminalReport(report) => {
            let old = yute::terminal::report();
            yute::terminal::remember_report(report.clone());
            if report.cells != old.cells {
                if let Some((w, h)) = report.cells {
                    app.cell_w_px = w as f32;
                    app.cell_h_px = h as f32;
                }
            }
            let picker = yute::terminal::initial_picker(&app.config.general.graphics);
            app.thumbs.set_picker(picker);
            if app.config.general.theme == "auto" && old.light != report.light {
                yute::live_config::reload(tx, app.config.clone(), Some("auto".into()), false);
            }
        }
        AppEvent::TextProbed(report) => {
            report.install();
            if !report.failed().is_empty() {
                app.status_text =
                    format!("Text fallback: {} · T original", report.failed().join(", "));
            }
        }
        AppEvent::ConfigReloaded(result) => match *result {
            Ok((config, theme)) => {
                let selected = app.selected_card().map(|c| c.id().to_string());
                app.config = config;
                app.theme = theme;
                if let Some(id) = selected {
                    let index = app.filtered_cards().position(|c| c.id() == id);
                    if let Some(i) = index {
                        app.selected_index = i;
                    }
                }
                app.thumbs.set_budget(app.config.thumbnails.cache_mb);
                app.thumbs
                    .set_picker(yute::terminal::initial_picker(&app.config.general.graphics));
            }
            Err(error) => {
                yute_core::trace::duration("config_reload_rejected", Duration::ZERO, 1);
                let diagnostic = error.to_string();
                let first = diagnostic.lines().next().unwrap_or("invalid theme");
                app.status_text = if first.to_ascii_lowercase().contains("theme") {
                    format!("Theme reload failed: {first}; previous theme retained")
                } else {
                    "Theme/config reload failed: invalid configuration; previous state retained"
                        .into()
                };
            }
        },

        AppEvent::AccountResult(generation, event) => {
            if generation
                == app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                handle_app_event(app, *event, tx);
            }
        }
        AppEvent::MenuFormats(request, audio, result) => {
            let Some(menu) = &mut app.action_menu else {
                return;
            };
            if menu.request != request || menu.stage != yute::actions::MenuStage::LoadingFormats {
                return;
            }
            match result {
                Ok(formats) => {
                    menu.formats = Some(formats);
                    menu.stage = if audio {
                        yute::actions::MenuStage::AudioFormats
                    } else {
                        yute::actions::MenuStage::VideoFormats
                    };
                    menu.message = "Manual selection overrides defaults for this playback".into();
                }
                Err(error) => {
                    menu.stage = yute::actions::MenuStage::Actions;
                    menu.message = error.to_string();
                }
            }
        }
        AppEvent::MenuPlaylists(request, result) => {
            let Some(menu) = &mut app.action_menu else {
                return;
            };
            if menu.request != request || menu.stage != yute::actions::MenuStage::LoadingPlaylists {
                return;
            }
            menu.stage = yute::actions::MenuStage::Playlists;
            menu.cursor = 0;
            match result {
                Ok(page) => {
                    menu.playlists = page
                        .items
                        .into_iter()
                        .filter_map(|c| {
                            if let Card::Playlist(p) = c {
                                Some(p)
                            } else {
                                None
                            }
                        })
                        .collect()
                }
                Err(_) => menu.message = "Could not load playlists · Esc closes, then retry".into(),
            }
        }
        AppEvent::PlaylistSaved(generation, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.status_text = match result {
                Ok(()) => "Saved to playlist".into(),
                Err(error) => mutation_error_message(&error),
            };
        }
        AppEvent::DownloadFinished(request, ok) => {
            if request != app.download_request {
                return;
            }
            app.download_task = None;
            app.download_active = false;
            app.status_text = if ok {
                format!(
                    "Download complete · {} · :local",
                    app.config.downloads.directory
                )
            } else {
                "Download failed · check yt-dlp, FFmpeg, disk space and account access".into()
            };
        }

        AppEvent::WatchLaterFinished(generation, id, remove, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.watch_later_pending.remove(&id);
            match result {
                Ok(changed) => {
                    if remove {
                        app.watch_later.remove(&id);
                        if app.screen == Screen::WatchLater {
                            app.items.retain(|card| card.id() != id);
                            app.selected_index =
                                app.selected_index.min(app.items.len().saturating_sub(1));
                        }
                    } else {
                        app.watch_later.insert(id);
                    }
                    app.status_text = match (remove, changed) {
                        (false, true) => "Added to Watch Later",
                        (false, false) => "Already in Watch Later",
                        (true, true) => "Removed from Watch Later",
                        (true, false) => "Not in Watch Later",
                    }
                    .into();
                }
                Err(error) => {
                    app.status_text = format!("Watch Later: {}", mutation_error_message(&error))
                }
            }
        }

        AppEvent::MutationFinished(generation, mutation, result) => {
            if generation != app.feed_generation {
                return;
            }
            match result {
                Err(error) => app.status_text = mutation_error_message(&error),
                Ok(()) => match mutation {
                    yute::actions::AccountMutation::ClearDislike { video_id } => {
                        app.ratings.insert(video_id.clone(), 0);
                        if let Some(watch) = &mut app.watch_data {
                            if watch.video.id == video_id {
                                watch.is_liked = Some(false);
                                watch.is_disliked = Some(false);
                            }
                        }
                        app.status_text = "Removed rating".into();
                    }
                    yute::actions::AccountMutation::RemoveHistory { video_id } => {
                        app.items.retain(|c| c.id() != video_id);
                        app.status_text = "Removed from history".into();
                    }
                    yute::actions::AccountMutation::Dislike { video_id } => {
                        app.ratings.insert(video_id.clone(), -1);
                        if let Some(watch) = &mut app.watch_data {
                            if watch.video.id == video_id {
                                watch.is_disliked = Some(true);
                                watch.is_liked = Some(false);
                            }
                        }
                        app.status_text = "Disliked video".into();
                    }
                    yute::actions::AccountMutation::Subscribe {
                        channel_id,
                        subscribed,
                    } => {
                        app.subscriptions.insert(channel_id.clone(), subscribed);
                        if !subscribed {
                            app.subscribed_channels.retain(|c| c.id() != channel_id);
                            if app.screen == Screen::Home
                                && app.filter_kind == yute::app::FilterKind::Channels
                            {
                                app.items.retain(|c| c.id() != channel_id);
                            }
                        }
                        if let Some(yute::app::DetailRoute::Channel(route)) = &mut app.detail_route
                        {
                            if route.channel.id == channel_id {
                                route.subscribed = Some(subscribed);
                            }
                        }
                        if let Some(watch) = &mut app.watch_data {
                            if watch.video.channel_id.as_deref() == Some(&channel_id) {
                                watch.is_subscribed = Some(subscribed);
                            }
                        }
                        app.status_text = if subscribed {
                            "Subscribed"
                        } else {
                            "Unsubscribed"
                        }
                        .into();
                    }
                    yute::actions::AccountMutation::Like { video_id, liked } => {
                        app.ratings
                            .insert(video_id.clone(), if liked { 1 } else { 0 });
                        if let Some(watch) = &mut app.watch_data {
                            if watch.video.id == video_id {
                                watch.is_liked = Some(liked);
                                watch.is_disliked = Some(false);
                            }
                        }
                        app.status_text = if liked {
                            "Liked video"
                        } else {
                            "Removed rating"
                        }
                        .into();
                    }
                },
            }
            app.selected_index = app
                .selected_index
                .min(app.filtered_count().saturating_sub(1));
        }
        AppEvent::ChannelLoaded(generation, id, result) => {
            if generation != app.feed_generation {
                return;
            }
            app.is_loading = false;
            let Some(yute::app::DetailRoute::Channel(route)) = &mut app.detail_route else {
                return;
            };
            if route.channel.id != id {
                return;
            }
            match result {
                Ok(page) => {
                    let selected_id = app
                        .items
                        .get(app.selected_index)
                        .map(|c| c.id().to_string());
                    if !page.channel.title.is_empty() {
                        route.channel.title = page.channel.title;
                    }
                    if page.channel.handle.is_some() {
                        route.channel.handle = page.channel.handle;
                    }
                    if page.channel.subscribers.is_some() {
                        route.channel.subscribers = page.channel.subscribers;
                    }
                    if page.channel.avatar_url.is_some() {
                        route.channel.avatar_url = page.channel.avatar_url;
                    }
                    if !page.tabs.is_empty() {
                        route.active = page.tabs.iter().position(|t| t.selected).unwrap_or(0);
                        route.tabs = page.tabs;
                    }
                    route.subscribed = page.subscribed;
                    app.chips = page.feed.chips.clone();
                    app.active_chip_index =
                        app.chips.iter().position(|chip| chip.active).unwrap_or(0);
                    app.items = page.feed.items;
                    if let Some(id) = selected_id {
                        if let Some(index) = app.items.iter().position(|c| c.id() == id) {
                            app.selected_index = index;
                        }
                    }
                    app.continuation_token = page.feed.continuation;
                    app.selected_index = app.selected_index.min(app.items.len().saturating_sub(1));
                    app.status_text.clear();
                }
                Err(error) => app.status_text = feed_error_message(&error).into(),
            }
        }
        AppEvent::ChannelDetailsLoaded(generation, id, result) => {
            if generation != app.feed_generation {
                return;
            }
            let Some(yute::app::DetailRoute::Channel(route)) = &mut app.detail_route else {
                return;
            };
            if route.channel.id != id {
                return;
            }
            if let Ok(details) = result {
                route.details = Some(details);
            }
        }
        AppEvent::MixLoaded(generation, result) => {
            if generation != app.feed_generation || app.screen != Screen::PlaylistView {
                return;
            }
            let videos = result
                .as_ref()
                .ok()
                .map(|page| {
                    page.items
                        .iter()
                        .filter_map(|card| match yute::actions::activation(card) {
                            yute::actions::OpenAction::Play(video) => Some(video),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            handle_app_event(app, AppEvent::FeedLoaded(generation, result), tx.clone());
            if let Some(first) = videos.first() {
                start_playback(app, first.clone(), tx);
                if app.player.is_alive() && app.player.current_video_id() == Some(first.id.as_str())
                {
                    // Keep existing user queue entries after the real Mix batch.
                    for video in videos.iter().skip(1).rev() {
                        app.player.queue.push_front(video.clone());
                    }
                }
            } else if !app.is_loading {
                app.status_text = "Could not load this Mix — press r to retry".into();
            }
        }
        AppEvent::ChannelAvatarLoaded(generation, id, avatar) => {
            if generation != app.feed_generation {
                return;
            }
            app.metadata_pending.remove(&id);
            if let Some(url) = avatar {
                for card in app.items.iter_mut().chain(app.channel_items.iter_mut()) {
                    if let Card::Channel(channel) = card {
                        if channel.id == id {
                            channel.avatar_url = Some(url.clone());
                        }
                    }
                }
            }
        }
        AppEvent::CardMetadataLoaded(generation, id, video) => {
            if generation != app.feed_generation || app.screen != Screen::Home {
                return;
            }
            app.metadata_pending.remove(&id);
            if let Some(metadata) = video {
                if metadata.id != id {
                    return;
                }
                if let Some(Card::Video(video)) = app.items.iter_mut().find(|card| card.id() == id)
                {
                    if video.views.is_none() {
                        video.views = metadata.views;
                    }
                    if video.published.is_none() {
                        video.published = metadata.published;
                    }
                }
            }
            if app.metadata_pending.is_empty() {
                let page = yute::backend::models::FeedPage {
                    chips: app.chips.clone(),
                    items: app.items.clone(),
                    continuation: app.continuation_token.clone(),
                };
                if let Ok(json) = serde_json::to_string(&page) {
                    let _ = app
                        .thumbs
                        .cache()
                        .save_feed_cache(&feed_cache_key(app, "feed_home"), &json);
                }
            }
        }
        AppEvent::FeedLoaded(generation, res) => {
            if generation != app.feed_generation {
                return;
            }
            app.is_loading = false;
            match res {
                Ok(page) => {
                    app.feed_error = None;
                    if !page.chips.is_empty() {
                        app.chips = page.chips.clone();
                    }
                    let selected_id = app.selected_card().map(|c| c.id().to_string());
                    app.items = page.items.clone();
                    if app.screen == Screen::Subscriptions {
                        refresh_subscription_new_state(app);
                    }
                    if let Some(id) = selected_id {
                        let index = app.filtered_cards().position(|c| c.id() == id);
                        if let Some(index) = index {
                            app.selected_index = index;
                        }
                    }
                    app.selected_index = app
                        .selected_index
                        .min(app.filtered_count().saturating_sub(1));
                    app.continuation_token = page.continuation.clone();
                    app.continuation_failed = false;
                    if app.screen == Screen::Search
                        && app.selected_index == 0
                        && matches!(app.selected_card(),Some(Card::Playlist(p)) if p.is_mix)
                    {
                        let first_video = app
                            .filtered_cards()
                            .position(|c| matches!(c, Card::Video(_)));
                        if let Some(i) = first_video {
                            app.selected_index = i;
                        }
                    }
                    app.status_text = format!("Loaded {} items", app.items.len());

                    let cache_key = match app.screen {
                        Screen::Home => match app.home_source {
                            yute::app::FilterKind::Shorts => "feed_home_shorts",
                            yute::app::FilterKind::Live => "feed_home_live",
                            _ => "feed_home",
                        },
                        Screen::Subscriptions => "feed_subs",
                        Screen::History => "feed_history",
                        Screen::Playlists => "feed_playlists",
                        Screen::WatchLater => "feed_watchlater",
                        Screen::Liked => "feed_liked",
                        _ => "",
                    };
                    if !cache_key.is_empty() && !page.items.is_empty() {
                        let final_key = feed_cache_key(app, cache_key);
                        if let Ok(json) = serde_json::to_string(&page) {
                            let _ = app.thumbs.cache().save_feed_cache(&final_key, &json);
                        }
                    }
                }
                Err(err) => {
                    app.status_text = feed_error_message(&err).to_string();
                    app.feed_error = Some(app.status_text.clone());
                }
            }
        }
        AppEvent::FeedContinued(generation, screen, account, token, result) => {
            if generation != app.feed_generation
                || screen != app.screen
                || account != app.account_handle
                || app.continuation_token.as_deref() != Some(&token)
            {
                return;
            }
            app.is_loading_more = false;
            match result {
                Ok(page) => {
                    let before = app.items.len();
                    let visible_before = if screen == Screen::Search {
                        app.filtered_count()
                    } else {
                        before
                    };
                    let mut ids: std::collections::HashSet<String> =
                        app.items.iter().map(|c| c.id().to_string()).collect();
                    for card in page.items {
                        if ids.insert(card.id().to_string()) {
                            app.items.push(card);
                        }
                    }
                    app.continuation_token = page.continuation.filter(|next| next != &token);
                    if app.screen == Screen::Search {
                        if app.filtered_count() == visible_before {
                            app.autofill_pages = app.autofill_pages.saturating_add(1);
                            if app.autofill_pages >= 3 && app.continuation_token.is_some() {
                                app.continuation_failed = true;
                            }
                        } else {
                            app.autofill_pages = 0;
                        }
                    }
                    if app.screen == Screen::Subscriptions {
                        if app.items.len() == before {
                            app.autofill_pages += 1;
                            if app.autofill_pages >= 3 && app.continuation_token.is_some() {
                                app.continuation_failed = true;
                                app.feed_error = Some("YouTube returned repeated empty subscription pages — press r to retry".into());
                            }
                        } else {
                            app.autofill_pages = 0;
                        }
                    }
                    app.status_text = if app.screen == Screen::Search && app.continuation_failed {
                        "No more matching results in pages checked · r retry".into()
                    } else {
                        format!("Loaded {} more items", app.items.len() - before)
                    };
                }
                Err(error) => {
                    app.continuation_failed = true;
                    app.status_text = feed_error_message(&error).to_string();
                    app.feed_error = Some(app.status_text.clone());
                }
            }
        }
        AppEvent::WatchChannelLoaded(id, channel) => {
            if app.player.current_video_id() == Some(id.as_str()) {
                app.watch_channel = channel;
            }
        }
        AppEvent::WatchDataLoaded(id, mut res) => {
            if app.player.current_video_id() != Some(id.as_str()) {
                return;
            }
            if let Ok(ref mut data) = res {
                data.up_next.retain(|card| card.id() != id);
                app.watch_channel = None;
                if let Some(channel_id) = data.video.channel_id.clone() {
                    let backend = Arc::clone(&app.backend);
                    let tx = tx.clone();
                    let id = id.clone();
                    let generation = app
                        .auth_generation
                        .load(std::sync::atomic::Ordering::SeqCst);
                    tokio::spawn(async move {
                        let channel = backend
                            .channel_page(&channel_id, None)
                            .await
                            .ok()
                            .map(|p| p.channel);
                        let _ = tx
                            .send(AppEvent::AccountResult(
                                generation,
                                Box::new(AppEvent::WatchChannelLoaded(id, channel)),
                            ))
                            .await;
                    });
                }
            }
            match res {
                Ok(wd) => {
                    app.watch_error = None;
                    if app.player.current_video_id() == Some(wd.video.id.as_str()) {
                        app.watch_data = Some(wd);
                        ensure_comments(app, tx);
                    } else {
                        app.watch_error =
                            Some("Watch metadata did not identify the current video".into());
                    }
                }
                Err(e) if e.is::<yute::backend::MembersOnlyVideo>() => {
                    if let Some(video) = app.player.current_video.clone() {
                        app.player.stop();
                        app.nav_back();
                        app.members_modal = Some(yute::app::MembersModal { video });
                        app.watch_error = None;
                        app.status_text.clear();
                    }
                }
                Err(e) => {
                    app.watch_error = Some(feed_error_message(&e).to_string());
                    app.status_text = app.watch_error.clone().unwrap_or_default();
                }
            }
        }
        AppEvent::CommentsLoaded(id, result) => {
            if app.player.current_video_id() != Some(id.as_str()) {
                return;
            }
            app.comments_loading = false;
            match result {
                Ok(batch) => {
                    if let Some(watch) = &mut app.watch_data {
                        let mut ids = watch
                            .comments
                            .iter()
                            .map(|c| c.id.clone())
                            .collect::<std::collections::HashSet<_>>();
                        watch.comments.extend(
                            batch
                                .comments
                                .into_iter()
                                .filter(|c| ids.insert(c.id.clone())),
                        );
                        watch.comments_token = batch
                            .continuation
                            .filter(|token| watch.comments_token.as_ref() != Some(token));
                        if batch.create_params.is_some() {
                            watch.comment_create_params = batch.create_params;
                        }
                    }
                }
                Err(_) => app.status_text = "Comments could not load — press c to retry".into(),
            }
        }
        AppEvent::CommentThreadLoaded(
            generation,
            id,
            root_cursor,
            parent_id,
            parent_author,
            result,
        ) => {
            if generation != app.feed_generation
                || app.player.current_video_id() != Some(id.as_str())
            {
                return;
            }
            app.comments_loading = false;
            match result {
                Ok(batch) => {
                    let mut comments = batch.comments;
                    // The detail response commonly repeats the selected parent as the
                    // first item. Keep it: it gives the thread useful context and the
                    // authoritative reaction state/actions.
                    if comments.is_empty() {
                        app.status_text = "This comment has no visible replies".into();
                    } else {
                        app.comment_thread = Some(yute::app::CommentThread {
                            parent_id,
                            parent_author,
                            comments: std::mem::take(&mut comments),
                            root_cursor,
                        });
                        app.comments_cursor = 0;
                        app.status_text = "Reply thread · Esc returns to comments".into();
                    }
                }
                Err(_) => app.status_text = "Replies could not load — press Enter to retry".into(),
            }
        }
        AppEvent::CommentUpdated(generation, id, comment_id, liked, disliked, result) => {
            if generation != app.feed_generation
                || app.player.current_video_id() != Some(id.as_str())
            {
                return;
            }
            match result {
                Ok(()) => {
                    let mut update = |comment: &mut yute::backend::models::CommentItem| {
                        if comment.id == comment_id {
                            comment.is_liked = liked;
                            comment.is_disliked = disliked;
                            true
                        } else {
                            false
                        }
                    };
                    let mut changed = app
                        .comment_thread
                        .as_mut()
                        .is_some_and(|thread| thread.comments.iter_mut().any(&mut update));
                    if !changed {
                        changed = app
                            .watch_data
                            .as_mut()
                            .is_some_and(|watch| watch.comments.iter_mut().any(&mut update));
                    }
                    app.status_text = if changed {
                        "Comment reaction saved"
                    } else {
                        "Comment reaction saved · refresh comments to verify"
                    }
                    .into();
                }
                Err(error) => app.status_text = mutation_error_message(&error),
            }
        }
        AppEvent::CommentCreated(generation, id, parent_id, result) => {
            if generation != app.feed_generation
                || app.player.current_video_id() != Some(id.as_str())
            {
                return;
            }
            app.comment_posting = false;
            match result {
                Ok(created) => {
                    app.focus = Focus::Content;
                    app.comment_draft = None;
                    app.comment_input.clear();
                    if let Some(comment) = created {
                        if !comment.id.is_empty() {
                            app.owned_comment_ids.insert(comment.id.clone());
                        }
                        if parent_id.is_some() {
                            if let Some(thread) = &mut app.comment_thread {
                                if !thread.comments.iter().any(|c| c.id == comment.id) {
                                    thread.comments.push(comment);
                                    app.comments_cursor = thread.comments.len().saturating_sub(1);
                                }
                            } else if let Some(parent) = parent_id.as_deref() {
                                if let Some(watch) = &mut app.watch_data {
                                    if let Some(root) =
                                        watch.comments.iter_mut().find(|c| c.id == parent)
                                    {
                                        root.reply_count =
                                            Some(root.reply_count.unwrap_or(0).saturating_add(1));
                                    }
                                }
                            }
                        } else if let Some(watch) = &mut app.watch_data {
                            if !watch.comments.iter().any(|c| c.id == comment.id) {
                                watch.comments.insert(0, comment);
                                app.comments_cursor = 0;
                            }
                        }
                    } else {
                        // YouTube explicitly acknowledged the write but omitted the renderer.
                        // Never retry automatically; reload instead to avoid duplicate comments.
                        trigger_watch_fetch(app, tx.clone(), id.clone());
                    }
                    app.status_text = if parent_id.is_some() {
                        "Reply posted"
                    } else {
                        "Comment posted"
                    }
                    .into();
                }
                Err(error) => {
                    app.status_text = mutation_error_message(&error);
                    if app.comment_draft.is_some() {
                        app.focus = Focus::CommentInput;
                    }
                }
            }
        }
        AppEvent::CommentDeleted(generation, id, comment_id, result) => {
            if generation != app.feed_generation
                || app.player.current_video_id() != Some(id.as_str())
            {
                return;
            }
            match result {
                Ok(()) => {
                    app.owned_comment_ids.remove(&comment_id);
                    if let Some(thread) = &mut app.comment_thread {
                        thread.comments.retain(|c| c.id != comment_id);
                        app.comments_cursor = app
                            .comments_cursor
                            .min(thread.comments.len().saturating_sub(1));
                    }
                    if let Some(watch) = &mut app.watch_data {
                        watch.comments.retain(|c| c.id != comment_id);
                        app.comments_cursor = app
                            .comments_cursor
                            .min(watch.comments.len().saturating_sub(1));
                    }
                    app.status_text = "Comment deleted".into();
                }
                Err(error) => app.status_text = mutation_error_message(&error),
            }
        }
        AppEvent::StatusMessage(msg) => {
            app.status_text = msg;
        }
        AppEvent::TerminalCells(width, height) => {
            app.cell_w_px = width as f32;
            app.cell_h_px = height as f32;
            app.thumbs.refresh_cell_size(width, height);
            yute::terminal::remember_cells(width, height);
        }
        AppEvent::CredentialsWaiting(generation) => {
            if generation
                == app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                app.status_text =
                    "Unlock the system keyring to load saved accounts · Search remains available"
                        .into();
            }
        }
        AppEvent::CredentialsLoaded(generation, result) => {
            app.credentials_pending = false;
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.credentials_loaded = result.is_ok();
            match result {
                Ok(accounts) => {
                    let next = accounts.current_context();
                    let changed = app.account_store.active_id() != accounts.active_id()
                        || app.auth.lock().unwrap().access_token != next.access_token;
                    if changed {
                        app.reset_playback_scope();
                    }
                    app.accounts = accounts.profiles.clone();
                    app.active_account_index = accounts.active_index();
                    app.account_name = app.accounts[app.active_account_index].name.clone();
                    app.account_handle = app.accounts[app.active_account_index].handle.clone();
                    app.account_store = accounts;
                    if changed {
                        app.load_playback_state();
                        app.auth.lock().unwrap().cancelled.cancel();
                        app.auth = Arc::new(std::sync::Mutex::new(next));
                        app.rebuild_backend();
                        app.feed_generation = app.feed_generation.wrapping_add(1);
                        app.items.clear();
                        app.continuation_token = None;
                        if app.screen == Screen::Home {
                            try_load_feed_cache(app, "feed_home");
                            trigger_home_fetch(app, tx.clone(), None);
                        } else if app.screen == Screen::Search && !app.search_query.is_empty() {
                            trigger_search_fetch(app, tx.clone(), app.search_query.clone());
                        } else {
                            ensure_screen_loaded(app, tx.clone());
                        }
                    }
                    refresh_account_profiles(app, tx);
                }
                Err(_) => {
                    app.status_text =
                        "Credentials locked or unreadable; unlock the keyring or check YUTE_KEYFILE"
                            .into()
                }
            }
        }
        AppEvent::AccountRemoved(id, result) => {
            if result.is_ok() {
                let was_active = app.account_store.active_id() == id;
                app.account_store.forget(&id);
                app.accounts = app.account_store.profiles.clone();
                if was_active {
                    activate_account(app, 0, tx.clone());
                    app.account_store.forget(&id);
                }
                app.active_account_index = app.account_store.active_index();
                app.accounts_cursor = app.active_account_index;
                app.status_text = "Account removed locally".into();
            } else {
                app.status_text = "Could not remove saved credentials".into();
            }
        }
        AppEvent::LoginDisplay(generation, event) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            if let Some(modal) = &mut app.login_modal {
                modal.update(event);
            }
        }
        AppEvent::LoginStatus(generation, message) => {
            if generation
                == app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                app.login_modal = None;
                app.status_text = message;
            }
        }
        AppEvent::LoginSucceeded(generation, name, handle) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            app.login_modal = None;
            app.config.backend.auth = "tv_oauth".into();
            hydrate_accounts(app, tx.clone());
            let saved = app.config.save().is_ok();
            if let Ok(mut auth) = app.auth.lock() {
                auth.auth_file_path = Some(yute_core::credentials::path());
            }
            app.account_name = if name.is_empty() {
                "Signed in".into()
            } else {
                name
            };
            app.account_handle = handle;
            app.nav_history.clear();
            app.nav_future.clear();
            app.screen = Screen::Home;
            app.detail_route = None;
            app.items.clear();
            app.selected_index = 0;
            app.scroll_row = 0;
            app.filter_kind = yute::app::FilterKind::All;
            app.filter_text.clear();
            app.status_text = if saved {
                "Signed in"
            } else {
                "Signed in; could not save login mode"
            }
            .into();
            refresh_account_profiles(app, tx.clone());
            trigger_home_fetch(app, tx, None);
        }
        AppEvent::AccountProfiles(generation, result) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            if let Ok(profiles) = result {
                app.account_store
                    .import_profiles(profiles, &app.auth.lock().unwrap());
                app.accounts = app.account_store.profiles.clone();
                app.active_account_index = app.account_store.active_index();
                if let Some(profile) = app.accounts.get(app.active_account_index) {
                    app.account_name = profile.name.clone();
                    app.account_handle = profile.handle.clone();
                    app.auth.lock().unwrap().page_id = profile.channel_id.clone();
                }
                app.account_store.persist_background();
            }
        }
        AppEvent::AccountLoaded(generation, res) => {
            if generation
                != app
                    .auth_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
            {
                return;
            }
            if let Ok((name, handle)) = res {
                if !name.is_empty() {
                    app.account_name = name;
                }
                if !handle.is_empty() {
                    app.account_handle = handle;
                }
                app.account_store
                    .update_profile(&app.account_name, &app.account_handle);
                app.accounts = app.account_store.profiles.clone();
                if let Some(ch) = app.account_name.chars().next() {
                    app.account_initial = ch.to_uppercase().to_string();
                }
            }
        }
        _ => {}
    }
}

fn subscriptions_seen_path(app: &App) -> std::path::PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| yute::config::resolve_path("~/.local/state"))
        .join("yute")
        .join(format!(
            "subscriptions-seen-{}.json",
            app.account_store.cache_namespace()
        ))
}

fn ensure_subscription_seen_loaded(app: &mut App) {
    if app.subscriptions_seen_loaded {
        return;
    }
    app.subscriptions_seen_loaded = true;
    let path = subscriptions_seen_path(app);
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(seen) =
            serde_json::from_slice::<std::collections::HashMap<String, String>>(&bytes)
        {
            app.subscription_seen = seen;
        }
    }
}

fn persist_subscription_seen(app: &App) {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let path = subscriptions_seen_path(app);
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .is_err()
    {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&app.subscription_seen) else {
        return;
    };
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let write = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut file| {
            use std::io::Write;
            file.write_all(&bytes)?;
            file.sync_all()
        });
    if write.is_ok() {
        let _ = std::fs::rename(&temp, &path);
    } else {
        let _ = std::fs::remove_file(&temp);
    }
}

fn refresh_subscription_new_state(app: &mut App) {
    ensure_subscription_seen_loaded(app);
    app.subscription_latest.clear();
    for card in &app.items {
        let Card::Video(video) = card else {
            continue;
        };
        let Some(channel_id) = video.channel_id.as_ref() else {
            continue;
        };
        app.subscription_latest
            .entry(channel_id.clone())
            .or_insert_with(|| video.id.clone());
    }
    app.subscription_new_channels = app
        .subscription_latest
        .iter()
        .filter_map(|(channel_id, latest)| {
            (app.subscription_seen.get(channel_id) != Some(latest)).then_some(channel_id.clone())
        })
        .collect();
}

fn mark_subscription_seen(app: &mut App, channel_id: &str) {
    ensure_subscription_seen_loaded(app);
    if let Some(latest) = app.subscription_latest.get(channel_id).cloned() {
        app.subscription_seen.insert(channel_id.to_string(), latest);
        app.subscription_new_channels.remove(channel_id);
        persist_subscription_seen(app);
    }
}

fn try_load_feed_cache(app: &mut App, key: &str) {
    if !app.items.is_empty() {
        return;
    }
    let final_key = feed_cache_key(app, key);
    let ttl_sec = 0; // Stale-while-revalidate: age never prevents first paint.
    let json = app.thumbs.cache().load_feed_cache(&final_key, ttl_sec);
    if let Some(json) = json {
        if let Ok(page) = serde_json::from_str::<yute::backend::models::FeedPage>(&json) {
            if !page.items.is_empty() {
                app.items = page
                    .items
                    .into_iter()
                    .filter(|c| !matches!(c, Card::Video(v) if v.id.starts_with("UC") && v.id.len() != 11))
                    .collect();
                app.continuation_token = page.continuation;
                if !page.chips.is_empty() {
                    app.chips = page.chips;
                }
                app.status_text = format!("Loaded {} items (cached)", app.items.len());
            }
        }
    }
}

fn ensure_screen_loaded(app: &mut App, tx: Sender<AppEvent>) {
    if app.anonymous_library() {
        app.is_loading = false;
        app.items.clear();
        app.status_text = "Sign in with :account add".into();
        return;
    }
    if !app.items.is_empty() || app.is_loading {
        return;
    }
    match app.screen {
        Screen::Home => {
            try_load_feed_cache(app, "feed_home");
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading Home...".to_string();
                trigger_home_fetch(app, tx, None);
            }
        }
        Screen::Subscriptions => {
            try_load_feed_cache(app, "feed_subs");
            if !app.items.is_empty() {
                refresh_subscription_new_state(app);
            }
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading Subscriptions...".to_string();
                let backend = Arc::clone(&app.backend);
                let generation = app.begin_feed_request();
                tokio::spawn(async move {
                    let res = backend.subscriptions().await;
                    let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
                });
            }
        }
        Screen::History => {
            try_load_feed_cache(app, "feed_history");
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading History...".to_string();
                let backend = Arc::clone(&app.backend);
                let generation = app.begin_feed_request();
                tokio::spawn(async move {
                    let res = backend.history().await;
                    let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
                });
            }
        }
        Screen::Playlists => {
            try_load_feed_cache(app, "feed_playlists");
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading Playlists...".to_string();
                let backend = Arc::clone(&app.backend);
                let generation = app.begin_feed_request();
                tokio::spawn(async move {
                    let res = backend.playlists().await;
                    let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
                });
            }
        }
        Screen::WatchLater => {
            try_load_feed_cache(app, "feed_watchlater");
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading Watch Later...".to_string();
                let backend = Arc::clone(&app.backend);
                let generation = app.begin_feed_request();
                tokio::spawn(async move {
                    let res = backend.watch_later().await;
                    let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
                });
            }
        }
        Screen::Liked => {
            try_load_feed_cache(app, "feed_liked");
            if app.items.is_empty() {
                app.is_loading = true;
                app.status_text = "Loading Liked Videos...".to_string();
                let backend = Arc::clone(&app.backend);
                let generation = app.begin_feed_request();
                tokio::spawn(async move {
                    let res = backend.playlist("LL").await;
                    let _ = tx.send(AppEvent::FeedLoaded(generation, res)).await;
                });
            }
        }
        Screen::LocalVideos => {
            let page = scan_local_videos(&app.config.local.dirs, &app.config.downloads.directory);
            app.items = page.items;
            app.status_text = format!("Loaded {} local videos", app.items.len());
        }
        Screen::Queue => {
            app.items = app
                .player
                .queue
                .items()
                .iter()
                .cloned()
                .map(Card::Video)
                .collect();
            app.status_text = format!("Queue: {} items", app.items.len());
        }
        _ => {}
    }
}

fn trigger_oauth_device_flow(app: &mut App, tx: Sender<AppEvent>) {
    if app.private_session {
        app.status_text = "Sign-in is disabled in private browsing".into();
        return;
    }
    if let Some(old) = app.login_modal.take() {
        old.cancelled.cancel();
    }
    let cancelled = yute_core::oauth::CancellationToken::new();
    app.login_modal = Some(ui::signin::LoginModal::new(cancelled.clone()));
    app.account_picker = false;
    app.status_text = "Requesting TV sign-in code…".into();
    let generation = app
        .auth_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    let language = (app.config.backend.hl.clone(), app.config.backend.gl.clone());
    tokio::spawn(async move {
        let (events, mut updates) = tokio::sync::mpsc::unbounded_channel();
        let flow = yute_core::oauth::device_login(
            yute::config::resolve_path("~/.config/yute/auth.json"),
            language,
            cancelled,
            events,
        );
        tokio::pin!(flow);
        loop {
            tokio::select! {
                Some(event)=updates.recv()=>{ if tx.send(AppEvent::LoginDisplay(generation,event)).await.is_err() { return; } },
                result=&mut flow=>{
                    let event=match result {
                        Ok(account)=>AppEvent::LoginSucceeded(generation,account.name,account.handle),
                        Err(error)=>AppEvent::LoginStatus(generation,error.to_string()),
                    };
                    let _=tx.send(event).await; break;
                }
            }
        }
    });
}

async fn run_login() -> anyhow::Result<()> {
    let config = Config::load();
    let cancelled = yute_core::oauth::CancellationToken::new();
    let (events, mut updates) = tokio::sync::mpsc::unbounded_channel();
    let flow = yute_core::oauth::device_login(
        yute::config::resolve_path("~/.config/yute/auth.json"),
        (config.backend.hl.clone(), config.backend.gl.clone()),
        cancelled.clone(),
        events,
    );
    tokio::pin!(flow);
    loop {
        tokio::select! {
            _=tokio::signal::ctrl_c()=>{cancelled.cancel(); anyhow::bail!("Sign-in cancelled");},
            Some(event)=updates.recv()=>{ if let yute_core::oauth::LoginEvent::Code{user_code,verification_url,..}=event {
                println!("Open {verification_url} and enter {user_code}. Ctrl+C cancels.");
                println!("{}",ui::signin::qr_text(&verification_url));
            }},
            result=&mut flow=>{
                let account=result?;
                let mut config=config.clone(); config.backend.auth="tv_oauth".into(); config.save()?;
                println!("Signed in as {}. Credentials saved.",account.name);
                return Ok(());
            }
        }
    }
}

async fn run_dump_tv(query: &str) -> anyhow::Result<()> {
    use serde_json::json;
    use std::fs;
    use std::io::Write;
    use yute::backend::auth::AuthContext;
    use yute::backend::innertube::InnerTubeBackend;
    use yute::config::resolve_path;

    let debug_dir = resolve_path("~/.cache/yute/debug");
    let _ = fs::create_dir_all(&debug_dir);

    let auth_path = resolve_path("~/.config/yute/auth.json");
    let cookies_path = resolve_path("~/.config/yute/cookies.txt");
    let mut auth = AuthContext::default();
    let _ = auth.load_auth(&auth_path, &cookies_path);

    let is_authed = auth.access_token.is_some();
    let backend = InnerTubeBackend::new(auth);

    println!("==================================================");
    println!("     TVHTML5 Milestone 0 Raw Dumps Spike");
    println!("==================================================");
    println!(
        "Auth mode: {}",
        if is_authed {
            "OAuth Bearer Token"
        } else {
            "Unauthenticated / Guest"
        }
    );
    println!("Output directory: {}\n", debug_dir.display());

    // 1. Home / Browse (FEwhat_to_watch)
    print!("Fetching TVHTML5 browse (FEwhat_to_watch)... ");
    let _ = std::io::stdout().flush();
    let home_body = backend.make_body(json!({ "browseId": "FEwhat_to_watch" }));
    let home_val = backend.post_endpoint("browse", home_body).await?;
    let home_path = debug_dir.join("tv_browse_home.json");
    fs::write(&home_path, serde_json::to_string_pretty(&home_val)?)?;
    println!(
        "OK ({} bytes written to {})",
        fs::metadata(&home_path)?.len(),
        home_path.file_name().unwrap().to_string_lossy()
    );

    // 2. Search
    print!("Fetching TVHTML5 search ('{}')... ", query);
    let _ = std::io::stdout().flush();
    let search_body = backend.make_body(json!({ "query": query }));
    let search_val = backend.post_endpoint("search", search_body).await?;
    let search_path = debug_dir.join("tv_search.json");
    fs::write(&search_path, serde_json::to_string_pretty(&search_val)?)?;
    println!(
        "OK ({} bytes written to {})",
        fs::metadata(&search_path)?.len(),
        search_path.file_name().unwrap().to_string_lossy()
    );

    // Extract first video id from home or search for next & player
    let mut sample_video_id = "dQw4w9WgXcQ".to_string();
    let page = yute::backend::parse::parse_feed_page(&home_val);
    if let Some(card) = page.items.first() {
        sample_video_id = card.id().to_string();
    } else {
        let s_page = yute::backend::parse::parse_feed_page(&search_val);
        if let Some(card) = s_page.items.first() {
            sample_video_id = card.id().to_string();
        }
    }

    // 3. Next endpoint
    print!("Fetching TVHTML5 next (videoId: '{}')... ", sample_video_id);
    let _ = std::io::stdout().flush();
    let next_body = backend.make_body(json!({ "videoId": sample_video_id }));
    let next_val = backend.post_endpoint("next", next_body).await?;
    let next_path = debug_dir.join("tv_next.json");
    fs::write(&next_path, serde_json::to_string_pretty(&next_val)?)?;
    println!(
        "OK ({} bytes written to {})",
        fs::metadata(&next_path)?.len(),
        next_path.file_name().unwrap().to_string_lossy()
    );

    // 4. Player endpoint (for playback tracking inspection)
    print!(
        "Fetching TVHTML5 player (videoId: '{}')... ",
        sample_video_id
    );
    let _ = std::io::stdout().flush();
    let player_body = backend.make_body(json!({ "videoId": sample_video_id }));
    let player_val = backend.post_endpoint("player", player_body).await?;
    let player_path = debug_dir.join("tv_player.json");
    fs::write(&player_path, serde_json::to_string_pretty(&player_val)?)?;
    println!(
        "OK ({} bytes written to {})",
        fs::metadata(&player_path)?.len(),
        player_path.file_name().unwrap().to_string_lossy()
    );

    println!("\n==================================================");
    println!("                  Dump Analysis");
    println!("==================================================");

    // Analyze visitorData
    let vis = home_val
        .pointer("/responseContext/visitorData")
        .and_then(|v| v.as_str())
        .unwrap_or("(none)");
    println!("visitorData: {}", vis);

    // Analyze Home Renderers
    let home_str = serde_json::to_string(&home_val)?;
    let mut detected_renderers = Vec::new();
    for r in &[
        "tileRenderer",
        "lockupViewModel",
        "gridVideoRenderer",
        "videoRenderer",
        "compactVideoRenderer",
        "reelItemRenderer",
        "shelfRenderer",
        "pivotBarRenderer",
    ] {
        if home_str.contains(r) {
            detected_renderers.push(*r);
        }
    }
    println!("Home items parsed: {}", page.items.len());
    println!("Home renderers detected: {:?}", detected_renderers);

    // Analyze Search Renderers
    let search_str = serde_json::to_string(&search_val)?;
    let mut search_renderers = Vec::new();
    for r in &[
        "tileRenderer",
        "lockupViewModel",
        "gridVideoRenderer",
        "videoRenderer",
        "compactVideoRenderer",
        "reelItemRenderer",
        "shelfRenderer",
    ] {
        if search_str.contains(r) {
            search_renderers.push(*r);
        }
    }
    let s_page = yute::backend::parse::parse_feed_page(&search_val);
    println!("Search items parsed: {}", s_page.items.len());
    println!("Search renderers detected: {:?}", search_renderers);

    // Analyze Playback Tracking
    let pb_url = player_val
        .pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl")
        .and_then(|v| v.as_str());
    let wt_url = player_val
        .pointer("/playbackTracking/videostatsWatchtimeUrl/baseUrl")
        .and_then(|v| v.as_str());
    println!("Playback tracking URL: {}", pb_url.unwrap_or("(none)"));
    println!("Watchtime tracking URL: {}", wt_url.unwrap_or("(none)"));

    println!(
        "\nAll raw dumps successfully saved to: {}",
        debug_dir.display()
    );
    Ok(())
}

// Keep diagnostics concise; never display request URLs, headers or response bodies.
fn feed_error_message(error: &anyhow::Error) -> &'static str {
    if error.is::<yute_core::backend::innertube::RepeatedAccountPage>() {
        return "YouTube repeated this page — existing items kept; r retry";
    }
    let diagnostic = format!("{error:#}").to_ascii_lowercase();
    if diagnostic.contains("401")
        || diagnostic.contains("unauthorized")
        || diagnostic.contains("needs re-login")
    {
        "Needs re-login via TV code — sign in with :account add"
    } else if diagnostic.contains("403") {
        "YouTube rejected this session/client — check Accounts, then press r to retry"
    } else if diagnostic.contains("429") {
        "YouTube rate limited this session — wait, then press r to retry"
    } else if diagnostic.contains("timed out") || diagnostic.contains("timeout") {
        "YouTube timed out — check connection, then press r to retry"
    } else {
        "YouTube feed could not load — press r to retry"
    }
}

/// The flat Home extractor sometimes omits counts. Resolve only visible missing
/// metadata, twice concurrently, without starting a player or reporting a watch.
fn maybe_load_card_metadata(app: &mut App, tx: Sender<AppEvent>) {
    if app.screen != Screen::Home || app.home_source != yute::app::FilterKind::All || app.is_loading
    {
        return;
    }
    if app.metadata_generation != app.feed_generation {
        app.metadata_generation = app.feed_generation;
        app.metadata_pending.clear();
        app.metadata_attempted.clear();
    }
    let slots = 2usize.saturating_sub(app.metadata_pending.len());
    if slots == 0 || app.metadata_attempted.len() >= 200 {
        return;
    }
    let start = app.scroll_row.saturating_mul(app.rendered_columns);
    let ids = app
        .filtered_cards()
        .skip(start)
        .take(app.rendered_columns.saturating_mul(app.rendered_rows))
        .filter_map(|card| match card {
            Card::Video(video)
                if (video.views.is_none() || video.published.is_none())
                    && !app.metadata_attempted.contains(&video.id) =>
            {
                Some(video.id.clone())
            }
            _ => None,
        })
        .take(slots)
        .collect::<Vec<_>>();
    for id in ids {
        let Ok(permit) = Arc::clone(&app.metadata_slots).try_acquire_owned() else {
            break;
        };
        app.metadata_pending.insert(id.clone());
        app.metadata_attempted.insert(id.clone());
        let backend = Arc::clone(&app.backend);
        let generation = app.feed_generation;
        let tx = tx.clone();
        tokio::spawn(async move {
            let data = tokio::time::timeout(Duration::from_secs(12), backend.video_metadata(&id))
                .await
                .ok()
                .and_then(Result::ok)
                .filter(|video| video.id == id);
            let _ = tx
                .send(AppEvent::CardMetadataLoaded(generation, id, data))
                .await;
            drop(permit);
        });
    }
}

fn load_subscribed_channels(app: &mut App, tx: Sender<AppEvent>, show: bool) {
    if !app.is_authenticated() {
        if show {
            app.items.clear();
            app.channel_items.clear();
        }
        app.is_loading = false;
        return;
    }
    if show {
        app.items = app.subscribed_channels.clone();
    }
    if app.channels_loading {
        return;
    }
    if show && app.subscribed_channels.is_empty() {
        try_load_feed_cache(app, "feed_subscribed_channels");
    }
    app.channels_loading = true;
    if show {
        app.is_loading = app.items.is_empty();
    }
    app.channels_error = None;
    let backend = app.backend.clone();
    let generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    tokio::spawn(async move {
        let result = backend.subscribed_channels(None).await;
        let _ = tx
            .send(AppEvent::SubscribedChannels(generation, result))
            .await;
    });
}
fn queue_playlist(app: &mut App, card: Card, play: bool, tx: Sender<AppEvent>) {
    let Card::Playlist(p) = card else {
        return;
    };
    let backend = app.backend.clone();
    let generation = app
        .auth_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    app.status_text = "Loading playlist...".into();
    tokio::spawn(async move {
        let result = async {
            let mut page = backend.playlist(&p.id).await?;
            let mut seen = std::collections::HashSet::new();
            while let Some(token) = page.continuation.take() {
                if !seen.insert(token.clone()) {
                    anyhow::bail!("Repeated playlist continuation");
                }
                let next = backend.continue_feed(&token).await?;
                page.items.extend(next.items);
                page.continuation = next.continuation;
                if page.items.len() > 20000 {
                    anyhow::bail!("Playlist exceeds local queue limit");
                }
            }
            Ok(page)
        }
        .await;
        let _ = tx
            .send(AppEvent::QueuePlaylist(generation, play, result))
            .await;
    });
}
fn maybe_load_channel_avatars(app: &mut App, tx: Sender<AppEvent>) {
    if app.screen != Screen::Home
        || app.filter_kind != yute::app::FilterKind::Channels
        || app.is_loading
    {
        return;
    }
    app.refresh_channel_items();
    let slots = 2usize.saturating_sub(app.metadata_pending.len());
    let ids = app
        .filtered_cards()
        .skip(app.scroll_row * app.rendered_columns)
        .take(app.rendered_columns * app.rendered_rows)
        .filter_map(|card| match card {
            Card::Channel(c)
                if c.avatar_url.as_ref().is_none_or(String::is_empty)
                    && !app.metadata_attempted.contains(&c.id) =>
            {
                Some(c.id.clone())
            }
            _ => None,
        })
        .take(slots)
        .collect::<Vec<_>>();
    for id in ids {
        let Ok(permit) = Arc::clone(&app.metadata_slots).try_acquire_owned() else {
            break;
        };
        app.metadata_pending.insert(id.clone());
        app.metadata_attempted.insert(id.clone());
        // Avatars are public: a legacy session must not block their lookup.
        let session = app.auth.lock().unwrap();
        let backend =
            yute::backend::innertube::InnerTubeBackend::new(yute::backend::auth::AuthContext {
                hl: session.hl.clone(),
                gl: session.gl.clone(),
                ..Default::default()
            });
        drop(session);
        let cancelled = app.metadata_cancelled.clone();
        let generation = app.feed_generation;
        let tx = tx.clone();
        tokio::spawn(async move {
            let avatar = tokio::select! {
                _ = cancelled.cancelled() => None,
                result = tokio::time::timeout(Duration::from_secs(12), backend.channel_page(&id, None)) => result.ok().and_then(Result::ok).and_then(|page| page.channel.avatar_url),
            };
            let _ = tx
                .send(AppEvent::ChannelAvatarLoaded(generation, id, avatar))
                .await;
            drop(permit);
        });
    }
}

fn maybe_continue_feed(app: &mut App, tx: Sender<AppEvent>) {
    if app.is_loading
        || app.is_loading_more
        || app.continuation_failed
        || (app.focus != Focus::Content && app.screen != Screen::Subscriptions)
        || !matches!(
            app.screen,
            Screen::Home
                | Screen::Subscriptions
                | Screen::History
                | Screen::WatchLater
                | Screen::Liked
                | Screen::Playlists
                | Screen::PlaylistView
                | Screen::ChannelView
                | Screen::Search
        )
    {
        return;
    }
    let count = app.filtered_count();
    if app.screen != Screen::Subscriptions && app.selected_index + app.rendered_columns * 2 < count
    {
        return;
    }
    let Some(token) = app.continuation_token.clone() else {
        return;
    };
    if app.screen != Screen::Subscriptions
        && app.screen != Screen::Search
        && count < app.rendered_columns * app.rendered_rows
    {
        if app.autofill_pages >= 3 {
            return;
        }
        app.autofill_pages += 1;
    }
    app.is_loading_more = true;
    let backend = Arc::clone(&app.backend);
    let screen = app.screen;
    let account = app.account_handle.clone();
    let generation = app.feed_generation;
    let query = app.search_query.clone();
    let (options, _) =
        app.search_options
            .biased(&query, &app.config.search, app.music_bias_disabled);
    let cancelled = app.metadata_cancelled.clone();
    tokio::spawn(async move {
        let fetch = async {
            if screen == Screen::Search {
                backend.search_options(&query, &options, Some(&token)).await
            } else {
                backend.continue_feed(&token).await
            }
        };
        let result = tokio::select! {_=cancelled.cancelled()=>return,result=fetch=>result};
        let _ = tx
            .send(AppEvent::FeedContinued(
                generation, screen, account, token, result,
            ))
            .await;
    });
}

fn refresh_current_feed(app: &mut App, tx: Sender<AppEvent>) {
    if app.screen == Screen::Search {
        trigger_search_fetch(app, tx, app.search_query.clone());
        return;
    }
    if app.is_loading || app.is_loading_more {
        return;
    }
    if app.screen == Screen::Home
        && matches!(
            app.home_source,
            yute::app::FilterKind::Shorts | yute::app::FilterKind::Live
        )
    {
        let category = if app.home_source == yute::app::FilterKind::Shorts {
            yute::backend::models::HomeCategory::Shorts
        } else {
            yute::backend::models::HomeCategory::Live
        };
        let backend = Arc::clone(&app.backend);
        let generation = app.begin_feed_request();
        tokio::spawn(async move {
            let result = backend.home_category(category).await;
            let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
        });
        return;
    }

    match &app.detail_route {
        Some(yute::app::DetailRoute::Channel(_)) => {
            fetch_channel(app, tx);
            return;
        }
        Some(yute::app::DetailRoute::Playlist(playlist)) => {
            let id = playlist.id.clone();
            let backend = Arc::clone(&app.backend);
            let generation = app.begin_feed_request();
            tokio::spawn(async move {
                let result = backend.playlist(&id).await;
                let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
            });
            return;
        }
        Some(yute::app::DetailRoute::LocalCollection { .. }) => {
            app.status_text = "Reopen the collection with its browse/feed command".into();
            return;
        }
        None => {}
    }
    let screen = app.screen;
    if !matches!(
        screen,
        Screen::Home
            | Screen::Subscriptions
            | Screen::History
            | Screen::WatchLater
            | Screen::Liked
            | Screen::Playlists
            | Screen::Search
    ) {
        app.status_text = "Open a feed to refresh it".to_string();
        return;
    }
    app.is_loading = true;
    if app.screen == Screen::Home && app.filter_kind == yute::app::FilterKind::Channels {
        load_subscribed_channels(app, tx, true);
        return;
    }
    app.status_text = "Refreshing…".to_string();
    let backend = Arc::clone(&app.backend);
    let query = app.search_query.clone();
    let generation = app.begin_feed_request();
    tokio::spawn(async move {
        let result = match screen {
            Screen::Home => backend.home(None).await,
            Screen::Subscriptions => backend.subscriptions().await,
            Screen::History => backend.history().await,
            Screen::WatchLater => backend.watch_later().await,
            Screen::Liked => backend.playlist("LL").await,
            Screen::Playlists => backend.playlists().await,
            Screen::Search => {
                backend
                    .search(&query, &SearchFilters::default(), None)
                    .await
            }
            _ => unreachable!(),
        };
        let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
    });
}

fn apply_stream_cache(app: &App) {
    if app.settings_index == 0 && app.player.is_alive() {
        app.player.send_command(IpcCommand::SetProperty(
            "ytdl-format",
            serde_json::json!(app.config.playback.resolved_ytdl_format()),
        ));
    }
    if app.settings_index == 3 && app.player.is_alive() {
        for (name, value) in [
            (
                "cache-secs",
                serde_json::json!(app.config.playback.stream_cache_seconds.clamp(5, 120)),
            ),
            (
                "demuxer-readahead-secs",
                serde_json::json!(app.config.playback.stream_cache_seconds.clamp(5, 120)),
            ),
            (
                "demuxer-max-bytes",
                serde_json::json!(u64::from(app.config.playback.stream_cache_mb()) * 1024 * 1024),
            ),
            (
                "demuxer-max-back-bytes",
                serde_json::json!(
                    u64::from(app.config.playback.stream_back_cache_mb()) * 1024 * 1024
                ),
            ),
        ] {
            app.player
                .send_command(IpcCommand::SetProperty(name, value));
        }
    }
}

fn dispatch_command(app: &mut App, command: yute::commands::Command, tx: Sender<AppEvent>) {
    use yute::commands::{Command, CopyTarget};
    match command {
        Command::Details => {
            let Some(id) = app.player.current_video_id().map(str::to_string) else {
                app.status_text = "No active video — select one and press Enter".into();
                return;
            };
            if app.screen != Screen::Watch {
                app.transition(Screen::Watch, true);
            }
            app.focus = Focus::Content;
            app.watch_pane = yute::app::WatchPane::Video;
            if app
                .watch_data
                .as_ref()
                .is_none_or(|watch| watch.video.id != id)
            {
                trigger_watch_fetch(app, tx, id);
            }
        }
        Command::View(mode) => {
            let next = match mode.as_str() {
                "grid" => yute::app::ViewMode::Grid,
                "list" => yute::app::ViewMode::List,
                _ => {
                    app.toggle_view_mode();
                    app.status_text = format!("View: {:?}", app.current_view_mode());
                    return;
                }
            };
            if app.screen == Screen::Search {
                app.search_view_mode = next;
            } else {
                app.view_mode = next;
            }
            app.scroll_row = 0;
            app.status_text = format!("View: {:?}", app.current_view_mode());
        }
        Command::WatchSection(section) => {
            let Some(id) = app.player.current_video_id().map(str::to_string) else {
                app.status_text = "No active video — select one and press Enter".into();
                return;
            };
            if app.screen != Screen::Watch {
                app.transition(Screen::Watch, true);
            }
            app.focus = Focus::Content;
            app.watch_pane = match section.as_str() {
                "comments" => yute::app::WatchPane::Comments,
                "suggestions" => yute::app::WatchPane::Suggestions,
                _ => yute::app::WatchPane::Description,
            };
            if app
                .watch_data
                .as_ref()
                .is_none_or(|watch| watch.video.id != id)
            {
                trigger_watch_fetch(app, tx.clone(), id);
            }
            if app.watch_pane == yute::app::WatchPane::Comments {
                ensure_comments(app, tx);
            }
        }
        Command::Comment(action) => {
            let Some(id) = app.player.current_video_id().map(str::to_string) else {
                app.status_text = "No active video — play a video first".into();
                return;
            };
            if app.screen != Screen::Watch {
                app.transition(Screen::Watch, true);
            }
            app.focus = Focus::Content;
            app.watch_pane = yute::app::WatchPane::Comments;
            if app
                .watch_data
                .as_ref()
                .is_none_or(|watch| watch.video.id != id)
            {
                trigger_watch_fetch(app, tx.clone(), id);
                app.status_text =
                    "Loading comments — run the comment command again when ready".into();
                return;
            }
            ensure_comments(app, tx.clone());
            match action.as_str() {
                "new" => compose_comment(app, false),
                "reply" => compose_comment(app, true),
                "delete" => request_delete_comment(app),
                "like" => react_comment(app, true, tx),
                "dislike" => react_comment(app, false, tx),
                _ => app.status_text = "Unknown comment action".into(),
            }
        }
        Command::Set(key, value) => {
            let bool_value = |value: &str| matches!(value, "on" | "true" | "yes");
            match key.as_str() {
                "theme" => {
                    dispatch_command(app, Command::Theme(value), tx);
                    return;
                }
                "graphics" => {
                    dispatch_command(app, Command::Graphics(value), tx);
                    return;
                }
                "quality" => {
                    dispatch_command(app, Command::Quality(Some(value)), tx);
                    return;
                }
                "icons" => {
                    app.config.general.icons = value;
                    app.config.ui.icons = None;
                }
                "columns" => {
                    app.config.grid.columns = if value == "auto" {
                        0
                    } else {
                        value.parse().unwrap_or(0)
                    };
                    app.scroll_row = 0;
                }
                "density" => {
                    app.config.grid.density = value;
                    app.scroll_row = 0;
                }
                "card-avatars" => app.config.grid.card_avatars = value,
                "min-card-width" => app.config.grid.min_card_width = value.parse().unwrap_or(30),
                "scrolloff" => app.config.ui.scrolloff = value.parse().unwrap_or(3),
                "action-bar" => app.config.ui.action_bar = value,
                "sidebar-channels" => app.config.ui.sidebar_channels = bool_value(&value),
                "sidebar-at-launch" => {
                    app.config.ui.sidebar_at_launch = value;
                    if app.config.ui.sidebar_at_launch == "remember" {
                        app.remember_sidebar_state();
                    }
                }
                "start-anonymous" => app.config.general.start_anonymous = bool_value(&value),
                "autoplay" => app.config.playback.autoplay = bool_value(&value),
                "enhanced-bitrate" => app.config.playback.enhanced_bitrate = bool_value(&value),
                "original-audio" => app.config.playback.prefer_original_audio = bool_value(&value),
                "remember-channel-speed" => {
                    app.config.playback.remember_channel_speed = bool_value(&value)
                }
                "history-sync" => app.config.playback.mark_watched = bool_value(&value),
                "search-remember" => {
                    app.config.search.remember = bool_value(&value);
                    persist_histories(app);
                }
                "osd-bar" => app.config.playback.osd_bar = bool_value(&value),
                "user-mpv-config" => app.config.playback.use_user_mpv_config = bool_value(&value),
                "cache-seconds" => {
                    app.config.playback.stream_cache_seconds = value.parse().unwrap_or(20);
                    if app.player.is_alive() {
                        for (name, property) in [
                            (
                                "cache-secs",
                                serde_json::json!(app
                                    .config
                                    .playback
                                    .stream_cache_seconds
                                    .clamp(5, 120)),
                            ),
                            (
                                "demuxer-readahead-secs",
                                serde_json::json!(app
                                    .config
                                    .playback
                                    .stream_cache_seconds
                                    .clamp(5, 120)),
                            ),
                            (
                                "demuxer-max-bytes",
                                serde_json::json!(
                                    u64::from(app.config.playback.stream_cache_mb()) * 1024 * 1024
                                ),
                            ),
                            (
                                "demuxer-max-back-bytes",
                                serde_json::json!(
                                    u64::from(app.config.playback.stream_back_cache_mb())
                                        * 1024
                                        * 1024
                                ),
                            ),
                        ] {
                            app.player
                                .send_command(IpcCommand::SetProperty(name, property));
                        }
                    }
                }
                "codec" => app.config.playback.preferred_codec = value,
                "audio-codec" => app.config.playback.preferred_audio_codec = value,
                "hwdec" => app.config.playback.hwdec = value,
                "audio-language" => app.config.playback.audio_language = value,
                "subtitle-language" => app.config.playback.subtitle_language = value,
                "language" => app.config.backend.hl = value,
                "region" => app.config.backend.gl = value.to_uppercase(),
                "emoji" => app.config.text.emoji = value,
                "thumbnail-cache" => {
                    app.config.thumbnails.cache_mb = value.parse().unwrap_or(256);
                    app.thumbs.set_budget(app.config.thumbnails.cache_mb);
                }
                "prefetch-pages" => {
                    app.config.thumbnails.prefetch_pages = value.parse().unwrap_or(1)
                }
                "download-dir" => app.config.downloads.directory = value,
                "sidebar-key" => app.config.keys.sidebar = value,
                "sidebar-alt-key" => app.config.keys.sidebar_alt = value,
                "copy-key" => app.config.keys.copy_url = value,
                "center-key" => app.config.keys.center = value,
                "network-engine" => match yute_core::player::network::Engine::parse(&value) {
                    Ok(_) => app.config.playback.network_engine = value,
                    Err(e) => {
                        app.status_text = e.to_string();
                        return;
                    }
                },
                "quit-key" => app.config.keys.quit = value,
                _ => {
                    app.status_text = "Unknown setting key — :help set".into();
                    return;
                }
            }
            if app.config.save().is_ok() {
                app.status_text = format!("Saved {key}");
            } else {
                app.status_text = "Could not save config.toml".into();
            }
        }
        Command::Download(args) => {
            if matches!(
                args.as_str(),
                "pause" | "resume" | "retry" | "status" | "list" | "next" | "run" | "discard"
            ) || args.starts_with("remove ")
            {
                if let Err(error) = download_checkpoint_command(app, &args, tx) {
                    app.status_text = format!("Download: {error}");
                }
                return;
            }
            let Some(card) = app.selected_card().cloned() else {
                app.status_text = "Select a video or playlist first".into();
                return;
            };
            if !matches!(card, Card::Video(_) | Card::Playlist(_)) {
                app.status_text = "Select a video or playlist to download".into();
                return;
            }
            if args.trim() == "playlist" && !matches!(card, Card::Playlist(_)) {
                app.status_text = "Select a playlist for this download".into();
                return;
            }
            if args.trim().is_empty() || args.trim() == "playlist" {
                open_item_menu(app);
                if let Some(menu) = &mut app.action_menu {
                    menu.download = true;
                    menu.stage = yute::actions::MenuStage::DownloadKind;
                }
                return;
            }
            match yute_core::downloads::parse_mode(&args, &app.config) {
                Ok((true, _)) if !matches!(card, Card::Playlist(_)) => {
                    app.status_text = "Select a playlist for this download".into();
                }
                Ok((_, mode)) => {
                    let exact = match &mode {
                        yute_core::downloads::Mode::Video(height)
                            if matches!(card, Card::Video(_))
                                && args.split_whitespace().count() == 2 =>
                        {
                            *height
                        }
                        _ => None,
                    };
                    start_download_job(app, card, mode, exact, tx);
                }
                Err(error) => app.status_text = error.to_string(),
            }
        }
        Command::Theme(name) => match name.as_str() {
            "list" => app.status_text = yute::theme::Theme::names().join(" · "),
            "check" => {
                tokio::spawn(async move {
                    let result = tokio::task::spawn_blocking(|| {
                        yute::live_config::load(yute::terminal::background_light())
                            .map(|(_, theme)| theme.contrast_warnings())
                    })
                    .await;
                    let message=match result{Ok(Ok(w)) if w.is_empty()=>"Theme syntax valid; no known explicit-colour contrast failures (Reset/ANSI unknown)".into(),Ok(Ok(w))=>w.join("; "),_=>"Theme/config check failed: invalid file; previous theme kept".into()};
                    let _ = tx.send(AppEvent::StatusMessage(message)).await;
                });
            }
            "reload" => yute::live_config::reload(tx, app.config.clone(), None, false),
            _ => yute::live_config::reload(tx, app.config.clone(), Some(name), true),
        },
        Command::PlaySelect | Command::Audio => {
            open_item_menu(app);
            if let Some(menu) = &mut app.action_menu {
                if !matches!(menu.card, Card::Video(_))
                    || menu.card.id().starts_with('/')
                    || menu.card.id().starts_with('.')
                {
                    app.action_menu = None;
                    app.status_text = "Select a YouTube video to choose formats".into();
                    return;
                }
                if command == Command::Audio {
                    resolve_menu_formats(app, true, tx);
                } else {
                    menu.stage = yute::actions::MenuStage::PlayAs;
                }
            }
        }
        Command::Quality(quality) => {
            let Some(quality) = quality else {
                app.status_text = format!(
                    "Quality: {} · :quality 720p",
                    app.config.playback.max_resolution
                );
                return;
            };
            app.config.playback.max_resolution = quality.clone();
            if app.config.save().is_err() {
                app.status_text = "Could not save quality".into();
                return;
            }
            if app.player.is_alive() {
                let format = app.config.playback.resolved_ytdl_format();
                app.player.send_command(IpcCommand::SetProperty(
                    "ytdl-format",
                    serde_json::json!(format),
                ));
                if let Some(id) = app.player.current_video_id() {
                    let url = if id.starts_with('/') || id.starts_with('.') {
                        id.to_string()
                    } else {
                        format!("https://www.youtube.com/watch?v={id}")
                    };
                    app.player.send_command(IpcCommand::ChangeQuality(
                        format,
                        url,
                        app.player.status.time_pos,
                        app.player.status.paused,
                    ));
                    app.status_text = format!(
                        "Reloading at {} · quality {quality}",
                        ui::text::truncate_str(&format!("{:.0}s", app.player.status.time_pos), 12)
                    );
                }
            } else {
                app.status_text = format!("Quality {quality} saved for the next video");
            }
        }
        Command::Navigate(screen) => navigate_to_screen(app, screen, tx),
        Command::SearchFilters => {
            app.search_modal = Some(yute::ui::search_filters::Modal {
                draft: app.search_options.clone(),
                ..Default::default()
            });
        }
        Command::Search(query) => {
            app.search_history.record(&query);
            persist_histories(app);
            app.music_bias_disabled = false;
            app.transition(Screen::Search, true);
            app.search_query = query.clone();
            app.focus = Focus::Content;
            trigger_search_fetch(app, tx, query);
        }
        Command::Channel => {
            if let Some(channel) = app.selected_card().and_then(yute::actions::channel_of) {
                dispatch_open(app, yute::actions::OpenAction::OpenChannel(channel), tx);
            } else {
                app.status_text = "Channel ID unavailable for this item".into();
            }
        }
        Command::Playlist => {
            if let Some(Card::Playlist(playlist)) = app.selected_card().cloned() {
                dispatch_open(app, yute::actions::OpenAction::OpenPlaylist(playlist), tx);
            } else {
                app.status_text = "Select a playlist to open it".into();
            }
        }
        Command::Play => {
            if app.selected_card().is_some() {
                play_selected_card(app, tx);
            } else {
                send_player_command(app, IpcCommand::Play);
            }
        }
        Command::Pause => send_player_command(app, IpcCommand::Pause),
        Command::Stats => {
            if app.player.current_video.is_none() {
                app.status_text = "Play a video first".into();
            } else {
                app.show_playback_stats = !(app.screen == Screen::Watch && app.show_playback_stats);
                app.set_screen(Screen::Watch);
                app.focus = Focus::Content;
            }
        }
        Command::Toggle => send_player_command(app, IpcCommand::TogglePause),
        Command::Stop => {
            stop_live_chat(app);
            app.cancel_caption_request();
            app.shorts = None;
            app.radio_enabled = false;
            app.radio_recent.clear();
            app.pending_queue_launch = None;
            app.pending_subtitle = None;
            app.checkpoint_playback(true);
            app.sponsor_generation = app.sponsor_generation.wrapping_add(1);
            if let Some(task) = app.sponsor_request.take() {
                task.abort();
            }
            app.sponsor_tracker = None;
            app.watch_tracker = None;
            app.player.stop_playback();
            app.status_text = "Playback stopped".into();
        }
        Command::Next => play_queue_next(app, tx),
        Command::Prev => {
            let mut history = std::mem::take(&mut app.playback_history);
            if let Some(video) = history.pop() {
                start_playback(app, video, tx);
            } else {
                app.status_text = "No previous playback in this session".into();
            }
            app.playback_history = history;
        }
        Command::Seek(value, relative) => {
            send_player_command(app, IpcCommand::Seek(value, relative))
        }
        Command::Speed(value) => set_channel_speed(app, value),
        Command::Subtitles(action) => {
            app.player.poll_updates();
            if action != "toggle" {
                app.cancel_caption_request();
                app.pending_subtitle = None;
            }
            if action == "toggle" {
                toggle_subtitles(app, tx);
            } else if subtitle_ready(app, &action) {
                apply_subtitle_action(app, &action);
            } else if let Some(id) = app
                .player
                .current_video_id()
                .filter(|_| app.player.has_session())
            {
                app.pending_subtitle = Some((
                    id.to_owned(),
                    action,
                    std::time::Instant::now() + std::time::Duration::from_secs(3),
                ));
                app.status_text = "Waiting for subtitle metadata…".into();
            } else {
                app.status_text = "Play a video first".into();
            }
        }
        Command::Chat(action) => {
            if action == "live" {
                toggle_live_chat(app, tx);
                return;
            }
            if action == "off" {
                stop_live_chat(app);
                app.status_text = "Live chat off".into();
                player_osd(app, &app.status_text);
                return;
            }
            if app.private_session {
                app.status_text = "Chat replay is disabled in private browsing".into();
            } else if app.config.chat.mode != "script" || !app.player.has_session() {
                app.status_text = "Start playback with chat script enabled first".into();
            } else if !app.config.playback.use_user_mpv_config
                && !yute::config::config_dir()
                    .join("mpv/scripts/youtube-chat.lua")
                    .is_file()
            {
                app.status_text = "Chat script not installed; see yute setup-mpv".into();
            } else {
                let binding = match action.as_str() {
                    "load" => "youtube_chat/load-chat",
                    "hide" => "youtube_chat/chat-hidden",
                    "unload" => "youtube_chat/unload-chat",
                    _ => return,
                };
                app.player.send_command(IpcCommand::ChatBinding(binding));
                app.status_text = format!("Chat replay: {action} requested in MPV");
            }
        }
        Command::SponsorBlock(enabled) => {
            if app.private_session {
                app.status_text = "SponsorBlock is disabled in private browsing".into();
                return;
            }
            app.sponsor_enabled = enabled;
            request_sponsor_segments(app, tx.clone());
            app.status_text = if enabled {
                "SponsorBlock on (sponsors only, session)"
            } else {
                "SponsorBlock off"
            }
            .into();
        }
        Command::Sleep(minutes) => {
            app.sleep_deadline =
                minutes.map(|m| std::time::Instant::now() + Duration::from_secs(u64::from(m) * 60));
            app.status_text = match minutes {
                Some(m) => format!("Sleep timer: stop in {m} minutes"),
                None => "Sleep timer cancelled".into(),
            };
        }
        Command::QueueRepeat(enabled) => {
            app.player.queue.set_repeat(enabled);
            sync_queue_view(app);
            app.status_text = if enabled {
                "Queue repeat on"
            } else {
                "Queue repeat off"
            }
            .into();
        }
        Command::QueueShuffle => match app.player.queue.shuffle() {
            Ok(()) => {
                sync_queue_view(app);
                app.status_text = "Queue shuffled".into();
            }
            Err(_) => app.status_text = "Could not shuffle queue".into(),
        },
        Command::Repeat(enabled) => {
            if !app.player.is_alive() || !app.player.status.file_loaded {
                app.status_text = "Play a video first".into();
                return;
            }
            app.player.send_command(IpcCommand::SetProperty(
                "loop-file",
                serde_json::json!(if enabled { "inf" } else { "no" }),
            ));
            app.status_text = if enabled {
                "Repeat current video on"
            } else {
                "Repeat off"
            }
            .into();
        }
        Command::AbLoop(range) => {
            if !app.player.is_alive() || !app.player.status.file_loaded {
                app.status_text = "Play a video first".into();
                return;
            }
            if let Some((start, end)) = range {
                let duration = app.player.status.duration;
                if !duration.is_finite() || duration <= 0.0 || end > duration {
                    app.status_text =
                        "A–B loop requires a known duration and endpoints within it".into();
                    return;
                }
                app.player.send_command(IpcCommand::SetProperty(
                    "ab-loop-b",
                    serde_json::json!("no"),
                ));
                app.player.send_command(IpcCommand::SetProperty(
                    "ab-loop-a",
                    serde_json::json!(start),
                ));
                app.player
                    .send_command(IpcCommand::SetProperty("ab-loop-b", serde_json::json!(end)));
                app.player.send_command(IpcCommand::Seek(start, false));
                app.status_text = format!("A–B loop {start:.1}s → {end:.1}s");
            } else {
                for name in ["ab-loop-a", "ab-loop-b"] {
                    app.player
                        .send_command(IpcCommand::SetProperty(name, serde_json::json!("no")));
                }
                app.status_text = "A–B loop off".into();
            }
        }
        Command::AudioOnly(enabled) => {
            app.config.playback.audio_only = enabled;
            if app.config.save().is_err() {
                app.status_text = "Could not save audio-only preference".into();
                return;
            }
            app.status_text = if enabled && !app.config.playback.audio_only_enabled() {
                "Audio-only saved; use auto or mpv and non-manual quality to activate"
            } else if enabled {
                "Audio-only on for the next video"
            } else {
                "Video playback restored for the next video"
            }
            .into();
        }
        Command::Radio(action) => {
            if action == "off" {
                app.radio_enabled = false;
                app.radio_recent.clear();
                app.status_text = "Radio off; queued videos preserved".into();
            } else {
                app.radio_enabled = action == "on";
                let count = append_radio_batch(app);
                app.status_text = if count == 0 {
                    "Radio: no fresh related videos available".into()
                } else {
                    format!("Radio · queued {count} related videos")
                };
            }
        }
        Command::Chapter(action) => jump_chapter(app, &action),
        Command::LocalCollection(kind, args) => {
            if let Err(error) = local_collection_command(app, &kind, &args, tx) {
                app.status_text = format!("Collections: {error}");
            }
        }
        Command::Transcript(query) => {
            if let Some(task) = app.transcript_task.take() {
                task.abort();
            }
            app.transcript_request = app.transcript_request.wrapping_add(1);
            let Some(id) = app.player.current_video_id().map(str::to_owned) else {
                app.status_text = "Play a video first".into();
                return;
            };
            if std::path::Path::new(&id).is_absolute() {
                show_transcript_result(
                    app,
                    yute::transcript::search_sidecar(std::path::Path::new(&id), &query),
                );
            } else if app.private_session {
                app.status_text = "Remote transcript requests are disabled in private mode".into();
            } else {
                let request = app.transcript_request;
                let namespace = app.account_store.cache_namespace();
                let task = tokio::spawn(async move {
                    let rows = yute_core::transcript::public_english_caption(&id)
                        .await
                        .map(|text| yute::transcript::search_text(&text, &query));
                    let _ = tx
                        .send(AppEvent::TranscriptLoaded(request, namespace, id, rows))
                        .await;
                });
                app.transcript_task = Some(task.abort_handle());
                app.status_text = "Fetching public English captions…".into();
            }
        }
        Command::DeArrow => {
            if app.dearrow_pending {
                app.status_text = "DeArrow request already pending".into();
                return;
            }
            let video = if app.screen == Screen::Watch {
                app.player.current_video.clone()
            } else {
                app.selected_card().and_then(|card| match card {
                    Card::Video(video) => Some(video.clone()),
                    _ => None,
                })
            };
            let Some(video) = video else {
                app.status_text = "Select a YouTube video".into();
                return;
            };
            if video.id.len() != 11
                || !video
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                app.status_text = "DeArrow supports YouTube videos only".into();
                return;
            }
            app.dearrow_pending = true;
            app.status_text = "Looking up community branding…".into();
            let generation = app.feed_generation;
            tokio::spawn(async move {
                let result = yute_core::media::dearrow::lookup(&video.id).await;
                let _ = tx
                    .send(AppEvent::BrandingLoaded(generation, video.id, result))
                    .await;
            });
        }
        Command::Volume(value, true) => send_player_command(app, IpcCommand::AdjustVolume(value)),
        Command::Volume(value, false) => send_player_command(app, IpcCommand::SetVolume(value)),
        Command::Mute => send_player_command(app, IpcCommand::ToggleMute),
        Command::QueueAdd(front) => match app.selected_card().map(yute::actions::activation) {
            Some(yute::actions::OpenAction::Play(video)) => {
                if front {
                    app.player.queue.push_front(video);
                } else {
                    app.player.queue.push_back(video);
                }
                sync_queue_view(app);
                app.status_text = if front {
                    "Queued next"
                } else {
                    "Added to queue"
                }
                .into();
            }
            _ => app.status_text = "Select a playable video to queue it".into(),
        },
        Command::QueueRemove => {
            if app.screen != Screen::Queue {
                app.status_text = "Open :queue and select an entry to remove".into();
            } else if let Some(card) = app.selected_card() {
                let index = app.items.iter().position(|item| std::ptr::eq(item, card));
                if let Some(index) = index {
                    app.player.queue.remove(index);
                    sync_queue_view(app);
                    app.status_text = "Removed from queue".into();
                }
            }
        }
        Command::QueueClear => {
            app.player.queue.clear();
            sync_queue_view(app);
            app.status_text = "Queue cleared".into();
        }
        Command::Login => trigger_oauth_device_flow(app, tx),
        Command::Logout => {
            if app.active_account_index == 0 {
                app.status_text = "Anonymous has no saved credentials".into();
            } else {
                app.pending_remove = Some(app.active_account_index);
                app.confirming_logout = true;
            }
        }
        Command::Account(args) => match args.trim() {
            "" | "switch" => {
                app.accounts_cursor = app.active_account_index;
                app.account_picker = true;
            }
            "add" => trigger_oauth_device_flow(app, tx),
            "whoami" => {
                app.command_help = Some(format!(
                    "{}\n{}\n{}",
                    app.account_name,
                    app.account_handle,
                    if authenticated(app) {
                        "Signed in"
                    } else {
                        "Anonymous"
                    }
                ))
            }
            input if input.starts_with("remove ") => match app
                .account_store
                .resolve(input.trim_start_matches("remove ").trim())
            {
                Ok(index) if index > 0 => {
                    app.pending_remove = Some(index);
                    app.confirming_logout = true;
                }
                _ => app.status_text = "Choose a saved account to remove".into(),
            },
            input => match app.account_store.resolve(input) {
                Ok(index) => activate_account(app, index, tx),
                Err(_) => app.status_text = "Account not found or prefix is ambiguous".into(),
            },
        },
        Command::Subscribe(value) => {
            if !authenticated(app) {
                app.status_text = "Login required for subscriptions — use :login".into();
                return;
            }
            let channel = if app.screen == Screen::Watch
                && app.watch_pane != yute::app::WatchPane::Suggestions
            {
                app.watch_data
                    .as_ref()
                    .and_then(|w| yute::actions::channel_of(&Card::Video(w.video.clone())))
            } else if let Some(yute::app::DetailRoute::Channel(route)) = &app.detail_route {
                Some(route.channel.clone())
            } else {
                app.selected_card().and_then(yute::actions::channel_of)
            };
            if let Some(channel) = channel {
                perform_mutation(
                    app,
                    yute::actions::AccountMutation::Subscribe {
                        channel_id: channel.id,
                        subscribed: value,
                    },
                    tx,
                );
            } else {
                app.status_text = "Channel ID unavailable — open a channel result first".into();
            }
        }
        Command::Like(value) => {
            if !authenticated(app) {
                app.status_text = "Login required for ratings — use :login".into();
                return;
            }
            let video = if app.screen == Screen::Watch {
                app.player.current_video.clone()
            } else {
                match app.selected_card() {
                    Some(Card::Video(v)) => Some(v.clone()),
                    _ => None,
                }
            };
            if let Some(video) = video.filter(|v| !v.id.starts_with('/') && !v.id.starts_with('.'))
            {
                perform_mutation(
                    app,
                    yute::actions::AccountMutation::Like {
                        video_id: video.id,
                        liked: value,
                    },
                    tx,
                );
            } else {
                app.status_text = "Select a YouTube video to rate it".into();
            }
        }
        Command::Open(channel) => {
            let selected = if app.screen == Screen::Watch
                && app.watch_pane != yute::app::WatchPane::Suggestions
            {
                app.player.current_video.clone().map(Card::Video)
            } else {
                app.selected_card().cloned()
            };
            let card = if channel {
                selected
                    .as_ref()
                    .and_then(yute::actions::channel_of)
                    .map(Card::Channel)
            } else {
                selected
            };
            if let Some(card) = card {
                open_system_url(yute::actions::url(&card), tx);
            } else {
                app.status_text = "No matching selected entity to open".into();
            }
        }
        Command::Copy(target) => {
            let selected = if app.screen == Screen::Watch
                && app.watch_pane != yute::app::WatchPane::Suggestions
            {
                app.player.current_video.clone().map(Card::Video)
            } else {
                app.selected_card().cloned()
            };
            let Some(card) = selected.as_ref() else {
                app.status_text = "Select an item to copy".into();
                return;
            };
            let text = match target {
                CopyTarget::Url => yute::actions::url(card),
                CopyTarget::Title => card.title().to_string(),
                CopyTarget::Channel => match card {
                    Card::Video(v) => v.channel.clone(),
                    Card::Playlist(p) => p.channel.clone(),
                    Card::Channel(c) => c.title.clone(),
                },
            };
            copy_to_clipboard(text, tx);
        }
        Command::Refresh => refresh_current_feed(app, tx),
        Command::Keys => {
            app.help_scroll = 0;
            app.help_filter.clear();
            app.help_filtering = false;
            app.set_screen(Screen::Help);
        }
        Command::Shorts(show) => {
            let current = matches!(
                app.config.content.shorts,
                yute::config::ShortsVisibility::Show
            );
            let id = app.selected_card().map(|c| c.id().to_string());
            app.config.content.shorts = if show.unwrap_or(!current) {
                yute::config::ShortsVisibility::Show
            } else {
                yute::config::ShortsVisibility::Hide
            };
            app.selected_index = id
                .and_then(|id| app.filtered_cards().position(|c| c.id() == id))
                .unwrap_or(0);
            let _ = app.config.save();
            app.status_text = "Shorts visibility saved".into();
        }
        Command::Filter(query) => {
            if query.eq_ignore_ascii_case("members") {
                app.filter_kind = yute::app::FilterKind::Members;
                app.filter_text.clear();
                app.selected_index = 0;
                app.scroll_row = 0;
                app.status_text = "Filter: Members".into();
                return;
            }
            if let Some(kind) = yute::app::FilterKind::all()
                .iter()
                .find(|kind| kind.label().eq_ignore_ascii_case(&query))
            {
                set_content_filter(app, *kind, tx);
                return;
            } else {
                app.filter_text = query;
            }
            app.selected_index = 0;
            app.scroll_row = 0;
            app.status_text.clear();
        }
        Command::Graphics(mode) => {
            app.config.general.graphics = if mode == "off" { "none".into() } else { mode };
            app.thumbs
                .set_picker(yute::terminal::initial_picker(&app.config.general.graphics));
            if app.config.general.graphics == "auto" {
                yute::terminal::query();
            }
            if app.config.save().is_err() {
                app.status_text = "Could not save graphics preference".into();
            } else {
                app.status_text = "Graphics mode applied".into();
            }
        }

        Command::Sidebar(show) => {
            app.sidebar_expanded = show.unwrap_or(!app.sidebar_expanded);
            app.focus = if app.sidebar_expanded {
                Focus::Sidebar
            } else {
                Focus::Content
            };
            persist_sidebar_state(app);
        }
        Command::HistoryClear(target) => {
            match target.as_str() {
                "search" => app.search_history.clear(),
                "command" => app.command_history.clear(),
                "all" => {
                    app.search_history.clear();
                    app.command_history.clear();
                }
                _ => unreachable!(),
            }
            persist_histories(app);
            app.status_text = format!("Cleared {target} history");
        }
        Command::Help(topic) => match yute::commands::help(topic.as_deref()) {
            Ok(text) => app.command_help = Some(text),
            Err(error) => app.status_text = error,
        },
        Command::Quit(force) => {
            if force {
                app.checkpoint_playback(true);
                app.player.stop();
                app.should_quit = true;
            } else {
                request_quit(app);
            }
        }
    }
}

fn set_channel_speed(app: &mut App, speed: f64) {
    if !app.player.is_alive() {
        app.status_text = "MPV is not active".into();
        return;
    }
    let speed = speed.clamp(0.25, 4.0);
    if !speed.is_finite() {
        return;
    }
    app.player.send_command(IpcCommand::SetSpeed(speed));
    app.player.status.speed = speed;
    let id = app
        .player
        .current_video
        .as_ref()
        .and_then(|video| video.channel_id.as_deref())
        .or_else(|| {
            app.watch_data
                .as_ref()
                .filter(|w| Some(w.video.id.as_str()) == app.player.current_video_id())
                .and_then(|w| w.video.channel_id.as_deref())
        });
    let changed = app.config.playback.remember_speed(id, speed);
    app.status_text = if changed && app.config.save().is_err() {
        "Speed changed; could not save channel preference".into()
    } else {
        format!("Playback speed {speed:.2}×")
    };
}
fn adjust_channel_speed(app: &mut App, delta: f64) {
    let speed = if app.player.status.speed.is_finite() && app.player.status.speed > 0.0 {
        app.player.status.speed
    } else {
        1.0
    };
    set_channel_speed(app, speed + delta);
}
fn preferred_subtitle<'a>(
    tracks: &'a [yute_core::player::ipc::SubtitleTrack],
    language: &str,
) -> Option<&'a yute_core::player::ipc::SubtitleTrack> {
    let language = if language == "auto" { "en" } else { language };
    tracks
        .iter()
        .find(|t| t.language.eq_ignore_ascii_case(language))
        .or_else(|| {
            tracks.iter().find(|t| {
                t.language
                    .split(['-', '_'])
                    .next()
                    .is_some_and(|l| l.eq_ignore_ascii_case(language))
                    || (language == "en" && t.language == "eng")
            })
        })
}

fn select_subtitle(app: &mut App, id: u64) {
    app.player
        .send_command(IpcCommand::SetProperty("sid", serde_json::json!(id)));
    app.player.send_command(IpcCommand::SetProperty(
        "sub-visibility",
        serde_json::json!(true),
    ));
    app.status_text = "Subtitles on".into();
}

fn toggle_subtitles(app: &mut App, tx: Sender<AppEvent>) {
    app.player.poll_updates();
    if app
        .pending_subtitle
        .take()
        .is_some_and(|(_, action, _)| action == "toggle")
    {
        app.status_text = "Subtitles off".into();
        return;
    }
    if app.caption_task.is_some() || app.player.status.subtitle_tracks.iter().any(|t| t.selected) {
        app.cancel_caption_request();
        app.player
            .send_command(IpcCommand::SetProperty("sid", serde_json::json!("no")));
        app.status_text = "Subtitles off".into();
        return;
    }
    if !app.player.status_matches_video() || !app.player.status.file_loaded {
        if let Some(id) = app
            .player
            .current_video_id()
            .filter(|_| app.player.has_session())
        {
            app.pending_subtitle = Some((
                id.to_owned(),
                "toggle".into(),
                std::time::Instant::now() + std::time::Duration::from_secs(10),
            ));
            app.status_text = "Subtitles will load with video".into();
        } else {
            app.status_text = "Play a video first".into();
        }
        return;
    }
    if let Some(track) = preferred_subtitle(
        &app.player.status.subtitle_tracks,
        &app.config.playback.subtitle_language,
    ) {
        select_subtitle(app, track.id);
        return;
    }
    let Some(id) = app.player.current_video_id().map(str::to_owned) else {
        return;
    };
    if app.private_session || yute_core::player::diagnostics::video_id(&id).is_err() {
        if let Some(track) = app.player.status.subtitle_tracks.first() {
            select_subtitle(app, track.id);
        } else {
            app.status_text = "No available subtitles".into();
        }
        return;
    }
    app.cancel_caption_request();
    let generation = app.caption_generation;
    app.status_text = "Loading English captions…".into();
    let task = tokio::spawn(async move {
        let result = yute_core::transcript::public_english_caption(&id).await;
        let _ = tx
            .send(AppEvent::CaptionReady(generation, id, result))
            .await;
    });
    app.caption_task = Some(task.abort_handle());
}

fn player_osd(app: &App, text: &str) {
    if app.player.is_alive() {
        app.player
            .send_command(IpcCommand::ShowText(text.replace('$', "$$"), 2000));
    }
}
fn stop_live_chat(app: &mut App) {
    if app.player_controls.stop_chat() {
        app.player.send_command(IpcCommand::LiveChatOverlay(None));
    }
}
fn chat_matches(app: &App, serial: u64, id: &str) -> bool {
    !app.private_session
        && app.player.is_alive()
        && app.player.current_video_id() == Some(id)
        && app
            .player_controls
            .chat
            .as_ref()
            .is_some_and(|c| c.serial == serial && c.id == id)
}
fn toggle_live_chat(app: &mut App, tx: Sender<AppEvent>) {
    if app.player_controls.chat.is_some() {
        stop_live_chat(app);
        app.status_text = "Live chat off".into();
        player_osd(app, &app.status_text);
        return;
    }
    if app.private_session || !app.player.is_alive() {
        app.status_text = "Live chat unavailable".into();
        player_osd(app, &app.status_text);
        return;
    }
    let Some(video) = app
        .player
        .current_video
        .clone()
        .filter(|v| yute_core::player::diagnostics::video_id(&v.id).is_ok())
    else {
        app.status_text = "Live chat requires a YouTube livestream".into();
        player_osd(app, &app.status_text);
        return;
    };
    let metadata = app
        .watch_data
        .as_ref()
        .filter(|d| d.video.id == video.id)
        .cloned();
    app.player_controls.chat_serial = app.player_controls.chat_serial.wrapping_add(1);
    let serial = app.player_controls.chat_serial;
    let id = video.id.clone();
    let backend = Arc::clone(&app.backend);
    let task = tokio::spawn(yute::player_controls::live_chat(
        backend, video, metadata, serial, tx,
    ));
    app.player_controls.chat = Some(yute::player_controls::ChatSession {
        id,
        serial,
        task: task.abort_handle(),
    });
    app.status_text = "Loading live chat…".into();
    player_osd(app, &app.status_text);
}
fn handle_player_control(app: &mut App, tx: Sender<AppEvent>) -> bool {
    use yute_core::player::ipc::PlayerControl;
    if app.player_controls.chat.as_ref().is_some_and(|c| {
        !app.player.is_alive()
            || app.private_session
            || app.player.status.eof_reached
            || app.player.current_video_id() != Some(c.id.as_str())
    }) {
        stop_live_chat(app);
    }
    let Some((seq, control, source)) = app.player.status.player_control.clone() else {
        return false;
    };
    if app.player_controls.last_seq == seq {
        return false;
    }
    app.player_controls.last_seq = seq;
    if !app.player.status_matches_video()
        || app.player.status.loaded_source.as_deref() != Some(source.as_str())
    {
        return false;
    }
    let Some(video) = app.player.current_video.clone() else {
        return false;
    };
    let id = video.id.clone();
    match control {
        PlayerControl::Help => {
            app.player.send_command(IpcCommand::ShowText(
                "+/-  Like/dislike     w/W  Watch Later\ns  Playlist     S  Subscribe     a  Queue\nc  Captions     H  Live chat     B  Bookmark\nAlt+q  Quality     Ctrl+s  Screenshot\nAlt+Right (hold)  2x     Ctrl+Shift+s  Copy frame\nj/k  Next/previous Short (Shorts only)".into(),6000));
            return true;
        }
        PlayerControl::Chat => {
            toggle_live_chat(app, tx);
            return true;
        }
        PlayerControl::Queue => {
            if app.private_session {
                app.status_text = "Queue unavailable in private mode".into();
            } else {
                app.player.queue.push_back(video);
                sync_queue_view(app);
                app.status_text = "Added to queue".into();
            }
        }
        PlayerControl::Bookmark => {
            let identity = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(24)
                .collect::<String>();
            let name = format!(
                "mpv-{identity}-{}",
                app.player.status.time_pos.max(0.0) as u64
            );
            if let Err(error) =
                local_collection_command(app, "bookmark", &format!("add {name}"), tx)
            {
                app.status_text = format!("Bookmark: {error}");
            }
        }
        PlayerControl::Quality => {
            if yute_core::player::diagnostics::video_id(&id).is_err() {
                app.status_text = "Quality selection requires YouTube playback".into();
            } else {
                let qualities = ["480p", "720p", "1080p", "1440p", "2160p", "best"];
                let i = qualities
                    .iter()
                    .position(|q| *q == app.config.playback.max_resolution)
                    .unwrap_or(2);
                let quality = qualities[(i + 1) % qualities.len()].to_owned();
                dispatch_command(app, yute::commands::Command::Quality(Some(quality)), tx);
            }
        }
        PlayerControl::Playlist => {
            if !app.is_authenticated()
                || app.private_session
                || yute_core::player::diagnostics::video_id(&id).is_err()
            {
                app.status_text = "Sign in to save YouTube videos".into();
            } else if app.action_menu.is_some() {
                app.status_text = "Finish the open menu in Yute".into();
            } else {
                open_card_menu(app, Card::Video(video));
                handle_item_menu(
                    app,
                    crossterm::event::KeyEvent::new(
                        KeyCode::Char('s'),
                        crossterm::event::KeyModifiers::NONE,
                    ),
                    tx,
                );
                app.status_text = "Choose a playlist in Yute".into();
            }
        }
        PlayerControl::Like
        | PlayerControl::Dislike
        | PlayerControl::Save
        | PlayerControl::Remove
        | PlayerControl::Subscribe => {
            if !app.is_authenticated()
                || app.private_session
                || yute_core::player::diagnostics::video_id(&id).is_err()
            {
                app.status_text = "Sign in to use YouTube account actions".into();
            } else if app.watch_later_pending.contains(&id)
                || !app.player_controls.pending.insert(id.clone())
            {
                app.status_text = "Account update already pending".into();
            } else {
                let backend = Arc::clone(&app.backend);
                let scope = Arc::clone(&app.auth_generation);
                let generation = scope.load(std::sync::atomic::Ordering::SeqCst);
                app.status_text = "Updating YouTube…".into();
                tokio::spawn(async move {
                    let result = yute::player_controls::account_action(
                        backend.as_ref(),
                        scope.as_ref(),
                        generation,
                        &id,
                        control,
                    )
                    .await;
                    let _ = tx
                        .send(AppEvent::PlayerAccountDone(generation, id, result))
                        .await;
                });
            }
        }
    }
    player_osd(app, &app.status_text);
    true
}

fn handle_subtitle_control(app: &mut App, tx: Sender<AppEvent>) -> bool {
    let seq = app.player.status.subtitle_toggle_count;
    if seq == app.last_subtitle_control {
        return false;
    }
    app.last_subtitle_control = seq;
    if seq == 0 {
        return false;
    }
    toggle_subtitles(app, tx);
    player_osd(app, &app.status_text);
    true
}

fn subtitle_ready(app: &App, action: &str) -> bool {
    app.player.status_matches_video()
        && app.player.status.file_loaded
        && (matches!(action, "off" | "toggle") || !app.player.status.subtitle_tracks.is_empty())
}

fn reconcile_subtitle_request(app: &mut App, tx: Sender<AppEvent>) -> bool {
    let Some((id, action, deadline)) = app.pending_subtitle.take() else {
        return false;
    };
    if app.player.current_video_id() != Some(id.as_str())
        || !app.player.has_session()
        || app.player.status.playback_error.is_some()
        || app.player.status.stall_error
    {
        return true;
    }
    if subtitle_ready(app, &action) {
        if action == "toggle" {
            toggle_subtitles(app, tx);
        } else {
            apply_subtitle_action(app, &action);
        }
        return true;
    }
    if std::time::Instant::now() >= deadline {
        app.status_text = "Subtitle metadata unavailable; retry :subtitles list".into();
        return true;
    }
    app.pending_subtitle = Some((id, action, deadline));
    false
}

fn apply_subtitle_action(app: &mut App, action: &str) {
    let tracks = &app.player.status.subtitle_tracks;
    match action {
        "list" => {
            if tracks.is_empty() {
                app.status_text = "No loaded subtitle tracks".into();
            } else {
                app.command_help = Some(format!(
                    "Subtitle tracks\n\n{}\n\n:subtitles <track-id> · :subtitles off",
                    tracks
                        .iter()
                        .map(|t| format!(
                            "{}  {}  {} {}",
                            t.id,
                            t.language,
                            t.title,
                            if t.selected { "(selected)" } else { "" }
                        ))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
        }
        "off" => {
            app.player
                .send_command(IpcCommand::SetProperty("sid", serde_json::json!("no")));
            app.status_text = "Subtitles off".into();
        }
        value => {
            let chosen = if value == "next" {
                tracks
                    .iter()
                    .position(|t| t.selected)
                    .and_then(|i| tracks.get(i + 1))
                    .or_else(|| tracks.first())
            } else {
                value
                    .parse::<u64>()
                    .ok()
                    .and_then(|id| tracks.iter().find(|t| t.id == id))
            };
            if let Some(track) = chosen {
                let id = track.id;
                select_subtitle(app, id);
                app.status_text = format!("Subtitle track {}", id);
            } else {
                app.status_text = "Subtitle track unavailable".into();
            }
        }
    }
}

fn show_transcript_result(app: &mut App, result: anyhow::Result<Vec<String>>) {
    match result {
        Ok(rows) if !rows.is_empty() => {
            app.command_help = Some(format!(
                "Transcript matches (up to 10)\n\n{}\n\n:seek <timestamp>",
                rows.join("\n")
            ))
        }
        Ok(_) => app.status_text = "No transcript matches".into(),
        Err(error) => app.status_text = format!("Transcript: {error}"),
    }
}

fn show_local_cards(app: &mut App, title: String, bookmarks: bool, items: Vec<Card>) {
    app.transition(Screen::Collections, true);
    app.detail_route = Some(yute::app::DetailRoute::LocalCollection { title, bookmarks });
    app.chips.clear();
    app.active_chip_index = 0;
    app.items = items;
    app.focus = Focus::Content;
    app.status_text = format!("{} collection items", app.items.len());
}

fn fetch_group_feed(
    app: &mut App,
    name: &str,
    channels: &[yute::backend::models::ChannelCard],
    tx: Sender<AppEvent>,
) {
    let title = format!("Group feed: {name}");
    show_local_cards(app, title, false, Vec::new());
    let backend = Arc::clone(&app.backend);
    let generation = app.begin_feed_request();
    // Bound both requests and memory; first page per channel, no background polling.
    let ids = channels
        .iter()
        .take(8)
        .map(|c| c.id.clone())
        .collect::<Vec<_>>();
    tokio::spawn(async move {
        let mut pages = Vec::new();
        for id in ids {
            if let Ok(Ok(page)) = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                backend.channel(&id, yute::backend::models::ChannelTab::Videos),
            )
            .await
            {
                pages.push(
                    page.items
                        .into_iter()
                        .filter(|c| matches!(c, Card::Video(_)))
                        .take(16)
                        .collect::<std::collections::VecDeque<_>>(),
                );
            }
        }
        let result = if pages.is_empty() {
            Err(anyhow::anyhow!("No group channels could be loaded"))
        } else {
            let mut items = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for _ in 0..16 {
                for page in &mut pages {
                    if let Some(card) = page.pop_front() {
                        if seen.insert(card.id().to_owned()) {
                            items.push(card);
                        }
                    }
                }
            }
            Ok(yute::backend::models::FeedPage {
                chips: Vec::new(),
                items,
                continuation: None,
            })
        };
        let _ = tx.send(AppEvent::FeedLoaded(generation, result)).await;
    });
}

fn local_collection_command(
    app: &mut App,
    kind: &str,
    args: &str,
    tx: Sender<AppEvent>,
) -> anyhow::Result<()> {
    use anyhow::{ensure, Context};
    use yute_core::collections::Collections;
    ensure!(
        !app.private_session,
        "Local collections are disabled in private mode"
    );
    let path = Collections::path(&app.account_store.cache_namespace())?;
    let _guard = yute_core::state_lock::acquire(&path)?;
    let mut state = Collections::load(&path)?;
    let args: Vec<_> = args.split_whitespace().collect();
    let clean = |s: &str| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(90)
            .collect::<String>()
    };
    let show = |app: &mut App, title: &str, rows: Vec<String>| {
        let content = if rows.is_empty() {
            "Empty".into()
        } else {
            rows.join("\n")
        };
        app.command_help = Some(format!("{title}\n\n{content}"));
    };
    let index = |s: &str| {
        s.parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .context("Expected a positive item number")
    };
    let selected_video = || -> Option<VideoCard> {
        if app.screen == Screen::Watch {
            app.player.current_video.clone()
        } else if let Some(Card::Video(v)) = app.selected_card() {
            Some(v.clone())
        } else {
            None
        }
    };
    match (kind, args.as_slice()) {
        ("playlist", ["browse", name]) => {
            let items = state
                .playlists
                .get(*name)
                .context("Playlist not found")?
                .iter()
                .cloned()
                .map(Card::Video)
                .collect();
            show_local_cards(app, format!("Local playlist: {name}"), false, items);
        }
        ("bookmark", ["browse"]) => {
            let items = state
                .bookmarks
                .values()
                .map(|b| {
                    let mut video = b.video.clone();
                    video.resume_time_sec = Some(b.seconds);
                    Card::Video(video)
                })
                .collect();
            show_local_cards(app, "Bookmarks".into(), true, items);
        }
        ("group", ["browse", name]) => {
            let items = state
                .groups
                .get(*name)
                .context("Group not found")?
                .iter()
                .cloned()
                .map(Card::Channel)
                .collect();
            show_local_cards(app, format!("Channel group: {name}"), false, items);
        }
        ("group", ["feed", name]) => {
            let channels = state.groups.get(*name).context("Group not found")?;
            fetch_group_feed(app, name, channels, tx);
        }

        ("playlist", [] | ["list"]) => show(
            app,
            "Local playlists",
            state
                .playlists
                .iter()
                .map(|(n, v)| format!("{n} ({})", v.len()))
                .collect(),
        ),
        ("playlist", ["add", name]) => {
            state.add_video(name, selected_video().context("Select a video first")?)?;
            state.save(&path)?;
            app.status_text = format!("Added to local playlist {name}");
        }
        ("playlist", ["show", name]) => {
            let videos = state.playlists.get(*name).context("Playlist not found")?;
            show(
                app,
                &format!("Playlist {name} (first 10)"),
                videos
                    .iter()
                    .take(10)
                    .enumerate()
                    .map(|(i, v)| format!("{}  {}", i + 1, clean(&v.title)))
                    .collect(),
            );
        }
        ("playlist", ["queue", name]) => {
            let videos = state.playlists.get(*name).context("Playlist not found")?;
            ensure!(
                videos.len() <= 512usize.saturating_sub(app.player.queue.len()),
                "Playlist does not fit in queue"
            );
            for video in videos {
                app.player.queue.push_back(video.clone());
            }
            sync_queue_view(app);
            app.checkpoint_playback(true);
            app.status_text = format!("Queued {} videos", videos.len());
        }
        ("playlist", ["remove", name, n]) => {
            state.remove_video(name, index(n)?)?;
            state.save(&path)?;
            app.status_text = "Removed playlist entry".into();
        }
        ("bookmark", [] | ["list"]) => show(
            app,
            "Bookmarks (first 10)",
            state
                .bookmarks
                .iter()
                .take(10)
                .map(|(n, b)| {
                    format!(
                        "{n}  {}:{:02}  {}",
                        b.seconds / 60,
                        b.seconds % 60,
                        clean(&b.video.title)
                    )
                })
                .collect(),
        ),
        ("bookmark", ["add", name]) => {
            ensure!(
                app.player.status_matches_video() && app.player.status.file_loaded,
                "Play a video first"
            );
            let pos = app.player.status.time_pos;
            ensure!(
                pos.is_finite() && (0.0..=100_000_000.0).contains(&pos),
                "Position unavailable"
            );
            let video = app
                .player
                .current_video
                .clone()
                .context("No current video")?;
            ensure!(
                video.live == yute::backend::models::LiveState::None,
                "Bookmarks require non-live media"
            );
            state.add_bookmark(name, video, pos.floor() as u64)?;
            state.save(&path)?;
            app.status_text = format!("Saved bookmark {name}");
        }
        ("bookmark", ["open", name]) => {
            let b = state.bookmarks.get(*name).context("Bookmark not found")?;
            if app.player.current_video_id() == Some(b.video.id.as_str())
                && app.player.status_matches_video()
                && app.player.is_alive()
            {
                app.player
                    .send_command(IpcCommand::Seek(b.seconds as f64, false));
                app.status_text = format!("Bookmark {name}: {}s", b.seconds);
            } else {
                match yute::actions::activation(&Card::Video(b.video.clone())) {
                    yute::actions::OpenAction::Play(video)
                        if video.membership()
                            != yute::backend::models::MembershipState::MembersOnly =>
                    {
                        ensure!(
                            try_start_playback_at(app, video, tx, Some(b.seconds)),
                            "Could not start bookmark"
                        );
                    }
                    _ => anyhow::bail!("Bookmark media cannot be opened directly"),
                }
            }
        }
        ("bookmark", ["remove", name]) => {
            state.remove_bookmark(name)?;
            state.save(&path)?;
            app.status_text = "Removed bookmark".into();
        }
        ("group", [] | ["list"]) => show(
            app,
            "Channel groups",
            state
                .groups
                .iter()
                .map(|(n, v)| format!("{n} ({})", v.len()))
                .collect(),
        ),
        ("group", ["add", name]) => {
            let channel = if let Some(Card::Channel(c)) = app.selected_card() {
                Some(c.clone())
            } else if let Some(yute::app::DetailRoute::Channel(route)) = &app.detail_route {
                Some(route.channel.clone())
            } else {
                None
            };
            state.add_channel(name, channel.context("Select or open a channel first")?)?;
            state.save(&path)?;
            app.status_text = format!("Added channel to {name}");
        }
        ("group", ["show", name]) => {
            let channels = state.groups.get(*name).context("Group not found")?;
            show(
                app,
                &format!("Group {name} (first 10)"),
                channels
                    .iter()
                    .take(10)
                    .enumerate()
                    .map(|(i, c)| format!("{}  {}", i + 1, clean(&c.title)))
                    .collect(),
            );
        }
        ("group", ["open", name, n]) => {
            let channel = state
                .groups
                .get(*name)
                .and_then(|v| index(n).ok().and_then(|i| v.get(i - 1)))
                .context("Channel number not found")?
                .clone();
            dispatch_open(app, yute::actions::activation(&Card::Channel(channel)), tx);
        }
        ("group", ["remove", name, n]) => {
            state.remove_channel(name, index(n)?)?;
            state.save(&path)?;
            app.status_text = "Removed group entry".into();
        }
        _ => anyhow::bail!("Use :help local-playlist, :help bookmark or :help group"),
    }
    Ok(())
}

fn jump_chapter(app: &mut App, action: &str) {
    if action == "list" || action.starts_with("find ") {
        let query = action
            .strip_prefix("find ")
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let Some(watch) = app
            .watch_data
            .as_ref()
            .filter(|w| Some(w.video.id.as_str()) == app.player.current_video_id())
        else {
            app.status_text = "No loaded YouTube chapter metadata".into();
            return;
        };
        let rows = watch
            .chapters
            .iter()
            .enumerate()
            .filter(|(_, (_, title))| title.to_lowercase().contains(&query))
            .take(10)
            .map(|(i, (time, title))| {
                format!(
                    "{}  {}:{:02}  {}",
                    i + 1,
                    time / 60,
                    time % 60,
                    title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(100)
                        .collect::<String>()
                )
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            app.status_text = "No chapter matches".into();
        } else {
            app.command_help = Some(format!(
                "Chapters (first 10 matches)\n\n{}\n\n:chapter <number>",
                rows.join("\n")
            ));
        }
        return;
    }
    if !app.player.is_alive() {
        app.status_text = "MPV is not active".into();
        return;
    }
    let position = app.player.status.time_pos;
    if let Some(watch) = app.watch_data.as_ref().filter(|w| {
        Some(w.video.id.as_str()) == app.player.current_video_id() && !w.chapters.is_empty()
    }) {
        let chapters = &watch.chapters;
        let current = chapters
            .iter()
            .rposition(|(time, _)| f64::from(*time) <= position);
        let target = match action {
            "next" => Some(current.map_or(0, |i| i + 1)),
            "prev" => current.map(|i| {
                if position - f64::from(chapters[i].0) > 3.0 {
                    i
                } else {
                    i.saturating_sub(1)
                }
            }),
            n => n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)),
        };
        if let Some((index, (time, title))) = target.and_then(|i| chapters.get(i).map(|c| (i, c))) {
            app.player
                .send_command(IpcCommand::Seek(f64::from(*time), false));
            app.watch_link_index = index;
            app.status_text = format!("Chapter {}: {}", index + 1, title);
            return;
        }
    } else {
        let current = app.player.status.chapter;
        let target = match action {
            "next" => current.checked_add(1).and_then(|i| u64::try_from(i).ok()),
            "prev" => u64::try_from(current.saturating_sub(1)).ok(),
            n => n.parse::<u64>().ok().and_then(|n| n.checked_sub(1)),
        };
        if let Some(i) = target.filter(|i| {
            app.player
                .status
                .chapter_count
                .is_some_and(|count| *i < count)
        }) {
            app.player
                .send_command(IpcCommand::SetProperty("chapter", serde_json::json!(i)));
            app.status_text = format!("Chapter {}", i + 1);
            return;
        }
    }
    app.status_text = "No chapter in that direction".into();
}

fn send_player_command(app: &mut App, command: IpcCommand) {
    if app.player.is_alive() {
        if let IpcCommand::Seek(seconds, relative) = &command {
            if let Some(tracker) = &mut app.sponsor_tracker {
                let target = if *relative {
                    app.player.status.time_pos + seconds
                } else {
                    *seconds
                };
                if target < app.player.status.time_pos {
                    tracker.on_manual_seek(target.max(0.0));
                }
            }
        }
        app.player.send_command(command);
    } else {
        app.status_text = "MPV is not active — select a video and use :play".into();
    }
}
fn authenticated(app: &App) -> bool {
    app.is_authenticated()
}

fn mutate_card(app: &mut App, card: Card, action: yute::actions::ItemAction, tx: Sender<AppEvent>) {
    use yute::actions::{AccountMutation, ItemAction};
    if !app.is_authenticated() {
        app.status_text = "Sign in with :account add".into();
        return;
    }
    let id = card.id().to_string();
    if app.player_controls.pending.contains(&id) {
        app.status_text = "Account update already pending".into();
        return;
    }
    let rating = app
        .ratings
        .get(&id)
        .copied()
        .or_else(|| {
            app.watch_data
                .as_ref()
                .filter(|w| w.video.id == id)
                .and_then(|w| {
                    if w.is_liked == Some(true) {
                        Some(1)
                    } else if w.is_disliked == Some(true) {
                        Some(-1)
                    } else {
                        None
                    }
                })
        })
        .unwrap_or(if app.screen == Screen::Liked { 1 } else { 0 });
    let mutation = match action {
        ItemAction::Like => AccountMutation::Like {
            liked: rating != 1,
            video_id: id,
        },
        ItemAction::Dislike => {
            if rating == -1 {
                AccountMutation::ClearDislike { video_id: id }
            } else {
                AccountMutation::Dislike { video_id: id }
            }
        }
        ItemAction::WatchLater | ItemAction::RemoveWatchLater => {
            if matches!(card, Card::Video(_)) {
                update_watch_later(app, id, action == ItemAction::RemoveWatchLater, tx);
            }
            return;
        }
        ItemAction::RemoveHistory => AccountMutation::RemoveHistory { video_id: id },
        ItemAction::Subscribe => {
            let Some(channel) = yute::actions::channel_of(&card) else {
                return;
            };
            let Some(channel_id) =
                yute::backend::models::youtube_channel_id(&channel.id).map(str::to_owned)
            else {
                app.status_text =
                    "Subscription action unavailable for this subscriptions-tab endpoint".into();
                return;
            };
            let current = app.subscriptions.get(&channel_id).copied().unwrap_or(false);
            AccountMutation::Subscribe {
                channel_id,
                subscribed: !current,
            }
        }
        _ => return,
    };
    perform_mutation(app, mutation, tx);
}
/// Check membership on demand; never toggle from a possibly stale local cache.
fn watch_later_needs_update(present: bool, remove: bool) -> bool {
    present == remove
}

fn update_watch_later(app: &mut App, id: String, remove: bool, tx: Sender<AppEvent>) {
    use std::sync::atomic::Ordering;
    if app.player_controls.pending.contains(&id) || !app.watch_later_pending.insert(id.clone()) {
        app.status_text = "Watch Later update already pending".into();
        return;
    }
    let backend = Arc::clone(&app.backend);
    let scope = Arc::clone(&app.auth_generation);
    let generation = scope.load(Ordering::SeqCst);
    app.status_text = "Checking Watch Later…".into();
    tokio::spawn(async move {
        let result = async {
            let present = backend.playlist_membership("WL", &id).await?;
            anyhow::ensure!(
                scope.load(Ordering::SeqCst) == generation,
                "Account changed"
            );
            if !watch_later_needs_update(present, remove) {
                return Ok(false);
            }
            if remove {
                backend.remove_from_playlist("WL", &id).await?;
            } else {
                backend.save_to_playlist("WL", &id).await?;
            }
            Ok(true)
        }
        .await;
        let _ = tx
            .send(AppEvent::WatchLaterFinished(generation, id, remove, result))
            .await;
    });
}

fn perform_mutation(app: &mut App, mutation: yute::actions::AccountMutation, tx: Sender<AppEvent>) {
    let backend = Arc::clone(&app.backend);
    let generation = app.feed_generation;
    app.status_text = "Updating YouTube…".into();
    tokio::spawn(async move {
        use yute::actions::AccountMutation;
        let result = match &mutation {
            AccountMutation::ClearDislike { video_id } => backend.remove_dislike(video_id).await,
            AccountMutation::RemoveHistory { video_id } => {
                backend.remove_from_history(video_id).await
            }
            AccountMutation::Dislike { video_id } => {
                backend.dislike_video(video_id).await.and_then(|confirmed| {
                    if confirmed {
                        Ok(())
                    } else {
                        Err(anyhow::anyhow!("Dislike was not confirmed"))
                    }
                })
            }
            AccountMutation::Subscribe {
                channel_id,
                subscribed: true,
            } => backend.subscribe_channel(channel_id).await,
            AccountMutation::Subscribe {
                channel_id,
                subscribed: false,
            } => backend.unsubscribe_channel(channel_id).await,
            AccountMutation::Like {
                video_id,
                liked: true,
            } => backend.like_video(video_id).await.and_then(|confirmed| {
                if confirmed {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("Like was not confirmed"))
                }
            }),
            AccountMutation::Like {
                video_id,
                liked: false,
            } => backend.remove_rating(video_id).await,
        };
        let _ = tx
            .send(AppEvent::MutationFinished(generation, mutation, result))
            .await;
    });
}
fn copy_to_clipboard(text: String, tx: Sender<AppEvent>) {
    tokio::spawn(async move {
        let result =
            tokio::time::timeout(std::time::Duration::from_secs(1), write_clipboard(&text)).await;
        let message = if matches!(result, Ok(Ok(()))) {
            "Copied"
        } else {
            "Clipboard unavailable — install/use wl-copy on Wayland or xclip on X11"
        };
        let _ = tx.send(AppEvent::StatusMessage(message.into())).await;
    });
}

fn logout(app: &mut App) {
    let mut config = app.config.clone();
    config.backend.auth = "guest".into();
    if config.save().is_err() {
        app.status_text = "Could not save guest mode; session was not changed".into();
        return;
    }
    app.config = config;
    app.auth_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.reset_playback_scope();
    {
        let mut auth = app.auth.lock().unwrap();
        auth.access_token = None;
        auth.refresh_token = None;
        auth.token_expires_at = None;
        auth.cookies.clear();
        auth.cookie_header = None;
        auth.sapisid = None;
        auth.visitor_data = None;
        // Guest responses must not rewrite the retained encrypted login.
        auth.auth_file_path = None;
    }
    app.rebuild_backend();
    app.account_name = "Guest".into();
    app.account_handle.clear();
    app.account_initial = "G".into();
    app.nav_history.clear();
    app.nav_future.clear();
    app.items.clear();
    app.continuation_token = None;
    app.detail_route = None;
    app.screen = Screen::Home;
    app.filter_kind = yute::app::FilterKind::All;
    app.filter_text.clear();
    app.selected_index = 0;
    app.scroll_row = 0;
    app.feed_generation = app.feed_generation.wrapping_add(1);
    app.is_loading = false;
    app.is_loading_more = false;
    app.status_text =
        "Signed out locally; saved login remains encrypted. Use :login to reconnect".into();
}

// Cursor is a UTF-8 byte boundary; rendering converts it to terminal columns.
fn edit_input(app: &mut App, key: crossterm::event::KeyEvent) -> bool {
    use crossterm::event::KeyModifiers;
    let text = if app.focus == Focus::CommentInput {
        &mut app.comment_input
    } else if app.focus == Focus::CommandLine {
        &mut app.cmd_input
    } else {
        &mut app.search_input
    };
    let cursor = app.input_cursor.get_or_insert(text.len());
    *cursor = (*cursor).min(text.len());
    while !text.is_char_boundary(*cursor) {
        *cursor = cursor.saturating_sub(1);
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Home | KeyCode::Char('a') if key.code == KeyCode::Home || ctrl => *cursor = 0,
        KeyCode::End | KeyCode::Char('e') if key.code == KeyCode::End || ctrl => {
            *cursor = text.len()
        }
        KeyCode::Left => {
            *cursor = yute::ui::text::grapheme_indices(text.as_str())
                .map(|(i, _)| i)
                .take_while(|i| *i < *cursor)
                .last()
                .unwrap_or(0)
        }
        KeyCode::Right => {
            *cursor = yute::ui::text::grapheme_indices(text.as_str())
                .map(|(i, _)| i)
                .find(|i| *i > *cursor)
                .unwrap_or(text.len())
        }
        KeyCode::Backspace => {
            if *cursor > 0 {
                let start = yute::ui::text::grapheme_indices(text.as_str())
                    .map(|(i, _)| i)
                    .take_while(|i| *i < *cursor)
                    .last()
                    .unwrap_or(0);
                text.drain(start..*cursor);
                *cursor = start;
            }
        }
        KeyCode::Delete => {
            if *cursor < text.len() {
                let end = yute::ui::text::grapheme_indices(text.as_str())
                    .map(|(i, _)| i)
                    .find(|i| *i > *cursor)
                    .unwrap_or(text.len());
                text.drain(*cursor..end);
            }
        }
        KeyCode::Char('u') if ctrl => {
            text.clear();
            *cursor = 0;
        }
        KeyCode::Char('w') if ctrl => {
            let mut prefix = text[..*cursor].to_string();
            delete_word(&mut prefix);
            text.drain(prefix.len()..*cursor);
            *cursor = prefix.len();
        }
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            text.insert(*cursor, c);
            *cursor += c.len_utf8();
        }
        _ => {
            app.input_cursor = None;
            return false;
        }
    }
    app.completion_base = None;
    app.completion_index = 0;
    app.suggestion_index = None;
    true
}

fn delete_word(input: &mut String) {
    let end = input
        .trim_end()
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    input.truncate(end);
}

fn persist_histories(app: &App) {
    if app.private_session {
        return;
    }
    let _ = yute::commands::save_histories(
        &app.account_store.cache_namespace(),
        &app.search_history,
        &app.command_history,
        app.config.search.remember,
    );
}

fn feed_cache_key(app: &App, key: &str) -> String {
    let key = if key == "feed_home" {
        "feed_home_tv_default"
    } else if key == "feed_playlists" {
        "feed_playlists_aggregation_v2"
    } else {
        key
    };
    format!(
        "v3_{}_{}_{}",
        app.config.backend.auth,
        app.account_store.cache_namespace(),
        key
    )
}

async fn run_text_probe() -> anyhow::Result<()> {
    use std::io::IsTerminal;
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let (tx, _rx) = channel(32);
    let _keys = if tty {
        crossterm::terminal::enable_raw_mode()?;
        Some(yute::terminal_input::start(tx)?)
    } else {
        None
    };
    let p = yute::text_probe::run(false).await;
    yute::text_probe::restore();
    if tty {
        crossterm::terminal::disable_raw_mode()?;
    }
    println!("{}", serde_json::to_string_pretty(&p)?);
    for coverage in yute::text_probe::font_coverage().await {
        println!("{coverage}");
    }
    Ok(())
}
async fn run_doctor() -> anyhow::Result<()> {
    use yute_core::doctor::{display_text, Status};
    let config = Config::load_checked()?;
    use std::io::IsTerminal;
    let mut text_probe = None;
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        crossterm::terminal::enable_raw_mode()?;
        let (tx, mut rx) = channel(16);
        let _keys = yute::terminal_input::start(tx)?;
        yute::terminal::query();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(180);
        while let Ok(Some(AppEvent::TerminalReport(report))) =
            tokio::time::timeout_at(deadline, rx.recv()).await
        {
            yute::terminal::remember_report(report);
        }
        text_probe = Some(yute::text_probe::run(false).await);
        yute::terminal::stop_notifications();
        crossterm::terminal::disable_raw_mode()?;
    }
    println!(
        "Text: {}",
        text_probe
            .map(|p| p.summary())
            .unwrap_or_else(|| "CPR unavailable (not a terminal)".into())
    );
    for coverage in yute::text_probe::font_coverage().await {
        println!("{coverage}");
    }
    let theme = yute::theme::Theme::resolve(&config, yute::terminal::background_light())?;
    println!(
        "Theme: {} · background light={:?}",
        config.general.theme,
        yute::terminal::background_light()
    );
    for warning in theme.contrast_warnings() {
        println!("Warning · theme: {warning}");
    }
    let checks = yute_core::doctor::run(&config).await;
    let failed = checks.iter().any(|check| check.status == Status::Failure);
    for check in checks {
        println!("{:?} · {}: {}", check.status, check.name, check.detail);
    }
    println!(
        "Terminal: {} · program={}",
        display_text(&std::env::var("TERM").unwrap_or_else(|_| "unset".into())),
        display_text(&std::env::var("TERM_PROGRAM").unwrap_or_else(|_| "unset".into()))
    );
    println!(
        "Graphics: {:?} (configured={}; detection method: {})",
        yute::terminal::initial_picker(&config.general.graphics).protocol_type(),
        display_text(&config.general.graphics),
        yute::terminal::graphics_method(
            &config.general.graphics,
            &yute::terminal::report(),
            yute::terminal::multiplexed()
        )
    );
    match crossterm::terminal::window_size() {
        Ok(size) => println!(
            "Terminal dimensions: {}x{} cells, {}x{} pixels",
            size.columns, size.rows, size.width, size.height
        ),
        Err(_) => {
            println!("Warning · terminal dimensions unavailable (stdout may not be a terminal)")
        }
    }
    match yute::terminal::cell_size()
        .await
        .or(yute::terminal::report().cells)
    {
        Some((w, h)) => println!("Terminal cell dimensions: {w}x{h} pixels"),
        None => println!(
            "Warning · terminal cell dimensions unavailable; rendering uses cached/default hints"
        ),
    }
    if failed {
        anyhow::bail!("doctor found failures; see individual checks above");
    }
    Ok(())
}

#[cfg(test)]
mod feed_ui_tests {
    use super::*;
    use yute::backend::models::{FeedPage, LiveState};

    #[tokio::test]
    async fn shifted_jk_switch_content_tabs_without_leaking_from_text_modes() {
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        let mut keys = KeymapState::new();
        let (tx, _) = tokio::sync::mpsc::channel(16);
        for (ch, expected) in [
            ('j', yute::app::FilterKind::Videos),
            ('j', yute::app::FilterKind::Shorts),
            ('k', yute::app::FilterKind::Videos),
        ] {
            handle_key_event(
                &mut app,
                &mut keys,
                crossterm::event::KeyEvent::new(
                    KeyCode::Char(ch),
                    crossterm::event::KeyModifiers::SHIFT,
                ),
                tx.clone(),
            )
            .await;
            assert_eq!(app.filter_kind, expected);
        }
        app.focus = Focus::CommandLine;
        handle_key_event(
            &mut app,
            &mut keys,
            crossterm::event::KeyEvent::new(
                KeyCode::Char('j'),
                crossterm::event::KeyModifiers::SHIFT,
            ),
            tx,
        )
        .await;
        assert_eq!(app.cmd_input, "J");
        assert_eq!(app.filter_kind, yute::app::FilterKind::Videos);
    }

    #[tokio::test]
    async fn missing_counts_only_queue_visible_cards_twice_concurrently() {
        let (mut app, cards) = app_and_cards();
        app.screen = Screen::Home;
        app.items = cards;
        app.backend = Arc::new(yute::backend::BackendChain::new(vec![]));
        app.rendered_columns = 3;
        app.rendered_rows = 1;
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        maybe_load_card_metadata(&mut app, tx.clone());
        assert_eq!(app.metadata_pending.len(), 2);
        assert_eq!(app.metadata_slots.available_permits(), 0);
        maybe_load_card_metadata(&mut app, tx);
        assert_eq!(app.metadata_attempted.len(), 2);
        for _ in 0..2 {
            assert!(matches!(
                rx.recv().await,
                Some(AppEvent::CardMetadataLoaded(_, _, None))
            ));
        }
        assert!(!app.player.is_alive());
    }

    #[tokio::test]
    async fn missing_age_alone_queues_visible_metadata_lookup() {
        let (mut app, mut cards) = app_and_cards();
        app.screen = Screen::Home;
        for card in &mut cards {
            if let Card::Video(video) = card {
                video.views = Some("10K views".into());
                video.published = None;
            }
        }
        app.items = cards;
        app.backend = Arc::new(yute::backend::BackendChain::new(vec![]));
        app.rendered_columns = 2;
        app.rendered_rows = 1;
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        maybe_load_card_metadata(&mut app, tx);
        assert_eq!(app.metadata_pending.len(), 2);
        for _ in 0..2 {
            assert!(matches!(
                rx.recv().await,
                Some(AppEvent::CardMetadataLoaded(_, _, None))
            ));
        }
    }

    #[test]
    fn metadata_responses_preserve_selection_and_reject_stale_generations() {
        let (mut app, cards) = app_and_cards();
        app.screen = Screen::Home;
        app.items = cards;
        app.selected_index = 3;
        app.scroll_row = 1;
        let mut video = match &app.items[0] {
            Card::Video(v) => v.clone(),
            _ => unreachable!(),
        };
        video.views = Some("1234 views".into());
        let (tx, _) = tokio::sync::mpsc::channel(16);
        app.metadata_pending.insert("other-pending".into()); // Keep this fixture out of the real Home cache.
        let generation = app.feed_generation;
        handle_app_event(
            &mut app,
            AppEvent::CardMetadataLoaded(
                generation.wrapping_add(1),
                video.id.clone(),
                Some(video.clone()),
            ),
            tx.clone(),
        );
        assert!(matches!(&app.items[0],Card::Video(v) if v.views.is_none()));
        handle_app_event(
            &mut app,
            AppEvent::CardMetadataLoaded(generation, video.id.clone(), Some(video)),
            tx,
        );
        assert!(matches!(&app.items[0],Card::Video(v) if v.views.as_deref()==Some("1234 views")));
        assert_eq!(app.selected_index, 3);
        assert_eq!(app.scroll_row, 1);
        assert!(!app.player.is_alive());
    }

    #[tokio::test]
    async fn text_modes_consume_navigation_and_edit_unicode() {
        for focus in [Focus::CommandLine, Focus::SearchInput] {
            let (mut app, cards) = app_and_cards();
            app.items = cards;
            app.focus = focus;
            let mut keymap = KeymapState::new();
            let (tx, _) = tokio::sync::mpsc::channel(16);
            for ch in "qhistory/:?हिन्दी".chars() {
                handle_key_event(
                    &mut app,
                    &mut keymap,
                    crossterm::event::KeyEvent::new(
                        KeyCode::Char(ch),
                        crossterm::event::KeyModifiers::NONE,
                    ),
                    tx.clone(),
                )
                .await;
            }
            assert!(!app.should_quit);
            assert_eq!(app.screen, Screen::Search);
            assert_eq!(app.selected_index, 0);
            handle_key_event(
                &mut app,
                &mut keymap,
                crossterm::event::KeyEvent::new(
                    KeyCode::Char('a'),
                    crossterm::event::KeyModifiers::CONTROL,
                ),
                tx.clone(),
            )
            .await;
            handle_key_event(
                &mut app,
                &mut keymap,
                crossterm::event::KeyEvent::new(
                    KeyCode::Char('X'),
                    crossterm::event::KeyModifiers::NONE,
                ),
                tx.clone(),
            )
            .await;
            let text = if focus == Focus::CommandLine {
                &app.cmd_input
            } else {
                &app.search_input
            };
            assert!(text.starts_with('X'));
            assert!(text.contains("qhistory/:?"));
        }
    }

    #[test]
    fn five_search_pages_preserve_spelling_variants_and_server_order() {
        let (mut app, cards) = app_and_cards();
        let (tx, _) = channel(64);
        app.search_query = "koi mil gya song".into();
        app.items = vec![];
        app.feed_generation = 7;
        for page in 0..5 {
            let token = format!("page-{page}");
            app.continuation_token = Some(token.clone());
            let mut items = vec![];
            for i in 0..24 {
                let mut card = cards[0].clone();
                if let Card::Video(v) = &mut card {
                    v.id = format!("{page}-{i}");
                    v.title = if i % 2 == 0 {
                        "Koi Mil Gaya music video"
                    } else {
                        "Full Movie upload"
                    }
                    .into();
                }
                items.push(card);
            }
            let first = items[0].id().to_string();
            let account = app.account_handle.clone();
            handle_app_event(
                &mut app,
                AppEvent::FeedContinued(
                    7,
                    Screen::Search,
                    account,
                    token,
                    Ok(yute::backend::models::FeedPage {
                        items,
                        chips: vec![],
                        continuation: Some(format!("page-{}", page + 1)),
                    }),
                ),
                tx.clone(),
            );
            assert_eq!(app.items[page * 24].id(), first);
            assert!(app.continuation_token.is_some());
        }
        assert_eq!(app.items.len(), 120);
        assert!(!app.continuation_failed);
    }

    #[test]
    fn watch_focus_cycle_includes_video_comments_upnext_and_queue() {
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Watch;
        app.watch_pane = yute::app::WatchPane::Video;
        let (tx, _) = channel(8);
        for expected in [
            yute::app::WatchPane::Description,
            yute::app::WatchPane::Comments,
            yute::app::WatchPane::Suggestions,
            yute::app::WatchPane::Suggestions,
            yute::app::WatchPane::Video,
        ] {
            assert!(handle_watch_action(
                &mut app,
                Action::CycleFocusForward,
                1,
                tx.clone()
            ));
            assert_eq!(app.watch_pane, expected);
        }
        assert!(!app.watch_right_queue);
    }

    #[tokio::test]
    async fn sleep_deadline_expires_once_and_cancels_playback() {
        let (mut app, _) = app_and_cards();
        app.sleep_deadline = Some(std::time::Instant::now() + Duration::from_secs(60));
        assert!(!app.expire_sleep_timer());
        app.sleep_deadline = Some(std::time::Instant::now());
        assert!(app.expire_sleep_timer());
        assert!(app.sleep_deadline.is_none());
        assert!(app.status_text.contains("Sleep timer"));
        assert!(!app.expire_sleep_timer());
    }

    #[tokio::test]
    async fn queue_keeps_unplayable_head_without_rotating_repeat() {
        let (mut app, cards) = app_and_cards();
        let Card::Video(mut video) = cards[0].clone() else {
            panic!("video fixture")
        };
        video.live = LiveState::Upcoming;
        let id = video.id.clone();
        app.player.queue.push_back(video);
        let Card::Video(video) = cards[1].clone() else {
            panic!("video fixture")
        };
        app.player.queue.push_back(video);
        app.player.queue.set_repeat(true);
        let revision = app.player.queue.revision();
        let (tx, _) = channel(8);
        play_queue_next(&mut app, tx);
        assert_eq!(app.player.queue.items().front().unwrap().id, id);
        assert_eq!(app.player.queue.revision(), revision);
        assert!(app.status_text.contains("upcoming"));
    }

    #[tokio::test]
    async fn queue_reservation_commits_only_matching_success_once() {
        let (mut app, cards) = app_and_cards();
        let Card::Video(video) = cards[0].clone() else {
            panic!("video fixture")
        };
        let id = video.id.clone();
        app.player.queue.push_back(video.clone());
        app.player.current_video = Some(video);
        app.pending_queue_launch = Some((id.clone(), app.player.queue.revision()));
        app.player.status.loaded_source = Some(format!("https://www.youtube.com/watch?v={id}"));
        app.player.status.file_loaded = true;
        assert!(reconcile_queue_launch(&mut app));
        assert!(app.player.queue.is_empty());
        assert!(app.pending_queue_launch.is_none());
        assert!(!reconcile_queue_launch(&mut app));
    }

    #[tokio::test]
    async fn queue_reservation_retains_head_on_async_failure_or_edit() {
        let (mut app, cards) = app_and_cards();
        let Card::Video(video) = cards[0].clone() else {
            panic!("video fixture")
        };
        let Card::Video(other) = cards[1].clone() else {
            panic!("video fixture")
        };
        let id = video.id.clone();
        app.player.queue.push_back(video.clone());
        app.player.current_video = Some(video);
        app.pending_queue_launch = Some((id.clone(), app.player.queue.revision()));
        app.player.status.playback_error = Some("HTTP 403".into());
        assert!(reconcile_queue_launch(&mut app));
        assert_eq!(app.player.queue.len(), 1);
        assert!(app.pending_queue_launch.is_none());
        app.player.status.playback_error = None;
        app.pending_queue_launch = Some((id.clone(), app.player.queue.revision()));
        app.player.queue.push_front(other.clone());
        app.player.status.loaded_source = Some(format!("https://www.youtube.com/watch?v={id}"));
        app.player.status.file_loaded = true;
        assert!(reconcile_queue_launch(&mut app));
        assert_eq!(app.player.queue.len(), 2);
        assert_eq!(app.player.queue.items().front().unwrap().id, other.id);
    }

    fn app_and_cards() -> (App, Vec<Card>) {
        let mut app = App::new(
            Config::default(),
            ratatui_image::picker::Picker::halfblocks(),
        );
        // Search avoids writing fixture data to the user's Home disk cache.
        app.screen = Screen::Search;
        let cards = (0..5)
            .map(|id| {
                Card::Video(VideoCard {
                    id: format!("fixture-{id}"),
                    title: format!("Fixture {id}"),
                    channel: "Channel".into(),
                    channel_id: None,
                    verified: false,
                    duration: None,
                    views: None,
                    published: None,
                    thumb_url: String::new(),
                    progress_pct: None,
                    live: LiveState::None,
                    badges: Vec::new(),
                    resume_time_sec: None,
                })
            })
            .collect();
        (app, cards)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sidebar_toggle_and_focus_work_from_settings() {
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Settings;
        app.sidebar_expanded = false;
        app.focus = Focus::Content;
        let mut keymap = KeymapState::new();
        let (tx, _) = channel(2);
        let key = crossterm::event::KeyEvent::new(
            KeyCode::Char('b'),
            crossterm::event::KeyModifiers::NONE,
        );
        handle_key_event(&mut app, &mut keymap, key, tx.clone()).await;
        assert!(app.sidebar_expanded);
        assert!(app.config.grid.sidebar_expanded);
        assert_eq!(app.focus, Focus::Sidebar);
        let next = crossterm::event::KeyEvent::new(
            KeyCode::Char('j'),
            crossterm::event::KeyModifiers::NONE,
        );
        handle_key_event(&mut app, &mut keymap, next, tx.clone()).await;
        assert_eq!(app.sidebar_index, 1);
        assert_eq!(app.settings_index, 0);
        handle_key_event(&mut app, &mut keymap, key, tx).await;
        assert!(!app.sidebar_expanded);
        assert!(!app.config.grid.sidebar_expanded);
        assert_eq!(app.focus, Focus::Content);
    }

    #[tokio::test]
    async fn command_selection_overrides_a_completed_command_and_consumes_alt_shortcuts() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Settings;
        app.focus = Focus::CommandLine;
        app.cmd_input = "h".into();
        let (tx, _) = channel(4);
        let mut keys = KeymapState::new();
        let sidebar = app.sidebar_expanded;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::ALT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.focus, Focus::CommandLine);
        assert_eq!(app.sidebar_expanded, sidebar);
        for code in [KeyCode::Tab, KeyCode::Down, KeyCode::Enter] {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(code, KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
        }
        assert_eq!(app.screen, Screen::Home);
        assert!(app.command_help.is_none());
    }

    #[tokio::test]
    async fn command_enter_accepts_alias_fuzzy_and_never_opens_underlying_card() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        for input in ["acc", "a", "acount"] {
            let (mut app, cards) = app_and_cards();
            app.items = cards;
            app.focus = Focus::CommandLine;
            app.cmd_input = input.into();
            let (tx, _) = channel(4);
            handle_key_event(
                &mut app,
                &mut KeymapState::new(),
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                tx,
            )
            .await;
            assert!(app.account_picker);
            assert!(!app.player.is_alive());
        }
        let (mut app, _) = app_and_cards();
        app.focus = Focus::CommandLine;
        let (tx, _) = channel(4);
        handle_command_input(
            &mut app,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
            tx,
        );
        assert_eq!(app.focus, Focus::Content);
    }

    #[tokio::test]
    async fn sidebar_search_cancels_to_navigation() {
        let (mut app, _) = app_and_cards();
        app.sidebar_expanded = true;
        app.focus = Focus::Sidebar;
        app.screen = Screen::ChannelView;
        app.sidebar_index = ui::sidebar::index_of(Screen::Search).unwrap();
        let (tx, _rx) = channel(4);
        activate_sidebar_item(&mut app, tx.clone());
        assert_eq!(app.focus, Focus::SearchInput);
        assert_eq!(app.search_origin, Focus::Sidebar);
        assert_eq!(app.screen, Screen::ChannelView);
        handle_key_event(
            &mut app,
            &mut KeymapState::new(),
            crossterm::event::KeyEvent::new(KeyCode::Esc, crossterm::event::KeyModifiers::NONE),
            tx,
        )
        .await;
        assert_eq!(app.focus, Focus::Sidebar);
        assert_eq!(app.screen, Screen::ChannelView);
        assert_eq!(app.search_origin, Focus::Content);
    }

    #[tokio::test]
    async fn search_editor_supports_cursor_words_selection_and_unicode_paste() {
        use crossterm::event::{KeyEvent, KeyModifiers as M};
        let (mut app, _) = app_and_cards();
        let (tx, _) = channel(16);
        let mut keymap = KeymapState::new();
        begin_search(&mut app);
        assert!(insert_pasted_text(&mut app, "one two three"));
        for (code, mods) in [
            (KeyCode::Left, M::CONTROL),
            (KeyCode::Char('w'), M::CONTROL),
            (KeyCode::Char('X'), M::NONE),
        ] {
            handle_key_event(&mut app, &mut keymap, KeyEvent::new(code, mods), tx.clone()).await;
        }
        assert_eq!(app.search_input, "one Xthree");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('A'), M::CONTROL | M::SHIFT),
            tx.clone(),
        )
        .await;
        assert!(insert_pasted_text(&mut app, "a👩‍💻é"));
        assert_eq!(app.search_input, "a👩‍💻é");
        for code in [KeyCode::Left, KeyCode::Backspace] {
            handle_key_event(
                &mut app,
                &mut keymap,
                KeyEvent::new(code, M::NONE),
                tx.clone(),
            )
            .await;
        }
        assert_eq!(app.search_input, "aé");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Delete, M::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "a");
        assert!(insert_pasted_text(&mut app, "\nquery\t\u{0007}test"));
        assert_eq!(app.search_input, "a query test");
        // Down on a fresh draft must not erase it.
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, M::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "a query test");
        assert!(!edit_search(
            &mut app,
            KeyEvent::new(KeyCode::Char('\u{e00a}'), M::NONE)
        ));
        assert_eq!(app.search_input, "a query test");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Esc, M::NONE),
            tx,
        )
        .await;
        assert_eq!(app.focus, Focus::Content);
        assert!(app.search_input.is_empty());
        assert!(app.search_anchor.is_none());
        assert!(!insert_pasted_text(&mut app, ":q"));
    }

    #[test]
    fn search_editor_bounds_pastes_and_preserves_grapheme_cursor() {
        let (mut app, _) = app_and_cards();
        begin_search(&mut app);
        assert!(insert_pasted_text(&mut app, &"界".repeat(3000)));
        assert_eq!(app.search_input.len(), 4095);
        assert_eq!(app.input_cursor, Some(4095));
        assert!(!insert_pasted_text(&mut app, "界"));
        app.search_input = "a👩‍💻z".into();
        app.input_cursor = Some(1);
        edit_search(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Right, crossterm::event::KeyModifiers::SHIFT),
        );
        assert!(insert_pasted_text(&mut app, "中"));
        assert_eq!(app.search_input, "a中z");
    }

    #[tokio::test]
    async fn search_and_command_history_cycle_prefix_restore_and_escape() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.search_history.clear();
        app.command_history.clear();
        app.search_history.record("coding");
        app.search_history.record("gaming");
        app.search_history.record("game dev");
        app.focus = Focus::SearchInput;
        app.search_input.clear();
        let (tx, _) = channel(16);
        let mut keymap = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "game dev");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "gaming");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "game dev");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "");

        app.search_input = "gam".into();
        app.search_history.reset();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "game dev");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "gaming");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "game dev");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL),
            tx.clone(),
        )
        .await;
        assert_eq!(app.search_input, "gam");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.focus, Focus::Content);
        assert_eq!(app.search_history.len(), 3);

        app.command_history.record("filter rust");
        app.command_history.record("filter ruby");
        app.focus = Focus::CommandLine;
        app.cmd_input = "filter r".into();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.cmd_input, "filter ruby");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.cmd_input, "filter rust");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.cmd_input, "filter ruby");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            tx,
        )
        .await;
        assert_eq!(app.cmd_input, "filter r");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn command_mode_completion_history_and_local_filter_are_connected() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Settings;
        let mut keymap = KeymapState::new();
        let (tx, _) = channel(4);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.focus, Focus::CommandLine);
        app.cmd_input = "his".into();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.cmd_input, "history");
        app.cmd_input = "filter rust".into();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.filter_text, "rust");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.cmd_input, "filter rust");
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            tx,
        )
        .await;
        assert_eq!(app.cmd_input, "");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mixed_entity_enter_routes_without_creating_a_player() {
        use yute::backend::models::PlaylistCard;
        let (mut app, _) = app_and_cards();
        app.backend = Arc::new(yute::backend::BackendChain::new(vec![]));
        app.items = vec![Card::Channel(yute::backend::models::ChannelCard {
            id: "UCfixture".into(),
            title: "Fixture Channel".into(),
            handle: None,
            subscribers: None,
            avatar_url: None,
            verified: false,
        })];
        let (tx, mut rx) = channel(4);
        play_selected_card(&mut app, tx.clone());
        assert_eq!(app.screen, Screen::ChannelView);
        assert!(app.player.current_video.is_none());
        let event = rx.recv().await.unwrap();
        handle_app_event(&mut app, event, tx.clone());
        app.nav_back();
        assert_eq!(app.screen, Screen::Search);
        app.items = vec![Card::Playlist(PlaylistCard {
            id: "PLfixture".into(),
            title: "Playlist".into(),
            channel: "".into(),
            video_count: None,
            thumb_url: "".into(),
            is_mix: false,
            first_video_id: Some("abcdefghijk".into()),
            updated: None,
        })];
        play_selected_card(&mut app, tx.clone());
        assert_eq!(app.screen, Screen::PlaylistView);
        assert!(app.player.current_video.is_none());
        let event = rx.recv().await.unwrap();
        handle_app_event(&mut app, event, tx);
    }

    #[test]
    fn switching_cached_channel_tabs_preserves_each_position() {
        use yute::app::{ChannelState, DetailRoute, TabState};
        use yute::backend::models::{ChannelCard, ChannelLink};
        let (mut app, cards) = app_and_cards();
        app.screen = Screen::ChannelView;
        app.items = cards[..2].to_vec();
        app.selected_index = 1;
        app.scroll_row = 3;
        let mut pages = std::collections::HashMap::new();
        pages.insert(
            Some("shorts".into()),
            TabState {
                items: cards.clone(),
                continuation: Some("next-short".into()),
                selected: 4,
                scroll: 2,
            },
        );
        app.detail_route = Some(DetailRoute::Channel(Box::new(ChannelState {
            channel: ChannelCard {
                id: "UCfixture".into(),
                title: "Fixture".into(),
                handle: None,
                subscribers: None,
                avatar_url: None,
                verified: false,
            },
            tabs: vec![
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
            ],
            active: 0,
            subscribed: None,
            details: None,
            description_expanded: false,
            pages,
        })));
        let (tx, _) = channel(2);
        switch_channel_tab(&mut app, true, tx.clone());
        assert_eq!(app.selected_index, 4);
        assert_eq!(app.scroll_row, 2);
        assert_eq!(app.continuation_token.as_deref(), Some("next-short"));
        switch_channel_tab(&mut app, false, tx);
        assert_eq!(app.selected_index, 1);
        assert_eq!(app.scroll_row, 3);
        assert_eq!(app.items.len(), 2);
        assert!(!app.is_loading);
    }

    #[tokio::test]
    async fn subscriptions_strip_keys_filter_and_return_to_grid() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, mut cards) = app_and_cards();
        for (index, card) in cards.iter_mut().enumerate() {
            if let Card::Video(video) = card {
                video.channel_id = Some(if index % 2 == 0 { "UCa" } else { "UCb" }.into());
            }
        }
        app.items = cards;
        app.screen = Screen::Subscriptions;
        app.terminal_height = 32;
        app.config.ui.subscriptions_strip = "on".into();
        app.subscribed_channels = vec![
            Card::Channel(yute::backend::models::ChannelCard {
                id: "UCa".into(),
                title: "Alpha".into(),
                handle: None,
                subscribers: None,
                avatar_url: None,
                verified: false,
            }),
            Card::Channel(yute::backend::models::ChannelCard {
                id: "UCb".into(),
                title: "भारत विज्ञान".into(),
                handle: None,
                subscribers: None,
                avatar_url: None,
                verified: false,
            }),
        ];
        app.focus = Focus::Content;
        app.selected_index = 0;
        app.rendered_columns = 2;
        let (tx, _) = channel(16);
        let mut keymap = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.focus, Focus::SubscriptionsStrip);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.subscriptions_strip_index, 1);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.subscriptions_strip_index, 0);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.subscription_filter_channel.as_deref(), Some("UCa"));
        assert!(app.filtered_cards().all(
            |card| matches!(card, Card::Video(video) if video.channel_id.as_deref() == Some("UCa"))
        ));
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.subscription_filter_channel.is_none());
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
            tx,
        )
        .await;
        assert_eq!(app.focus, Focus::Content);
    }

    #[test]
    fn subscriptions_new_dot_uses_latest_upload_vs_seen_state() {
        let (mut app, mut cards) = app_and_cards();
        let ids = ["UCa", "UCb", "UCa", "UCb"];
        for (card, channel_id) in cards.iter_mut().zip(ids) {
            if let Card::Video(video) = card {
                video.channel_id = Some(channel_id.into());
            }
        }
        app.items = cards;
        app.subscriptions_seen_loaded = true;
        app.subscription_seen.insert("UCa".into(), "video_0".into());
        refresh_subscription_new_state(&mut app);
        assert!(app.subscription_latest.contains_key("UCa"));
        assert!(app.subscription_new_channels.contains("UCa"));
        assert!(app.subscription_new_channels.contains("UCb"));
        let latest = app.subscription_latest["UCa"].clone();
        app.subscription_seen.insert("UCa".into(), latest);
        refresh_subscription_new_state(&mut app);
        assert!(!app.subscription_new_channels.contains("UCa"));
    }

    #[test]
    fn removing_a_duplicate_queue_entry_removes_the_selected_instance() {
        let (mut app, cards) = app_and_cards();
        let Card::Video(first) = cards[0].clone() else {
            unreachable!()
        };
        let mut second = first.clone();
        second.title = "Second instance".into();
        app.player.queue.push_back(first.clone());
        app.player.queue.push_back(second);
        app.screen = Screen::Queue;
        sync_queue_view(&mut app);
        app.selected_index = 1;
        let (tx, _) = channel(2);
        dispatch_command(&mut app, yute::commands::Command::QueueRemove, tx);
        assert_eq!(app.player.queue.len(), 1);
        assert_eq!(app.player.queue.items()[0].title, first.title);
    }

    #[test]
    fn guest_cache_and_stale_login_results_cannot_restore_an_old_session() {
        let (mut app, _) = app_and_cards();
        let (tx, _) = channel(2);
        app.config.backend.auth = "tv_oauth".into();
        let authenticated_key = feed_cache_key(&app, "feed_home");
        app.config.backend.auth = "guest".into();
        assert_ne!(feed_cache_key(&app, "feed_home"), authenticated_key);
        app.auth_generation
            .store(1, std::sync::atomic::Ordering::SeqCst);
        let name = app.account_name.clone();
        handle_app_event(
            &mut app,
            AppEvent::LoginSucceeded(0, "Obsolete".into(), "@obsolete".into()),
            tx,
        );
        assert_eq!(app.account_name, name);
        assert_eq!(app.config.backend.auth, "guest");
    }

    #[tokio::test]
    async fn members_only_enter_opens_modal_without_starting_mpv() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, mut cards) = app_and_cards();
        let Card::Video(video) = &mut cards[0] else {
            panic!("video fixture")
        };
        video.badges.push("Members only".into());
        video.channel = "Science to Technology".into();
        app.items = vec![cards[0].clone()];
        app.screen = Screen::Home;
        app.focus = Focus::Content;
        let mut keymap = KeymapState::new();
        let (tx, _) = channel(16);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.members_modal.is_some());
        assert!(!app.player.is_alive());
        assert_eq!(app.screen, Screen::Home);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            tx,
        )
        .await;
        assert!(app.members_modal.is_none());
    }

    #[test]
    fn members_filter_selects_membership_cards() {
        let (mut app, mut cards) = app_and_cards();
        if let Card::Video(video) = &mut cards[1] {
            video.badges.push("Members first".into());
        }
        app.items = cards;
        let (tx, _) = channel(8);
        dispatch_command(
            &mut app,
            yute::commands::Command::Filter("members".into()),
            tx,
        );
        assert_eq!(app.filter_kind, yute::app::FilterKind::Members);
        assert_eq!(app.filtered_count(), 1);
        assert!(
            matches!(app.selected_card(), Some(Card::Video(v)) if v.membership() != yute::backend::models::MembershipState::None)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn enter_on_filter_navigation_never_starts_mpv() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.focus = Focus::Chips;
        let mut keymap = KeymapState::new();
        let (tx, _) = channel(2);
        handle_key_event(
            &mut app,
            &mut keymap,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            tx,
        )
        .await;
        assert!(app.player.current_video.is_none());
        assert_eq!(app.focus, Focus::Content);
        assert_eq!(app.screen, Screen::Search);
    }

    #[test]
    fn word_deletion_respects_unicode_character_boundaries() {
        let mut input = "search\u{00a0}Rust".to_string();
        delete_word(&mut input);
        assert_eq!(input, "search\u{00a0}");
        delete_word(&mut input);
        assert!(input.is_empty());
    }

    #[test]
    fn refresh_keeps_selected_identity_when_items_reorder() {
        let (mut app, cards) = app_and_cards();
        app.items = cards[..3].to_vec();
        app.selected_index = 1;
        app.is_loading = true;
        let (tx, _) = channel(2);
        let page = FeedPage {
            items: vec![cards[1].clone(), cards[0].clone()],
            ..Default::default()
        };
        handle_app_event(&mut app, AppEvent::FeedLoaded(0, Ok(page)), tx);
        assert_eq!(app.selected_card().unwrap().id(), "fixture-1");
        assert_eq!(app.selected_index, 0);
        assert!(!app.is_loading);
    }

    #[test]
    fn continuation_appends_unique_items_without_moving_selection() {
        let (mut app, cards) = app_and_cards();
        app.items = cards[..3].to_vec();
        app.selected_index = 2;
        app.scroll_row = 1;
        app.continuation_token = Some("page-two".into());
        app.is_loading_more = true;
        let account = app.account_handle.clone();
        let (tx, _) = channel(2);
        let page = FeedPage {
            items: cards[2..].to_vec(),
            continuation: Some("page-three".into()),
            ..Default::default()
        };
        handle_app_event(
            &mut app,
            AppEvent::FeedContinued(0, Screen::Search, account, "page-two".into(), Ok(page)),
            tx,
        );
        assert_eq!(app.items.len(), 5);
        assert_eq!(app.selected_index, 2);
        assert_eq!(app.scroll_row, 1);
        assert_eq!(app.continuation_token.as_deref(), Some("page-three"));
        assert!(!app.is_loading_more);
    }

    #[test]
    fn search_pending_pages_never_render_a_final_empty_state() {
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Search;
        app.search_query = "fixture".into();
        app.items.clear();
        app.is_loading = true;
        assert!(app.empty_feed_message().contains("Searching"));
        app.is_loading = false;
        app.continuation_token = Some("page-0".into());
        assert!(app.empty_feed_message().contains("Looking for more"));
        let (tx, _) = channel(2);
        for i in 0..3 {
            let token = format!("page-{i}");
            app.is_loading_more = true;
            let account = app.account_handle.clone();
            let page = FeedPage {
                continuation: Some(format!("page-{}", i + 1)),
                ..Default::default()
            };
            let generation = app.feed_generation;
            handle_app_event(
                &mut app,
                AppEvent::FeedContinued(generation, Screen::Search, account, token, Ok(page)),
                tx.clone(),
            );
        }
        assert!(app.continuation_failed);
        assert!(app.empty_feed_message().contains("pages checked"));
        assert!(!app.is_loading_more);
    }

    #[test]
    fn stale_response_cannot_replace_new_route_or_end_its_loading_state() {
        let (mut app, cards) = app_and_cards();
        app.feed_generation = 2;
        app.is_loading = true;
        app.items = cards[..2].to_vec();
        let (tx, _) = channel(2);
        handle_app_event(
            &mut app,
            AppEvent::FeedLoaded(1, Ok(FeedPage::default())),
            tx,
        );
        assert_eq!(app.items.len(), 2);
        assert!(app.is_loading);
    }

    #[test]
    fn refresh_failure_keeps_feed_and_hides_untrusted_diagnostics() {
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.selected_index = 3;
        app.is_loading = true;
        let (tx, _) = channel(2);
        handle_app_event(
            &mut app,
            AppEvent::FeedLoaded(
                0,
                Err(anyhow::anyhow!(
                    "HTTP 401 Authorization: Bearer fixture-secret"
                )),
            ),
            tx,
        );
        assert_eq!(app.items.len(), 5);
        assert_eq!(app.selected_index, 3);
        assert!(app.status_text.contains("Needs re-login via TV code"));
        assert!(app.status_text.contains(":account add"));
        assert!(!app.status_text.contains("fixture-secret"));
        assert!(!app.is_loading);
    }
    #[tokio::test]
    async fn sidebar_focus_history_and_quit_do_not_leak_into_text() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.rendered_columns = 3;
        let mut keys = KeymapState::new();
        let (tx, _) = channel(16);
        app.selected_index = 0;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.focus, Focus::Content);
        assert_eq!(app.selected_index, 0);
        for _ in 0..2 {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('e'), KeyModifiers::ALT),
                tx.clone(),
            )
            .await;
        }
        assert!(!app.sidebar_expanded);
        assert_eq!(app.focus, Focus::Content);
        for focus in [Focus::CommandLine, Focus::SearchInput, Focus::CommentInput] {
            app.focus = focus;
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert!(!app.should_quit);
        }
        assert_eq!(app.cmd_input, "q");
        assert_eq!(app.search_input, "q");
        assert_eq!(app.comment_input, "q");
        app.focus = Focus::Content;
        app.transition(Screen::Settings, false);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('h'), KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.screen, Screen::Search);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('l'), KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.screen, Screen::Settings);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(!app.should_quit);
        assert!(app.confirming_quit);
        assert_eq!(app.screen, Screen::Settings);
        app.confirming_quit = false;
        app.transition(Screen::Home, false);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(!app.should_quit);
        assert!(app.confirming_quit);
        assert!(app.quit_confirm_yes);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx,
        )
        .await;
        assert!(!app.confirming_quit);
    }

    #[tokio::test]
    async fn global_c_is_subtitles_not_account_navigation() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        for screen in [
            Screen::Home,
            Screen::Search,
            Screen::ChannelView,
            Screen::Settings,
            Screen::Watch,
        ] {
            let (mut app, _) = app_and_cards();
            app.screen = screen;
            app.focus = Focus::Content;
            let (tx, _) = channel(16);
            let mut keys = KeymapState::new();
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT),
                tx,
            )
            .await;
            assert_eq!(app.screen, screen);
            assert_eq!(app.status_text, "Play a video first");
        }
    }

    #[test]
    fn shorts_and_subtitle_defaults_and_language_preference() {
        let cfg = yute_core::config::PlaybackConfig::default();
        assert!(!cfg.shorts_autoplay);
        assert_eq!(cfg.shorts_preload, 2);
        assert_eq!(cfg.subtitle_language, "en");
        let cfg: yute_core::config::PlaybackConfig = toml::from_str("autoplay = true").unwrap();
        assert!(!cfg.shorts_autoplay);
        assert_eq!(cfg.shorts_preload, 2);
        let tracks = [
            yute_core::player::ipc::SubtitleTrack {
                id: 1,
                language: "hi".into(),
                title: "Hindi".into(),
                selected: false,
            },
            yute_core::player::ipc::SubtitleTrack {
                id: 2,
                language: "en-US".into(),
                title: "English".into(),
                selected: false,
            },
        ];
        assert_eq!(preferred_subtitle(&tracks, "auto").unwrap().id, 2);
        assert_eq!(preferred_subtitle(&tracks, "hi").unwrap().id, 1);
        assert!(preferred_subtitle(&tracks, "de").is_none());
    }

    #[test]
    fn watch_later_explicit_actions_do_not_toggle_or_duplicate() {
        assert!(watch_later_needs_update(false, false));
        assert!(!watch_later_needs_update(true, false));
        assert!(watch_later_needs_update(true, true));
        assert!(!watch_later_needs_update(false, true));
    }

    #[test]
    fn watch_later_results_are_account_scoped_and_update_visible_membership() {
        let (mut app, _) = app_and_cards();
        let (tx, _) = channel(16);
        let generation = app
            .auth_generation
            .load(std::sync::atomic::Ordering::SeqCst);
        let id = "fixture".to_string();
        app.watch_later_pending.insert(id.clone());
        handle_app_event(
            &mut app,
            AppEvent::WatchLaterFinished(generation.wrapping_add(1), id.clone(), false, Ok(true)),
            tx.clone(),
        );
        assert!(app.watch_later_pending.contains(&id));
        assert!(!app.watch_later.contains(&id));
        handle_app_event(
            &mut app,
            AppEvent::WatchLaterFinished(generation, id.clone(), false, Ok(false)),
            tx.clone(),
        );
        assert!(app.watch_later.contains(&id));
        assert!(!app.watch_later_pending.contains(&id));
        assert_eq!(app.status_text, "Already in Watch Later");
        handle_app_event(
            &mut app,
            AppEvent::WatchLaterFinished(generation, id.clone(), true, Ok(true)),
            tx.clone(),
        );
        assert!(!app.watch_later.contains(&id));
        assert_eq!(app.status_text, "Removed from Watch Later");
        handle_app_event(
            &mut app,
            AppEvent::WatchLaterFinished(generation, id.clone(), true, Ok(false)),
            tx,
        );
        assert_eq!(app.status_text, "Not in Watch Later");
    }

    #[tokio::test]
    async fn q_all_routes_escape_safe_and_g_navigation_preserved() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        for screen in [
            Screen::Home,
            Screen::Search,
            Screen::ChannelView,
            Screen::PlaylistView,
            Screen::Subscriptions,
            Screen::History,
            Screen::WatchLater,
            Screen::Playlists,
            Screen::Liked,
            Screen::LocalVideos,
            Screen::Collections,
            Screen::Queue,
            Screen::Watch,
            Screen::Settings,
            Screen::Accounts,
            Screen::Help,
        ] {
            let (mut app, _) = app_and_cards();
            app.screen = screen;
            app.focus = Focus::Content;
            let (tx, _) = channel(16);
            let mut keys = KeymapState::new();
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert!(app.confirming_quit, "{screen:?}");
            assert!(!app.should_quit);
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert!(!app.confirming_quit);
            assert!(!app.should_quit);
        }
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Home;
        app.nav_history.clear();
        let (tx, _) = channel(16);
        let mut keys = KeymapState::new();
        for code in [KeyCode::Esc, KeyCode::Char('g'), KeyCode::Char('q')] {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(code, KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
        }
        assert_eq!(app.screen, Screen::Queue);
        assert!(!app.confirming_quit);
        for code in [KeyCode::Char('g'), KeyCode::Char('s')] {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(code, KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
        }
        assert_eq!(app.screen, Screen::Subscriptions);
        assert!(!app.should_quit);
    }

    #[tokio::test]
    async fn home_q_confirms_from_content_sidebar_and_chips_with_yes_default() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        for focus in [Focus::Content, Focus::Sidebar, Focus::Chips] {
            let (mut app, _) = app_and_cards();
            app.screen = Screen::Home;
            app.focus = focus;
            let (tx, _) = channel(8);
            let mut keys = KeymapState::new();
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert!(app.confirming_quit, "{focus:?}");
            assert!(app.quit_confirm_yes, "Yes must be selected by default");
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert!(!app.confirming_quit);
            assert!(!app.should_quit);
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                tx,
            )
            .await;
            assert!(app.should_quit);
        }
    }

    #[tokio::test]
    async fn numbered_focus_and_route_history_do_not_move_sidebar_cursor() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.transition(Screen::Settings, false);
        let mut keys = KeymapState::new();
        let (tx, _) = channel(8);
        for (key, expected, groups) in [
            ('1', Focus::Sidebar, false),
            ('2', Focus::Content, true),
            ('3', Focus::Content, false),
        ] {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
            assert_eq!(app.focus, expected);
            assert_eq!(app.settings_group_focus, groups);
        }
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        let before = app.config.playback.max_resolution.clone();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(!app.settings_group_focus);
        assert_eq!(app.config.playback.max_resolution, before);
        app.focus = Focus::Sidebar;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('h'), KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.screen, Screen::Search);
        assert_eq!(app.focus, Focus::Content);
        app.focus = Focus::Sidebar;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('l'), KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.screen, Screen::Settings);
        assert_eq!(app.focus, Focus::Content);
    }

    #[tokio::test]
    async fn q_setting_can_disable_confirmation_and_other_routes_confirm() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.config.ui.confirm_quit = false;
        app.screen = Screen::Home;
        app.focus = Focus::Content;
        let (tx, _) = channel(8);
        let mut keys = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.should_quit);

        let (mut app, _) = app_and_cards();
        app.screen = Screen::Settings;
        app.focus = Focus::Content;
        let mut keys = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx,
        )
        .await;
        assert!(!app.should_quit);
        assert!(app.confirming_quit);
        assert_eq!(app.screen, Screen::Settings);
    }

    #[tokio::test]
    async fn help_filter_scroll_and_close_are_raw_key_driven() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Home;
        app.set_screen(Screen::Help);
        let (tx, _) = channel(8);
        let mut keys = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.help_filtering);
        for c in "queue".chars() {
            handle_key_event(
                &mut app,
                &mut keys,
                KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
                tx.clone(),
            )
            .await;
        }
        assert_eq!(app.help_filter, "queue");
        assert!(!yute::ui::help::rows(&app).is_empty());
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(!app.help_filtering);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert_eq!(app.help_scroll, 1);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
            tx.clone(),
        )
        .await;
        assert_eq!(app.help_scroll, 11);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE),
            tx,
        )
        .await;
        assert_eq!(app.screen, Screen::Home);
    }

    #[tokio::test]
    async fn explicit_quit_binding_and_colon_quit_use_activity_confirmation() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, _) = app_and_cards();
        app.config.keys.quit = "z".into();
        let mut keys = KeymapState::new();
        let (tx, _) = channel(4);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.should_quit);
        assert!(!app.confirming_quit);

        let (mut app, _) = app_and_cards();
        app.config.keys.quit = "z".into();
        app.screen = Screen::Settings;
        let mut keys = KeymapState::new();
        let (settings_tx, _) = channel(4);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE),
            settings_tx,
        )
        .await;
        assert!(
            app.should_quit,
            "configured Quit must remain Quit on Settings"
        );
        assert_eq!(app.screen, Screen::Settings, "Quit must not navigate back");

        let (mut app, _) = app_and_cards();
        app.download_active = true;
        dispatch_command(&mut app, yute::commands::Command::Quit(false), tx);
        assert!(!app.should_quit);
        assert!(app.confirming_quit);
    }

    #[tokio::test]
    async fn cached_home_categories_restore_position_and_channel_identities() {
        use yute::app::{FilterKind, TabState};
        let (mut app, mut cards) = app_and_cards();
        app.screen = Screen::Home;
        if let Card::Video(v) = &mut cards[0] {
            v.channel_id = Some("UCfixture-owner".into());
        }
        app.subscribed_channels = vec![Card::Channel(yute::backend::models::ChannelCard {
            id: "UCfixture-owner".into(),
            title: "Fixture channel".into(),
            handle: Some("@fixture".into()),
            subscribers: Some("10K subscribers".into()),
            avatar_url: Some("https://example.invalid/avatar.jpg".into()),
            verified: false,
        })];
        app.channels_loading = true;
        app.auth.lock().unwrap().access_token = Some("test-access".into());
        app.items = cards.clone();
        app.selected_index = 3;
        app.home_pages.insert(
            FilterKind::Live,
            TabState {
                items: cards,
                continuation: None,
                selected: 2,
                scroll: 0,
            },
        );
        let (tx, _) = channel(16);
        set_content_filter(&mut app, FilterKind::Live, tx.clone());
        assert_eq!(app.selected_index, 2);
        set_content_filter(&mut app, FilterKind::All, tx.clone());
        assert_eq!(app.selected_index, 3);
        set_content_filter(&mut app, FilterKind::Channels, tx);
        assert_eq!(app.filtered_count(), 1);
        assert!(matches!(app.selected_card(),Some(Card::Channel(c)) if c.id=="UCfixture-owner"));
    }
    #[tokio::test]
    async fn explicit_shorts_navigation_overrides_hiding_without_changing_preference() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        use yute::app::{FilterKind, TabState};
        let (mut app, mut cards) = app_and_cards();
        let mut short = cards[0].clone();
        if let Card::Video(v) = &mut short {
            v.id = "fixture-short".into();
            v.badges.push("SHORTS".into());
        }
        cards.push(short.clone());
        app.items = cards;
        app.screen = Screen::Home;
        app.filter_kind = FilterKind::Videos;
        app.config.content.shorts = yute::config::ShortsVisibility::Never;
        app.home_pages.insert(
            FilterKind::Shorts,
            TabState {
                items: vec![short],
                continuation: None,
                selected: 0,
                scroll: 0,
            },
        );
        let (tx, _) = channel(16);
        let mut keys = KeymapState::new();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert_eq!(app.filter_kind, FilterKind::Shorts);
        assert_eq!(app.home_source, FilterKind::Shorts);
        assert_eq!(app.selected_card().unwrap().id(), "fixture-short");
        assert!(!app.is_loading);
        assert!(matches!(
            app.config.content.shorts,
            yute::config::ShortsVisibility::Never
        ));
        set_content_filter(&mut app, FilterKind::All, tx);
        assert_eq!(app.items.len(), 6);
        assert_eq!(app.filtered_count(), 5);
        assert!(!app
            .filtered_items()
            .iter()
            .any(|c| c.id() == "fixture-short"));
    }
    #[tokio::test]
    async fn item_menu_captures_target_and_consumes_keys_without_normal_navigation() {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.focus = Focus::Content;
        let mut keys = KeymapState::new();
        let (tx, _) = channel(16);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
            tx.clone(),
        )
        .await;
        assert!(app.action_menu.is_some());
        assert!(!app.player.is_alive());
        let target = app.action_menu.as_ref().unwrap().card.id().to_string();
        app.selected_index = 2;
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.action_menu.is_none());
        assert_eq!(app.player.queue.pop_next().unwrap().id, target);
        open_item_menu(&mut app);
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(!app.should_quit);
        assert!(app.action_menu.is_some());
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            tx.clone(),
        )
        .await;
        assert!(app.action_menu.is_none());
        app.focus = Focus::CommandLine;
        app.cmd_input = "help".into();
        handle_key_event(
            &mut app,
            &mut keys,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
            tx,
        )
        .await;
        assert!(app.action_menu.is_none());
        assert!(app.command_help.is_some());
    }
    #[tokio::test]
    async fn repeated_continuation_preserves_cards_selection_and_explicit_error() {
        let (mut app, _) = app_and_cards();
        app.screen = Screen::Playlists;
        app.items = (0..5).map(|index| yute_core::backend::parse::parse_card(&serde_json::json!({"playlistRenderer":{"playlistId":format!("PLfixture{index}"),"title":{"simpleText":"Fixture"}}})).unwrap()).collect();
        app.selected_index = 2;
        let selected = app.selected_card().unwrap().id().to_string();
        let ids = app
            .items
            .iter()
            .map(|c| c.id().to_string())
            .collect::<Vec<_>>();
        let token = "yute:account:fixture".to_string();
        app.continuation_token = Some(token.clone());
        app.is_loading_more = true;
        let (tx, _) = channel(2);
        let generation = app.feed_generation;
        handle_app_event(
            &mut app,
            AppEvent::FeedContinued(
                generation,
                Screen::Playlists,
                String::new(),
                token,
                Err(yute_core::backend::innertube::RepeatedAccountPage.into()),
            ),
            tx,
        );
        assert_eq!(
            app.items
                .iter()
                .map(|c| c.id().to_string())
                .collect::<Vec<_>>(),
            ids
        );
        assert_eq!(app.selected_card().unwrap().id(), selected);
        assert!(!app.is_loading_more);
        assert!(app.continuation_failed);
        assert!(app
            .feed_error
            .as_deref()
            .unwrap()
            .contains("repeated this page"));
    }
    #[tokio::test]
    async fn config_reload_is_atomic_and_failed_reload_keeps_theme_and_selection() {
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.selected_index = 2;
        let selected = app.selected_card().unwrap().id().to_string();
        let mut config = app.config.clone();
        config.grid.columns = 4;
        config.general.theme = "gruvbox-light".into();
        let theme = yute::theme::Theme::load("gruvbox-light");
        let expected = theme.text;
        app.status_text = "quiet".into();
        let (tx, _) = channel(16);
        handle_app_event(
            &mut app,
            AppEvent::ConfigReloaded(Box::new(Ok((config, theme)))),
            tx.clone(),
        );
        assert_eq!(app.config.grid.columns, 4);
        assert_eq!(app.theme.text, expected);
        assert_eq!(app.selected_card().unwrap().id(), selected);
        assert_eq!(
            app.status_text, "quiet",
            "successful theme reload must be silent"
        );
        handle_app_event(
            &mut app,
            AppEvent::ConfigReloaded(Box::new(Err(anyhow::anyhow!("invalid theme")))),
            tx,
        );
        assert_eq!(app.config.general.theme, "gruvbox-light");
        assert_eq!(app.theme.text, expected);
        assert_eq!(app.selected_card().unwrap().id(), selected);
        assert!(
            app.status_text.contains("previous theme retained")
                || app.status_text.contains("previous state retained")
        );
        assert_eq!(app.status_text.lines().count(), 1);
    }
    #[tokio::test]
    async fn invalid_download_commands_and_channel_downloads_never_start_jobs() {
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        let (tx, _) = channel(16);
        dispatch_command(
            &mut app,
            yute::commands::Command::Download("video invalid".into()),
            tx.clone(),
        );
        assert!(!app.download_active);
        assert!(app.status_text.contains("Invalid video quality"));
        let channel = Card::Channel(yute_core::backend::models::ChannelCard {
            id: "UCfixture".into(),
            title: "Fixture".into(),
            handle: None,
            subscribers: None,
            avatar_url: None,
            verified: false,
        });
        start_download_mode(
            &mut app,
            channel,
            yute_core::downloads::Mode::Video(None),
            tx,
        );
        assert!(!app.download_active);
        assert!(app.download_task.is_none());
        assert!(app.status_text.contains("Select a video or playlist"));
    }
    #[tokio::test]
    async fn cancelling_download_ignores_already_queued_completion_from_old_job() {
        use yute::actions::ItemAction;
        let (mut app, cards) = app_and_cards();
        app.items = cards;
        app.focus = Focus::Content;
        app.download_active = true;
        app.download_request = 1;
        let task = tokio::spawn(std::future::pending::<()>());
        app.download_task = Some(task.abort_handle());
        open_item_menu(&mut app);
        app.action_menu.as_mut().unwrap().cursor =
            yute::actions::visible_entries(&app, &app.items[0])
                .iter()
                .position(|e| e.action == ItemAction::CancelDownload)
                .unwrap();
        let (tx, _) = channel(16);
        handle_item_menu(
            &mut app,
            crossterm::event::KeyEvent::new(KeyCode::Enter, crossterm::event::KeyModifiers::NONE),
            tx.clone(),
        );
        tokio::task::yield_now().await;
        assert!(!app.download_active);
        assert!(task.await.unwrap_err().is_cancelled());
        app.download_request = 3;
        app.download_active = true;
        handle_app_event(&mut app, AppEvent::DownloadFinished(1, true), tx);
        assert!(app.download_active);
    }
}
