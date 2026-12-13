pub mod account_actions;
pub mod adaptive;
pub mod diagnostics;
mod intel;
pub mod ipc;
pub mod mpvconf;
pub mod network;
pub mod proxy;
pub mod queue;
pub mod session;
pub mod tracking;
pub mod traits;

use crate::backend::models::VideoCard;
use crate::config::Config;
use anyhow::{Context, Result};
use ipc::{generate_socket_path, IpcCommand, MpvIpc, PlaybackStatus};
use mpvconf::MpvProfile;
use queue::PlayQueue;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::{channel, Receiver, Sender};

// Direct MPV owns stream pairing in automatic mode. The custom
// finite-range proxy remains explicit opt-in until real-media identity
// qualification is complete.
fn effective_engine(engine: network::Engine) -> network::Engine {
    match engine {
        network::Engine::Auto => network::Engine::Mpv,
        explicit => explicit,
    }
}

pub struct Player {
    pub profile: MpvProfile,
    pub queue: PlayQueue,
    pub current_video: Option<VideoCard>,
    pub status: PlaybackStatus,
    pub is_playing: Arc<AtomicBool>,
    child_process: Option<Child>,
    current_sock_path: Option<PathBuf>,
    ipc: Option<MpvIpc>,
    tx_status: Sender<PlaybackStatus>,
    rx_status: Receiver<PlaybackStatus>,
    diagnostic: bool,
    network_engine: network::Engine,
    prefer_proxy_initial: bool,
    enhanced_sort: Option<&'static str>,
    audio_only: bool,
    shorts_mode: bool,
    caption_file: Option<tempfile::NamedTempFile>,
    helper_dir: Option<tempfile::TempDir>,
}

impl Player {
    pub fn new(_cfg: &Config) -> Self {
        let (tx_status, rx_status) = channel::<PlaybackStatus>(32);
        let profile = MpvProfile::new();

        Self {
            profile,
            queue: PlayQueue::new(),
            current_video: None,
            status: PlaybackStatus::default(),
            is_playing: Arc::new(AtomicBool::new(false)),
            child_process: None,
            current_sock_path: None,
            ipc: None,
            tx_status,
            rx_status,
            diagnostic: false,
            network_engine: network::Engine::Auto,
            prefer_proxy_initial: false,
            enhanced_sort: None,
            audio_only: false,
            shorts_mode: false,
            caption_file: None,
            helper_dir: None,
        }
    }

    pub fn diagnostic(cfg: &Config) -> Self {
        let mut player = Self::new(cfg);
        player.diagnostic = true;
        player
    }

    pub fn has_session(&self) -> bool {
        self.child_process.is_some()
    }

    pub fn is_alive(&self) -> bool {
        self.child_process.is_some()
            && self.status.is_alive
            && self.is_playing.load(Ordering::SeqCst)
    }

    pub fn current_video_id(&self) -> Option<&str> {
        self.current_video.as_ref().map(|v| v.id.as_str())
    }

    /// Status must belong to the selected media before it can update local
    /// progress, advance a queue, or apply sponsor segments.
    pub fn status_matches_video(&self) -> bool {
        let Some(id) = self.current_video_id() else {
            return false;
        };
        let Some(source) = self.status.loaded_source.as_deref() else {
            return false;
        };
        if id.starts_with('/') || id.starts_with('.') {
            source == id
        } else {
            source.strip_prefix("https://www.youtube.com/watch?v=") == Some(id)
        }
    }

    pub fn play_video(&mut self, video: VideoCard, cfg: &Config) -> Result<()> {
        self.play_video_in_mode(video, cfg, false)
    }

    pub fn play_video_in_mode(
        &mut self,
        video: VideoCard,
        cfg: &Config,
        shorts: bool,
    ) -> Result<()> {
        let engine = network::Engine::parse(&cfg.playback.network_engine)?;
        let local = video.id.starts_with('/') || video.id.starts_with('.');
        let prefer_proxy_initial = false;
        let enhanced_sort = cfg.playback.enhanced_format_sort();
        let audio_only = cfg.playback.audio_only_enabled();
        if !local && diagnostics::video_id(&video.id)? != video.id {
            anyhow::bail!("Expected a canonical YouTube video ID");
        }
        if self.network_engine != engine
            || self.prefer_proxy_initial != prefer_proxy_initial
            || self.enhanced_sort != enhanced_sort
            || self.audio_only != audio_only
            || self.shorts_mode != shorts
        {
            self.stop();
            self.network_engine = engine;
            self.prefer_proxy_initial = prefer_proxy_initial;
            self.enhanced_sort = enhanced_sort;
            self.audio_only = audio_only;
            self.shorts_mode = shorts;
        }
        self.poll_updates();
        let target_url = if local {
            video.id.clone()
        } else {
            format!("https://www.youtube.com/watch?v={}", video.id)
        };

        self.caption_file = None;
        self.current_video = Some(video);

        let resume_sec = self
            .current_video
            .as_ref()
            .and_then(|v| v.resolved_resume_sec());

        // If window player is already running, switch video via IPC loadfile replace
        if self.is_alive() {
            if let Some(ref ipc) = self.ipc {
                // Per-video loops never leak into the next selection.
                for name in ["ab-loop-a", "ab-loop-b", "sid"] {
                    let _ = ipc.send(IpcCommand::SetProperty(name, serde_json::json!("no")));
                }
                let _ = ipc.send(IpcCommand::SetProperty(
                    "loop-file",
                    serde_json::json!(if shorts && !cfg.playback.shorts_autoplay {
                        "inf"
                    } else {
                        "no"
                    }),
                ));

                // Reset on every play: one explicit audio/format choice is not a mode.
                let _ = ipc.send(IpcCommand::SetProperty(
                    "ytdl-format",
                    serde_json::json!(cfg.playback.resolved_ytdl_format()),
                ));
                let speed = cfg.playback.channel_speed(
                    self.current_video
                        .as_ref()
                        .and_then(|v| v.channel_id.as_deref()),
                );
                let _ = ipc.send(IpcCommand::SetSpeed(speed));
                if ipc
                    .send(IpcCommand::LoadFileWithStart(
                        target_url.clone(),
                        resume_sec.unwrap_or(0) as f64,
                    ))
                    .is_ok()
                {
                    self.status.file_loaded = false;
                    self.status.eof_reached = false;
                    self.status.loaded_source = None;
                    self.status.subtitle_tracks.clear();
                    self.status.time_pos = resume_sec.unwrap_or(0) as f64;
                    self.status.duration = 0.0;
                    self.status.cache_duration = 0.0;
                    self.status.stall_error = false;
                    self.status.playback_error = None;
                    return Ok(());
                }
            }
        }

        self.stop();

        self.start_window_playback(&target_url, cfg)?;

        Ok(())
    }

    fn start_window_playback(&mut self, url: &str, cfg: &Config) -> Result<()> {
        self.stop();
        let intel_plan =
            intel::PlaybackPlan::resolve(&cfg.playback.hwdec, cfg.playback.use_user_mpv_config)?;
        self.profile.setup_default_configs(
            None,
            Some(
                intel_plan
                    .as_ref()
                    .map(|plan| plan.hwdec())
                    .unwrap_or(&cfg.playback.hwdec),
            ),
        )?;

        let sock_path = generate_socket_path();
        if sock_path.exists() {
            let _ = std::fs::remove_file(&sock_path);
        }

        let hwdec = if cfg.playback.hwdec.is_empty() {
            "auto-safe".to_string()
        } else {
            cfg.playback.hwdec.clone()
        };

        let mut cmd = Command::new("mpv");
        cmd.arg(format!("--input-ipc-server={}", sock_path.display()))
            .arg("--no-terminal")
            .arg("--no-input-terminal")
            .arg(if self.audio_only {
                "--force-window=no"
            } else {
                "--force-window=yes"
            })
            .arg(if self.audio_only {
                "--vid=no"
            } else {
                "--vid=auto"
            })
            .arg(if self.shorts_mode && !cfg.playback.shorts_autoplay {
                "--loop-file=inf"
            } else {
                "--loop-file=no"
            })
            .arg("--sid=no")
            .arg("--sub-visibility=yes")
            .arg("--ab-loop-a=no")
            .arg("--ab-loop-b=no")
            .arg("--idle=yes")
            .arg("--keep-open=yes")
            .arg(format!(
                "--speed={}",
                cfg.playback.channel_speed(
                    self.current_video
                        .as_ref()
                        .and_then(|v| v.channel_id.as_deref())
                )
            ))
            .arg(format!(
                "--ytdl-format={}",
                cfg.playback.resolved_ytdl_format()
            ))
            .arg("--ytdl=yes")
            .arg("--ytdl-raw-options-append=no-playlist=");

        if let Some(sort) = self.enhanced_sort {
            cmd.arg(format!("--ytdl-raw-options-append=format-sort={sort}"))
                .arg("--ytdl-raw-options-append=format-sort-force=");
        }

        if cfg.playback.audio_language != "auto" {
            cmd.arg(format!("--alang={}", cfg.playback.audio_language));
        }
        cmd.arg(format!(
            "--slang={}",
            if cfg.playback.subtitle_language == "auto" {
                "en,eng,en-US,en-GB"
            } else {
                &cfg.playback.subtitle_language
            }
        ));
        if cfg.playback.use_user_mpv_config {
            // User MPV mode: Let user's ~/.config/mpv/mpv.conf and input.conf control vo, hwdec, shaders, scripts
        } else {
            // Dedicated yute profile mode
            if let Some(plan) = &intel_plan {
                // Dedicated profile keeps Yute's input map and subtitle preferences;
                // never load the user's desktop MPV profile.
                plan.configure(&mut cmd);
                cmd.arg("--no-config")
                    .arg(format!(
                        "--input-conf={}",
                        self.profile.dir.join("input.conf").display()
                    ))
                    .args([
                        "--sub-auto=fuzzy",
                        "--sub-visibility=yes",
                        "--load-stats-overlay=no",
                    ]);
                if cfg.playback.subtitle_language == "auto" {
                    cmd.arg("--slang=en,eng,en-US,en-GB");
                }
                if !cfg.playback.osd_bar {
                    cmd.arg("--osc=no");
                }
            } else {
                cmd.arg(format!("--config-dir={}", self.profile.dir.display()))
                    .arg(format!("--hwdec={hwdec}"))
                    .arg("--vo=gpu-next");
                // Keep the known dedicated helper scripts, never auto-load a second
                // SponsorBlock implementation or an unselected chat script.
                cmd.arg("--load-scripts=no");
                for name in ["quality-menu.lua", "reload.lua"] {
                    let script = self.profile.dir.join("scripts").join(name);
                    if script.is_file() {
                        cmd.arg(format!("--script={}", script.display()));
                    }
                }
            }
            let chat = self.profile.dir.join("scripts/youtube-chat.lua");
            if cfg.chat.mode == "script" && chat.is_file() {
                cmd.arg(format!("--script={}", chat.display()));
            }
            cmd.arg("--cache=yes")
                // Keep a bounded but generous seek cache. Large YouTube DASH
                // jumps otherwise discard almost everything and can sit waiting
                // on a fresh range request for far too long.
                .arg(format!(
                    "--demuxer-max-bytes={}MiB",
                    cfg.playback.stream_cache_mb()
                ))
                .arg(format!("--demuxer-max-back-bytes={}MiB", cfg.playback.stream_back_cache_mb()))
                .arg(format!(
                    "--cache-secs={}",
                    cfg.playback.stream_cache_seconds.clamp(5, 120)
                ))
                .arg(format!(
                    "--demuxer-readahead-secs={}",
                    cfg.playback.stream_cache_seconds.clamp(5, 120)
                ))
                .arg("--cache-pause=yes")
                .arg("--cache-pause-wait=0.5")
                .arg("--stream-buffer-size=1MiB")
                .arg("--network-timeout=12")
                .arg("--stream-lavf-o=reconnect=1,reconnect_on_network_error=1,reconnect_on_http_error=4xx,5xx,reconnect_streamed=1,reconnect_delay_max=2,reconnect_max_retries=6,reconnect_delay_total_max=12")
                .arg("--demuxer-seekable-cache=yes")
                .arg("--script-opts=osc-seekbarkeyframes=yes")
                .arg("--script-opts-append=mpv-youtube-chat-auto-load=no")
                .arg("--script-opts-append=youtube_chat-auto-load=no")
                .arg("--hr-seek=no");

            if !cfg.playback.osd_bar {
                // MPV's stock seekbar emits one seek per mouse-move while dragging.
                // On fragmented YouTube DASH this can wedge the demuxer indefinitely.
                // slimbottombar keeps the OSC transport controls but upstream disables
                // the draggable seekbar for this layout. Users can opt back into the
                // full stock seekbar with the existing MPV seekbar setting.
                cmd.arg("--script-opts-append=osc-layout=slimbottombar")
                    .arg("--osd-bar=no");
            }
        }

        if cfg.playback.mpris && !cfg.playback.use_user_mpv_config && !self.diagnostic {
            // Explicit opt-in: do not load all system/user scripts.
            if let Some(plugin) = [
                "/usr/lib/mpv-mpris/mpris.so",
                "/usr/lib64/mpv-mpris/mpris.so",
                "/etc/mpv/scripts/mpris.so",
            ]
            .iter()
            .find(|p| std::path::Path::new(p).is_file())
            {
                cmd.arg(format!("--script={plugin}"));
            }
        }

        if std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|p| p.join("node").is_file()))
        {
            cmd.arg("--ytdl-raw-options-append=js-runtimes=node");
        }
        if self.shorts_mode && !self.audio_only && !cfg.playback.use_user_mpv_config {
            // Bound the natural video aspect to a portrait-friendly window.
            // The compositor may override geometry when tiling/fullscreen.
            cmd.arg("--autofit=50%x90%");
        }
        if self.diagnostic {
            cmd.args([
                "--force-window=no",
                "--vo=null",
                "--ao=null",
                "--mute=yes",
                "--osc=no",
                "--osd-level=0",
                "--save-position-on-quit=no",
                "--msg-level=all=no",
            ]);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        // Start idle, subscribe to IPC events, then load. A fast initial file
        // can otherwise emit file-loaded before the IPC client connects.
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let helper_dir = tempfile::Builder::new().prefix("yute-mpv-").tempdir()?;
        let helper = helper_dir.path().join("helpers.lua");
        std::fs::write(&helper, include_str!("helpers.lua"))?;
        cmd.arg(format!("--script={}", helper.display()));
        let child = cmd.spawn().context("Failed to spawn mpv window")?;
        self.helper_dir = Some(helper_dir);
        self.attach_window_process(child, sock_path, url, &cfg.playback.resolved_ytdl_format())
    }

    fn attach_window_process(
        &mut self,
        child: Child,
        sock_path: PathBuf,
        url: &str,
        selector: &str,
    ) -> Result<()> {
        self.child_process = Some(child);
        self.current_sock_path = Some(sock_path.clone());
        // Each launch owns its status channel and running flag. A terminating
        // IPC task must not overwrite a subsequent player's state.
        let (tx, rx) = channel(32);
        self.tx_status = tx;
        self.rx_status = rx;
        self.is_playing = Arc::new(AtomicBool::new(true));
        self.status = PlaybackStatus {
            is_alive: true,
            ..Default::default()
        };

        let ipc = MpvIpc::start_with_engine(
            sock_path,
            self.tx_status.clone(),
            Arc::clone(&self.is_playing),
            if self.shorts_mode && !self.audio_only {
                self.network_engine
            } else {
                effective_engine(self.network_engine)
            },
            self.prefer_proxy_initial,
        )?;
        ipc.send(IpcCommand::SetProperty(
            "ytdl-format",
            serde_json::json!(selector),
        ))?;
        let start = self
            .current_video
            .as_ref()
            .and_then(VideoCard::resolved_resume_sec)
            .unwrap_or(0);
        if let Err(error) = ipc.send(IpcCommand::LoadFileWithStart(url.to_string(), start as f64)) {
            self.stop();
            return Err(error);
        }
        ipc.send(IpcCommand::DefineSubtitleBindings)?;
        ipc.send(IpcCommand::EnableSubtitleBindings)?;
        ipc.send(IpcCommand::DefinePlayerBindings)?;
        ipc.send(IpcCommand::EnablePlayerBindings)?;
        if self.shorts_mode {
            ipc.send(IpcCommand::DefineShortsBindings)?;
            ipc.send(IpcCommand::EnableShortsBindings)?;
        }
        self.ipc = Some(ipc);

        Ok(())
    }

    pub fn poll_updates(&mut self) -> bool {
        let mut updated = false;
        while let Ok(st) = self.rx_status.try_recv() {
            self.status = st;
            updated = true;
        }

        if let Some(ref mut child) = self.child_process {
            if let Ok(Some(exit)) = child.try_wait() {
                if !exit.success() && self.status.playback_error.is_none() {
                    self.status.playback_error = Some(format!("MPV exited with {exit}"));
                }
                self.ipc = None;
                self.child_process = None;
                self.is_playing.store(false, Ordering::SeqCst);
                self.status.is_alive = false;
                if let Some(sock) = self.current_sock_path.take() {
                    let _ = std::fs::remove_file(sock);
                }
                updated = true;
            }
        }

        updated
    }

    pub fn send_command(&self, cmd: IpcCommand) {
        if let Some(ref ipc) = self.ipc {
            let _ = ipc.send(cmd);
        }
    }

    pub fn attach_english_caption(&mut self, text: &str) -> Result<()> {
        use std::io::Write;
        anyhow::ensure!(text.len() <= 512 * 1024, "Caption too large");
        let mut file = tempfile::Builder::new()
            .prefix("yute-caption-")
            .suffix(".vtt")
            .tempfile()?;
        file.write_all(text.as_bytes())?;
        let path = file
            .path()
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid caption path"))?
            .to_owned();
        self.ipc
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Player closed"))?
            .send(IpcCommand::AddSubtitle(path))?;
        self.send_command(IpcCommand::SetProperty(
            "sub-visibility",
            serde_json::json!(true),
        ));
        self.caption_file = Some(file);
        Ok(())
    }

    pub fn toggle_stats(&self) {
        self.send_command(IpcCommand::ToggleStats);
    }

    pub fn stop_playback(&mut self) {
        self.caption_file = None;
        if let Some(ref ipc) = self.ipc {
            let _ = ipc.send(IpcCommand::Stop);
        }
        self.current_video = None;
        self.status.file_loaded = false;
        self.status.eof_reached = false;
        self.status.loaded_source = None;
        self.status.subtitle_tracks.clear();
        self.status.time_pos = 0.0;
        self.status.paused = true;
    }

    pub fn stop(&mut self) {
        self.caption_file = None;
        self.ipc = None;
        if let Some(ref mut child) = self.child_process {
            #[cfg(unix)]
            {
                let pid = child.id();
                let _ = std::process::Command::new("kill")
                    .arg("-15")
                    .arg(format!("-{}", pid))
                    .status();
                std::thread::sleep(std::time::Duration::from_millis(50));
                let _ = std::process::Command::new("kill")
                    .arg("-9")
                    .arg(format!("-{}", pid))
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
            self.child_process = None;
        }
        self.is_playing.store(false, Ordering::SeqCst);
        self.status = PlaybackStatus::default();
        while self.rx_status.try_recv().is_ok() {}

        if let Some(sock) = self.current_sock_path.take() {
            let _ = std::fs::remove_file(sock);
        }
        self.helper_dir = None;
    }
}

#[cfg(test)]
mod tests;
