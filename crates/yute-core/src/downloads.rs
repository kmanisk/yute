//! Argument-only, anonymous yt-dlp jobs. No account secrets enter this process.
use crate::config::{resolve_path, Config, DownloadConfig};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::mpsc::UnboundedSender,
};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Video(Option<u32>),
    Exact(String),
    Audio(String),
}
/// Parse a command before starting a job. Invalid quality must never mean best.
pub fn parse_mode(input: &str, config: &Config) -> Result<(bool, Mode)> {
    let mut words = input.split_whitespace().collect::<Vec<_>>();
    let playlist = words.first() == Some(&"playlist");
    if playlist {
        words.remove(0);
    }
    let mode = match words.as_slice() {
        ["video"] => Mode::Video(parse_quality(&config.downloads.video_quality)?),
        ["video", quality] => Mode::Video(parse_quality(quality)?),
        ["audio"] => Mode::Audio(config.downloads.audio_mode.clone()),
        ["audio", kind] => Mode::Audio((*kind).into()),
        _ => bail!(
            "Usage: :download [playlist] video [720p|best] | audio [best|opus|aac|mp3|flac|m4a]"
        ),
    };
    if let Mode::Audio(kind) = &mode {
        if !matches!(
            kind.as_str(),
            "best" | "opus" | "aac" | "mp3" | "flac" | "m4a"
        ) {
            bail!("Unknown audio mode; choose best, opus, aac, mp3, flac or m4a");
        }
    }
    Ok((playlist, mode))
}
fn parse_quality(value: &str) -> Result<Option<u32>> {
    if value == "best" {
        return Ok(None);
    }
    let height = value.strip_suffix('p').unwrap_or(value).parse::<u32>();
    match height {
        Ok(height @ 1..=8640) => Ok(Some(height)),
        _ => bail!("Invalid video quality; use a resolution such as 720p or best"),
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub url: String,
    pub playlist: bool,
    pub mode: Mode,
    pub ffmpeg: bool,
}
/// Last explicitly requested download. This contains no authentication material.
/// Running records survive a crash and are explicitly resumed, never auto-started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadPhase {
    Running,
    Paused,
    Failed,
    Complete,
    Abandoned,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    #[serde(default)]
    pub queue_ticket: Option<String>,
    pub request: Request,
    pub video_id: String,
    pub exact_height: Option<u32>,
    pub options: DownloadConfig,
    pub preferred_codec: String,
    pub phase: DownloadPhase,
}

impl Checkpoint {
    const MAX_BYTES: u64 = 32 * 1024;

    pub fn path(namespace: &str) -> Result<std::path::PathBuf> {
        anyhow::ensure!(
            namespace.len() == 24 && namespace.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid account namespace"
        );
        Ok(crate::config::state_dir().join(format!("download-last-{namespace}.json")))
    }

    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.queue_ticket.as_ref().is_none_or(|id| !id.is_empty()
                && id.len() <= 96
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
            "Invalid queue ticket"
        );
        let url = reqwest::Url::parse(&self.request.url)?;
        anyhow::ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("www.youtube.com")
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && matches!(url.path(), "/watch" | "/playlist")
                && url.fragment().is_none(),
            "Download checkpoints support canonical YouTube URLs only"
        );
        let valid_id = |s: &str| {
            !s.is_empty()
                && s.len() <= 160
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        let mut has_video = false;
        let mut has_list = false;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "v" if !has_video && value.len() == 11 && valid_id(&value) => has_video = true,
                "list" if !has_list && valid_id(&value) => has_list = true,
                _ => bail!("Invalid download URL parameters"),
            }
        }
        anyhow::ensure!(
            if self.request.playlist {
                has_list
            } else {
                has_video && !has_list
            },
            "Invalid download identity"
        );
        anyhow::ensure!(valid_id(&self.video_id), "Invalid download item identity");
        if let Some(h) = self.exact_height {
            anyhow::ensure!(
                !self.request.playlist && self.video_id.len() == 11 && (1..=8640).contains(&h),
                "Invalid exact quality"
            );
        }
        match &self.request.mode {
            Mode::Video(Some(h)) => anyhow::ensure!((1..=8640).contains(h), "Invalid quality"),
            Mode::Exact(selector) => anyhow::ensure!(
                !selector.is_empty()
                    && selector.len() <= 512
                    && !selector.chars().any(char::is_control),
                "Invalid format selector"
            ),
            Mode::Audio(kind) => anyhow::ensure!(
                matches!(
                    kind.as_str(),
                    "best" | "opus" | "aac" | "mp3" | "flac" | "m4a"
                ),
                "Invalid audio mode"
            ),
            Mode::Video(None) => {}
        }
        anyhow::ensure!(
            std::path::Path::new(&self.options.directory).is_absolute()
                && self.options.directory.len() <= 4096
                && !self.options.directory.chars().any(char::is_control),
            "Invalid download directory"
        );
        anyhow::ensure!(
            self.preferred_codec.len() <= 32 && !self.preferred_codec.chars().any(char::is_control),
            "Invalid codec preference"
        );
        Ok(())
    }

    pub fn load(path: &std::path::Path) -> Result<Option<Self>> {
        use std::io::Read;
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        anyhow::ensure!(
            meta.is_file() && meta.len() <= Self::MAX_BYTES,
            "Invalid download checkpoint"
        );
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(Self::MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() as u64 <= Self::MAX_BYTES,
            "Oversized download checkpoint"
        );
        let record: Self = serde_json::from_slice(&bytes)?;
        record.validate()?;
        Ok(Some(record))
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        self.validate()?;
        let data = serde_json::to_vec(self)?;
        anyhow::ensure!(
            data.len() as u64 <= Self::MAX_BYTES,
            "Oversized download checkpoint"
        );
        crate::credentials::atomic_write(path, &data)
    }

    pub fn retryable(&self) -> bool {
        !matches!(
            self.phase,
            DownloadPhase::Complete | DownloadPhase::Abandoned
        )
    }
}

/// Bounded FIFO of pending requests. A request moves to the active checkpoint
/// before removal from this queue, so interruption cannot silently lose it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PendingQueue {
    entries: Vec<Checkpoint>,
}
impl PendingQueue {
    const LIMIT: usize = 128;
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    pub fn path(namespace: &str) -> Result<std::path::PathBuf> {
        Checkpoint::path(namespace)?;
        Ok(crate::config::state_dir().join(format!("download-queue-{namespace}.json")))
    }
    pub fn load(path: &std::path::Path) -> Result<Self> {
        use std::io::Read;
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        anyhow::ensure!(
            meta.is_file() && meta.len() <= Self::MAX_BYTES,
            "Invalid download queue"
        );
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(Self::MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() as u64 <= Self::MAX_BYTES, "Oversized queue");
        let queue: Self = serde_json::from_slice(&bytes)?;
        queue.validate()?;
        Ok(queue)
    }
    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.entries.len() <= Self::LIMIT,
            "Download queue limit reached"
        );
        for record in &self.entries {
            record.validate()?;
            anyhow::ensure!(
                record.phase == DownloadPhase::Paused,
                "Invalid pending phase"
            );
        }
        Ok(())
    }
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        anyhow::ensure!(bytes.len() as u64 <= Self::MAX_BYTES, "Oversized queue");
        crate::credentials::atomic_write(path, &bytes)
    }
    pub fn entries(&self) -> &[Checkpoint] {
        &self.entries
    }
    fn new_ticket() -> String {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!(
            "{now:x}-{:x}-{:x}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )
    }

    /// Recover a crash after the active checkpoint was saved but before the
    /// corresponding pending head was removed. Old checkpoints have no ticket.
    pub fn reconcile_active(&mut self, active: Option<&Checkpoint>) -> bool {
        let ticket = active.and_then(|r| r.queue_ticket.as_ref());
        if ticket.is_some() && self.entries.first().and_then(|r| r.queue_ticket.as_ref()) == ticket
        {
            self.entries.remove(0);
            true
        } else {
            false
        }
    }

    /// Persist the assigned ticket before launching, including legacy queues.
    pub fn prepare_head(&mut self) -> Option<Checkpoint> {
        let head = self.entries.first_mut()?;
        if head.queue_ticket.is_none() {
            head.queue_ticket = Some(Self::new_ticket());
        }
        Some(head.clone())
    }

    pub fn push(&mut self, mut record: Checkpoint) -> Result<()> {
        record.validate()?;
        anyhow::ensure!(self.entries.len() < Self::LIMIT, "Download queue is full");
        record.phase = DownloadPhase::Paused;
        anyhow::ensure!(
            !self
                .entries
                .iter()
                .any(|r| r.request.url == record.request.url
                    && r.request.mode == record.request.mode
                    && r.options.directory == record.options.directory
                    && r.exact_height == record.exact_height),
            "Already queued"
        );
        record.queue_ticket = Some(Self::new_ticket());
        self.entries.push(record);
        Ok(())
    }
    pub fn remove(&mut self, index: usize) -> Result<()> {
        anyhow::ensure!(
            index > 0 && index <= self.entries.len(),
            "Queue item not found"
        );
        self.entries.remove(index - 1);
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub item: Option<u32>,
    pub total: Option<u32>,
    pub percent: String,
    pub speed_bytes_per_sec: Option<f64>,
    pub eta_seconds: Option<u64>,
    pub completed: u32,
    pub failed: u32,
}
pub fn video_selector(height: Option<u32>) -> String {
    height
        .map(|n| format!("bestvideo[height<={n}]+bestaudio/best[height<={n}]"))
        .unwrap_or_else(|| "bestvideo+bestaudio/best".into())
}
pub fn command(request: &Request, config: &Config) -> Result<tokio::process::Command> {
    let mut cmd = tokio::process::Command::new("yt-dlp");
    cmd.kill_on_drop(true).args([
        "--ignore-config",
        "--js-runtimes",
        "node",
        "--no-simulate",
        "--restrict-filenames",
        "--newline",
        "--progress",
        "--no-warnings",
        "--no-overwrites",
        "--socket-timeout",
        "10",
        "--retries",
        "2",
    ]);
    let selector = match &request.mode {
        Mode::Video(h) => video_selector(*h),
        Mode::Exact(s) => s.clone(),
        Mode::Audio(kind) => match kind.as_str() {
            "opus" => "bestaudio[acodec=opus]/bestaudio".into(),
            "aac" => "bestaudio[acodec^=mp4a]/bestaudio".into(),
            "best" => "bestaudio".into(),
            "mp3" | "flac" | "m4a" => {
                if !request.ffmpeg {
                    bail!("ffmpeg is required for audio conversion");
                }
                cmd.args(["--extract-audio", "--audio-format", kind]);
                if kind == "mp3" {
                    cmd.args(["--audio-quality", "320K"]);
                }
                "bestaudio/best".into()
            }
            _ => bail!("Unknown audio download mode"),
        },
    };
    cmd.arg("--format")
        .arg(selector)
        .arg("--paths")
        .arg(resolve_path(&config.downloads.directory));
    if request.playlist {
        cmd.args(["--yes-playlist", "--ignore-errors"]);
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| resolve_path("~/.local/state"))
            .join("yute");
        use sha2::{Digest, Sha256};
        let archive = hex::encode(Sha256::digest(
            format!("{}:{:?}", request.url, request.mode).as_bytes(),
        ));
        cmd.arg("--download-archive")
            .arg(state.join(format!("download-archive-{}.txt", &archive[..16])));
        cmd.args(["--output",if config.downloads.playlist_subdirectories{"%(playlist_title|Playlist).120B/%(playlist_index)02d - %(title).160B [%(id)s].%(ext)s"}else{"%(playlist_index)02d - %(title).160B [%(id)s].%(ext)s"}]);
    } else {
        cmd.args([
            "--no-playlist",
            "--output",
            "%(title).160B [%(id)s].%(ext)s",
        ]);
    }
    if config.downloads.keep_partial {
        cmd.args(["--continue", "--part"]);
    } else {
        cmd.arg("--no-part");
    }
    if config.downloads.write_metadata {
        cmd.arg("--write-info-json");
    }
    if config.downloads.write_thumbnail {
        cmd.arg("--write-thumbnail");
    }
    if config.downloads.write_subtitles {
        cmd.arg("--write-subs");
    }
    cmd.args([
        "--progress-template",
        "download:YUTE_PROGRESS:%(info.playlist_index)s:%(info.n_entries)s:%(progress)j",
        "--print",
        "after_move:YUTE_DONE",
    ]);
    cmd.arg("--")
        .arg(&request.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(cmd)
}
pub async fn run(
    request: Request,
    config: Config,
    updates: UnboundedSender<Progress>,
) -> Result<Progress> {
    tokio::fs::create_dir_all(resolve_path(&config.downloads.directory)).await?;
    if request.playlist {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| resolve_path("~/.local/state"))
            .join("yute");
        tokio::fs::create_dir_all(state).await?;
    }
    run_command(command(&request, &config)?, updates).await
}
/// Shared process layer also permits deterministic fake-process tests.
pub async fn run_command(
    mut command: tokio::process::Command,
    updates: UnboundedSender<Progress>,
) -> Result<Progress> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.as_std_mut().process_group(0);
    }
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|_| anyhow::anyhow!("Cannot start yt-dlp; run yute doctor"))?;
    let mut group = DownloadProcessGroup(child.id());
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut err = BufReader::new(child.stderr.take().unwrap()).lines();
    let (mut stdout_open, mut stderr_open) = (true, true);
    let mut progress = Progress::default();
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
    while stdout_open || stderr_open {
        let line = tokio::select! {line=out.next_line(),if stdout_open=>{let line=line?;if line.is_none(){stdout_open=false;}line},line=err.next_line(),if stderr_open=>{let line=line?;if line.is_none(){stderr_open=false;}line}};
        if let Some(line) = line {
            update_progress(&mut progress, &line);
            if last.elapsed() >= std::time::Duration::from_millis(500) {
                let _ = updates.send(progress.clone());
                last = std::time::Instant::now();
            }
        }
    }
    let status = child.wait().await?;
    group.0 = None;
    if !status.success() {
        if progress.completed == 0 {
            bail!("yt-dlp exited with {}; check access, network, disk space and ffmpeg (private stderr suppressed)",status);
        }
        // A partial playlist may exit nonzero without printing an ERROR line.
        progress.failed = progress.failed.max(1);
    }
    Ok(progress)
}
struct DownloadProcessGroup(Option<u32>);
impl Drop for DownloadProcessGroup {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(id) = self
            .0
            .and_then(|id| i32::try_from(id).ok())
            .filter(|id| *id > 0)
        {
            // The child was made leader of its own group before exec. Kill its
            // descendants too, including an ffmpeg merge/conversion on cancellation.
            unsafe {
                libc::kill(-id, libc::SIGKILL);
            }
        }
    }
}
pub fn update_progress(progress: &mut Progress, line: &str) {
    if line == "YUTE_DONE" {
        progress.completed += 1;
    }
    if line.starts_with("ERROR:") {
        progress.failed += 1;
    }
    if let Some(body) = line.strip_prefix("YUTE_PROGRESS:") {
        let mut parts = body.splitn(3, ':');
        progress.item = parts.next().and_then(|v| v.parse().ok());
        progress.total = parts.next().and_then(|v| v.parse().ok());
        if let Some(value) = parts
            .next()
            .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
        {
            progress.speed_bytes_per_sec = value["speed"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0);
            progress.eta_seconds = value["eta"].as_u64();
            let downloaded = value["downloaded_bytes"].as_f64();
            let total = value["total_bytes"]
                .as_f64()
                .or_else(|| value["total_bytes_estimate"].as_f64());
            if let (Some(n), Some(d)) = (downloaded, total) {
                if d > 0. {
                    progress.percent = format!("{:.0}%", (100. * n / d).clamp(0., 100.));
                }
            }
        }
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;
    fn record() -> Checkpoint {
        Checkpoint {
            queue_ticket: None,
            request: Request {
                url: "https://www.youtube.com/watch?v=abcdefghijk".into(),
                playlist: false,
                mode: Mode::Video(Some(1080)),
                ffmpeg: true,
            },
            video_id: "abcdefghijk".into(),
            exact_height: Some(1080),
            options: DownloadConfig {
                directory: "/tmp/yute-fixture".into(),
                ..Default::default()
            },
            preferred_codec: "auto".into(),
            phase: DownloadPhase::Running,
        }
    }
    #[test]
    fn pending_queue_persists_order_rejects_duplicates_and_removes_by_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let mut queue = PendingQueue::load(&path).unwrap();
        queue.push(record()).unwrap();
        assert!(queue.push(record()).is_err());
        let mut second = record();
        second.request.mode = Mode::Audio("opus".into());
        second.exact_height = None;
        queue.push(second).unwrap();
        queue.save(&path).unwrap();
        let mut queue = PendingQueue::load(&path).unwrap();
        assert_eq!(queue.entries()[0].request.mode, Mode::Video(Some(1080)));
        assert_eq!(queue.entries()[1].request.mode, Mode::Audio("opus".into()));
        assert!(queue.remove(0).is_err());
        queue.remove(1).unwrap();
        queue.save(&path).unwrap();
        assert_eq!(PendingQueue::load(&path).unwrap().entries().len(), 1);
    }

    #[test]
    fn pending_handoff_recovers_only_matching_ticket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.json");
        let active_path = dir.path().join("active.json");
        let mut queue = PendingQueue::default();
        queue.push(record()).unwrap();
        let mut second = record();
        second.request.mode = Mode::Audio("opus".into());
        second.exact_height = None;
        queue.push(second).unwrap();
        let mut active = queue.prepare_head().unwrap();
        queue.save(&path).unwrap();
        active.phase = DownloadPhase::Running;
        active.save(&active_path).unwrap();
        let mut queue = PendingQueue::load(&path).unwrap();
        assert!(queue.reconcile_active(Checkpoint::load(&active_path).unwrap().as_ref()));
        assert_eq!(queue.entries().len(), 1);
        assert!(!queue.reconcile_active(Some(&active)));
        assert!(!queue.reconcile_active(Some(&record())));
        assert_ne!(
            queue.prepare_head().unwrap().queue_ticket,
            active.queue_ticket
        );
    }

    #[test]
    fn checkpoint_round_trip_and_resume_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download.json");
        assert!(Checkpoint::load(&path).unwrap().is_none());
        let mut r = record();
        r.save(&path).unwrap();
        let loaded = Checkpoint::load(&path).unwrap().unwrap();
        assert!(loaded.retryable());
        assert_eq!(loaded.options.directory, r.options.directory);
        assert_eq!(loaded.exact_height, Some(1080));
        assert_eq!(loaded.request.mode, r.request.mode);
        r.phase = DownloadPhase::Complete;
        r.save(&path).unwrap();
        assert!(!Checkpoint::load(&path).unwrap().unwrap().retryable());
    }
    #[test]
    fn rejects_untrusted_urls_and_malformed_checkpoints() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download.json");
        let mut r = record();
        r.request.url = "https://example.org/watch?v=abcdefghijk".into();
        assert!(r.save(&path).is_err());
        assert!(Checkpoint::path("../bad").is_err());
        std::fs::write(&path, b"not json").unwrap();
        assert!(Checkpoint::load(&path).is_err());
    }
    #[test]
    fn progress_contains_speed_and_eta() {
        let mut p = Progress::default();
        update_progress(
            &mut p,
            r#"YUTE_PROGRESS:1:1:{"downloaded_bytes":10,"total_bytes":20,"speed":1048576,"eta":9}"#,
        );
        assert_eq!(p.percent, "50%");
        assert_eq!(p.speed_bytes_per_sec, Some(1048576.0));
        assert_eq!(p.eta_seconds, Some(9));
    }
}
