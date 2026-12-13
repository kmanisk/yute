use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub backend: BackendConfig,
    #[serde(default)]
    pub api: ApiConfig,
    #[serde(default)]
    pub grid: GridConfig,
    #[serde(default)]
    pub content: ContentConfig,
    #[serde(default)]
    pub playback: PlaybackConfig,
    #[serde(default)]
    pub chat: ChatConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub thumbnails: ThumbnailConfig,
    #[serde(default)]
    pub local: LocalConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub text: TextConfig,
    #[serde(default)]
    pub search: SearchConfig,
    #[serde(default)]
    pub downloads: DownloadConfig,
    #[serde(default)]
    pub keys: KeyConfig,
}

impl Config {
    pub fn strip_emoji(&self) -> bool {
        self.ui.strip_emoji || self.general.strip_emoji
    }

    pub fn icons(&self) -> &str {
        self.ui.icons.as_deref().unwrap_or(&self.general.icons)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiConfig {
    #[serde(default)]
    pub icons: Option<String>,
    #[serde(default)]
    pub strip_emoji: bool,
    #[serde(default = "auto_mode")]
    pub action_bar: String,
    #[serde(default)]
    pub sidebar_channels: bool,
    /// Vim-style context kept above/below the selected row when possible.
    #[serde(default = "default_scrolloff")]
    pub scrolloff: u16,
    /// Initial sidebar policy: show, hide, or restore the last explicit user state.
    #[serde(default = "default_sidebar_at_launch")]
    pub sidebar_at_launch: String,
    /// Subscription channel strip: on, compact, or off.
    #[serde(default = "default_subscriptions_strip")]
    pub subscriptions_strip: String,
    /// Ask before q quits from Home. Other routes keep q unbound by default.
    pub confirm_quit: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyConfig {
    /// Configurable two-key or modified-key aliases. Examples: "space e", "alt-e".
    pub sidebar: String,
    pub sidebar_alt: String,
    pub copy_url: String,
    pub center: String,
    pub quit: String,
    /// Extra Alt-letter aliases for named safe actions.
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// Explicit normal/watch single-character overrides.
    pub normal: std::collections::BTreeMap<String, String>,
    pub watch: std::collections::BTreeMap<String, String>,
}

impl Default for KeyConfig {
    fn default() -> Self {
        Self {
            sidebar: "space e".into(),
            sidebar_alt: "alt-e".into(),
            copy_url: "yy".into(),
            center: "zz".into(),
            quit: String::new(),
            shortcuts: Default::default(),
            normal: Default::default(),
            watch: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    #[serde(default)]
    pub start_anonymous: bool,
    pub graphics: String,
    pub icons: String,
    pub theme: String,
    #[serde(default = "dark_theme")]
    pub theme_dark: String,
    #[serde(default = "light_theme")]
    pub theme_light: String,
    pub mouse: bool,
    pub stop_mpv_on_quit: bool,
    #[serde(default)]
    pub strip_emoji: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            start_anonymous: false,
            graphics: "auto".to_string(),
            icons: "auto".to_string(),
            theme: "terminal".to_string(),
            theme_dark: dark_theme(),
            theme_light: light_theme(),
            mouse: false,
            stop_mpv_on_quit: true,
            strip_emoji: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendConfig {
    #[serde(default = "default_auth")]
    pub auth: String,
    #[serde(default = "default_client")]
    pub client: String,
    pub order: Vec<String>,
    pub cookies_file: String,
    pub cookies_from_browser: String,
    #[serde(default = "default_client_name")]
    pub client_name: String,
    #[serde(default = "default_client_version")]
    pub client_version: String,
    pub hl: String,
    pub gl: String,
}

fn default_auth() -> String {
    "guest".to_string()
}

fn default_client() -> String {
    "tv".to_string()
}

fn default_client_name() -> String {
    "TVHTML5".to_string()
}

fn default_client_version() -> String {
    "7.20260901.15.00".to_string()
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            auth: default_auth(),
            client: default_client(),
            order: vec!["innertube".to_string(), "ytdlp".to_string()],
            cookies_file: "~/.config/yute/cookies.txt".to_string(),
            cookies_from_browser: String::new(),
            client_name: default_client_name(),
            client_version: default_client_version(),
            hl: "en".to_string(),
            gl: "IN".to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApiConfig {
    pub key: String,
    pub oauth_client_id: String,
    pub oauth_client_secret: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShortsVisibility {
    #[default]
    Hide,
    Show,
    Never,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MembersVisibility {
    #[default]
    Show,
    Dim,
    Hide,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ContentConfig {
    #[serde(default)]
    pub shorts: ShortsVisibility,
    #[serde(default)]
    pub members: MembersVisibility,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GridConfig {
    #[serde(default = "default_columns")]
    pub columns: u16,
    pub min_card_width: u16,
    #[serde(default = "default_show_shorts")]
    pub show_shorts: bool,
    pub sidebar_expanded: bool,
    #[serde(default = "default_grid_density")]
    pub density: String,
    #[serde(default = "default_card_avatars")]
    pub card_avatars: String,
}

fn default_columns() -> u16 {
    0
}

fn default_show_shorts() -> bool {
    true
}

fn default_grid_density() -> String {
    "auto".into()
}

fn default_card_avatars() -> String {
    "auto".into()
}

impl Default for GridConfig {
    fn default() -> Self {
        Self {
            columns: 0,
            min_card_width: 30,
            show_shorts: true,
            sidebar_expanded: false,
            density: default_grid_density(),
            card_avatars: default_card_avatars(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    #[serde(default = "auto_mode")]
    pub network_engine: String,
    pub default_quality: String,
    pub preferred_codec: String,
    /// Prefer the highest available bitrate after resolution and frame rate.
    pub enhanced_bitrate: bool,
    pub prefer_original_audio: bool,
    /// Fetch audio-only representations for ordinary direct MPV playback.
    pub audio_only: bool,
    pub remember_channel_speed: bool,
    pub channel_speeds: std::collections::BTreeMap<String, f64>,
    pub preferred_audio_codec: String,
    pub audio_language: String,
    pub subtitle_language: String,
    pub use_user_mpv_config: bool,
    pub mpris: bool,
    pub adaptive_buffering: bool,
    pub ytdl_format: String,
    #[serde(default = "default_max_resolution")]
    pub max_resolution: String,
    #[serde(default = "default_hwdec")]
    pub hwdec: String,
    #[serde(default = "default_osd_bar")]
    pub osd_bar: bool,
    #[serde(default = "default_stream_cache")]
    pub stream_cache_seconds: u16,
    pub mark_watched: bool,
    pub autoplay: bool,
    /// Shorts repeat unless explicitly configured to advance.
    pub shorts_autoplay: bool,
    /// Number of upcoming Shorts whose initial media bytes may be cached.
    pub shorts_preload: u8,
}

fn default_stream_cache() -> u16 {
    20
}

fn default_max_resolution() -> String {
    "1080p".to_string()
}

fn default_hwdec() -> String {
    "auto-safe".to_string()
}

fn default_osd_bar() -> bool {
    false
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            network_engine: auto_mode(),
            default_quality: "best".into(),
            preferred_codec: "auto".into(),
            enhanced_bitrate: true,
            prefer_original_audio: true,
            audio_only: false,
            remember_channel_speed: true,
            channel_speeds: Default::default(),
            preferred_audio_codec: "auto".into(),
            audio_language: "auto".into(),
            subtitle_language: "en".into(),
            use_user_mpv_config: false,
            mpris: false,
            adaptive_buffering: false,
            ytdl_format: "bestvideo[height<=1080]+bestaudio/best[height<=1080]".to_string(),
            max_resolution: "1080p".to_string(),
            hwdec: "auto-safe".to_string(),
            osd_bar: false,
            stream_cache_seconds: default_stream_cache(),
            mark_watched: true,
            autoplay: true,
            shorts_autoplay: false,
            shorts_preload: 2,
        }
    }
}

impl PlaybackConfig {
    /// Bounded memory budget paired with the selected readahead horizon.
    pub fn stream_cache_mb(&self) -> u16 {
        match self.stream_cache_seconds {
            0..=10
                if matches!(self.hwdec.as_str(), "intel-vaapi" | "auto")
                    && !self.use_user_mpv_config =>
            {
                48
            }
            0..=10 => 32,
            11..=20 => 64,
            21..=30 => 96,
            31..=45 => 128,
            46..=60 => 256,
            61..=90 => 384,
            _ => 512,
        }
    }

    pub fn stream_back_cache_mb(&self) -> u16 {
        if matches!(self.hwdec.as_str(), "intel-vaapi" | "auto")
            && !self.use_user_mpv_config
            && self.stream_cache_seconds <= 10
        {
            return 8;
        }
        (self.stream_cache_mb() / 4).clamp(8, 64)
    }

    /// Manual selectors remain untouched. No extra resolver process is needed:
    /// MPV passes this sort order to its existing yt-dlp hook.
    pub fn audio_only_enabled(&self) -> bool {
        self.audio_only && self.network_engine != "proxy" && self.max_resolution != "manual"
    }

    pub fn enhanced_format_sort(&self) -> Option<&'static str> {
        (self.enhanced_bitrate
            && self.max_resolution != "manual"
            && self.network_engine != "proxy"
            && !self.audio_only_enabled())
        .then_some("lang,res,fps,br")
    }

    /// Unknown or malformed channel IDs are never persisted.
    pub fn channel_speed(&self, channel: Option<&str>) -> f64 {
        if !self.remember_channel_speed {
            return 1.0;
        }
        channel
            .and_then(|id| self.channel_speeds.get(id))
            .copied()
            .filter(|s| s.is_finite() && (0.25..=4.0).contains(s))
            .unwrap_or(1.0)
    }

    pub fn remember_speed(&mut self, channel: Option<&str>, speed: f64) -> bool {
        let Some(id) = channel.filter(|id| {
            id.starts_with("UC")
                && id.len() == 24
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }) else {
            return false;
        };
        if !self.remember_channel_speed || !speed.is_finite() || !(0.25..=4.0).contains(&speed) {
            return false;
        }
        if speed == 1.0 {
            return self.channel_speeds.remove(id).is_some();
        }
        if self.channel_speeds.get(id) == Some(&speed) {
            return false;
        }
        if !self.channel_speeds.contains_key(id) && self.channel_speeds.len() >= 256 {
            self.channel_speeds.pop_first();
        }
        self.channel_speeds.insert(id.to_owned(), speed);
        true
    }

    pub fn resolution_ceiling(&self) -> Option<u32> {
        let maximum = self
            .max_resolution
            .trim_end_matches('p')
            .parse::<u32>()
            .ok();
        let requested = self
            .default_quality
            .trim_end_matches('p')
            .parse::<u32>()
            .ok();
        match (maximum, requested) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn resolved_ytdl_format(&self) -> String {
        if self.max_resolution == "manual" {
            return self.ytdl_format.clone();
        }
        let filter = self
            .resolution_ceiling()
            .map(|h| format!("[height<={h}]"))
            .unwrap_or_default();
        let audio = match self.preferred_audio_codec.as_str() {
            "opus" => "bestaudio[acodec=opus]/bestaudio",
            "aac" => "bestaudio[acodec^=mp4a]/bestaudio",
            _ => "bestaudio",
        };
        // Original language takes priority over codec where the extractor
        // exposes language_preference. Unknown metadata retains normal fallback.
        let original = if self.prefer_original_audio && self.audio_language == "auto" {
            let preferred = match self.preferred_audio_codec.as_str() {
                "opus" => "bestaudio[language_preference>=10][acodec=opus]/",
                "aac" => "bestaudio[language_preference>=10][acodec^=mp4a]/",
                _ => "",
            };
            format!("{preferred}bestaudio[language_preference>=10]/{audio}")
        } else {
            audio.to_owned()
        };
        let audio = original.as_str();
        if self.audio_only_enabled() {
            return format!("{audio}/best{filter}");
        }
        let base = if audio == "bestaudio" {
            format!("bestvideo{filter}+bestaudio/best{filter}")
        } else {
            format!("bestvideo{filter}+({audio})/best{filter}")
        };
        if self.enhanced_format_sort().is_some() {
            return base;
        }
        let codec = match self.preferred_codec.as_str() {
            "av1" => Some("av01"),
            "vp9" => Some("vp9"),
            "h264" => Some("avc"),
            _ => None,
        };
        codec
            .map(|codec| format!("bestvideo{filter}[vcodec^={codec}]+({audio})/{base}"))
            .unwrap_or(base)
    }
}

#[cfg(test)]
mod playback_quality_tests {
    use super::PlaybackConfig;

    #[test]
    fn enhanced_quality_keeps_ceiling_and_audio_preference() {
        let mut config = PlaybackConfig {
            max_resolution: "1080p".into(),
            default_quality: "1440p".into(),
            preferred_codec: "av1".into(),
            preferred_audio_codec: "opus".into(),
            enhanced_bitrate: false,
            prefer_original_audio: false,
            ..Default::default()
        };
        assert!(config
            .resolved_ytdl_format()
            .contains("[vcodec^=av01]+(bestaudio[acodec=opus]/bestaudio)"));
        assert_eq!(config.enhanced_format_sort(), None);
        config.enhanced_bitrate = true;
        assert_eq!(config.enhanced_format_sort(), Some("lang,res,fps,br"));
        assert_eq!(
            config.resolved_ytdl_format(),
            "bestvideo[height<=1080]+(bestaudio[acodec=opus]/bestaudio)/best[height<=1080]"
        );
        config.max_resolution = "manual".into();
        config.ytdl_format = "137+140".into();
        assert_eq!(config.enhanced_format_sort(), None);
        assert_eq!(config.resolved_ytdl_format(), "137+140");
    }

    #[test]
    fn old_playback_config_defaults_to_enhanced_bitrate() {
        let config: PlaybackConfig = toml::from_str("max_resolution = \"720p\"").unwrap();
        assert!(config.enhanced_bitrate);
        assert_eq!(config.max_resolution, "720p");
        assert!(config
            .resolved_ytdl_format()
            .contains("language_preference>=10"));
        let mut config = config;
        config.network_engine = "proxy".into();
        assert_eq!(config.enhanced_format_sort(), None);
    }

    #[test]
    fn audio_only_preserves_language_and_codec_preferences_and_manual_override() {
        let mut config = PlaybackConfig {
            audio_only: true,
            preferred_audio_codec: "opus".into(),
            ..Default::default()
        };
        assert!(config.audio_only_enabled());
        let format = config.resolved_ytdl_format();
        assert!(format.starts_with("bestaudio[language_preference>=10][acodec=opus]"));
        assert!(!format.contains("bestvideo"));
        assert_eq!(config.enhanced_format_sort(), None);
        config.network_engine = "proxy".into();
        assert!(!config.audio_only_enabled());
        assert!(config.resolved_ytdl_format().contains("bestvideo"));
        config.max_resolution = "manual".into();
        config.ytdl_format = "137+140".into();
        assert_eq!(config.resolved_ytdl_format(), "137+140");
    }

    #[test]
    fn remembered_speed_is_bounded_and_channel_specific() {
        let mut config = PlaybackConfig::default();
        let id = "UC1234567890123456789012";
        assert!(config.remember_speed(Some(id), 1.5));
        assert_eq!(config.channel_speed(Some(id)), 1.5);
        assert_eq!(config.channel_speed(None), 1.0);
        assert!(!config.remember_speed(Some("invalid"), 2.0));
        assert!(!config.remember_speed(Some(id), f64::NAN));
        assert!(config.remember_speed(Some(id), 1.0));
        assert!(config.channel_speeds.is_empty());
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatConfig {
    pub mode: String,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            mode: "script".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ThumbnailConfig {
    pub cache_mb: u64,
    pub prefetch_pages: usize,
}
impl Default for ThumbnailConfig {
    fn default() -> Self {
        Self {
            cache_mb: 256,
            prefetch_pages: 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CacheConfig {
    pub max_mb: u64,
    pub home_ttl_min: u64,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            max_mb: 200,
            home_ttl_min: 15,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalConfig {
    pub dirs: Vec<String>,
}

pub fn resolve_path(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(p)
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(xdg).join("yute")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".config/yute")
    } else {
        PathBuf::from(".config/yute")
    }
}

pub fn state_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME") {
        PathBuf::from(xdg).join("yute")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".local/state/yute")
    } else {
        PathBuf::from(".local/state/yute")
    }
}

pub fn cache_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        PathBuf::from(xdg).join("yute")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".cache/yute")
    } else {
        PathBuf::from(".cache/yute")
    }
}

impl Config {
    pub fn load() -> Self {
        Self::load_checked().unwrap_or_default()
    }

    /// Diagnostic callers must not mistake malformed configuration for defaults.
    pub fn load_checked() -> anyhow::Result<Self> {
        let dir = config_dir();
        let preferred = dir.join("config.toml");
        let path = if preferred.exists() {
            preferred
        } else {
            resolve_path("~/.config/ytui/config.toml")
        };
        if !path.exists() {
            let mut cfg = Self::default();
            cfg.apply_env_overrides();
            return Ok(cfg);
        }
        let content = fs::read_to_string(&path)
            .map_err(|_| anyhow::anyhow!("Cannot read config.toml; check file permissions"))?;
        let mut cfg = Self::parse_checked(&content)?;
        if cfg.backend.auth == "cookies" {
            cfg.backend.auth = "tv_oauth".into();
        }
        if cfg.backend.cookies_file == "~/.config/ytui/cookies.txt"
            && dir.join("cookies.txt").exists()
        {
            cfg.backend.cookies_file = "~/.config/yute/cookies.txt".into();
        }
        cfg.apply_env_overrides();
        Ok(cfg)
    }
    fn apply_env_overrides(&mut self) {
        if let Ok(value) = std::env::var("YUTE_THEME") {
            if !value.trim().is_empty() {
                self.general.theme = value;
            }
        }
        if let Ok(value) = std::env::var("YUTE_GRAPHICS") {
            if !value.trim().is_empty() {
                self.general.graphics = value;
            }
        }
        if let Ok(value) = std::env::var("YUTE_DOWNLOAD_DIR") {
            if !value.trim().is_empty() {
                self.downloads.directory = value;
            }
        }
        if let Ok(value) = std::env::var("YUTE_SCROLLOFF") {
            if let Ok(value) = value.parse::<u16>() {
                self.ui.scrolloff = value.min(12);
            }
        }
        for (name, target) in [
            ("YUTE_KEY_SIDEBAR", &mut self.keys.sidebar),
            ("YUTE_KEY_SIDEBAR_ALT", &mut self.keys.sidebar_alt),
            ("YUTE_KEY_COPY_URL", &mut self.keys.copy_url),
            ("YUTE_KEY_CENTER", &mut self.keys.center),
            ("YUTE_KEY_QUIT", &mut self.keys.quit),
        ] {
            if let Ok(value) = std::env::var(name) {
                if !value.trim().is_empty() {
                    *target = value;
                }
            }
        }
    }

    pub fn parse_checked(content: &str) -> anyhow::Result<Self> {
        toml::from_str(content).map_err(|_| anyhow::anyhow!("Invalid config.toml: malformed TOML, invalid field types or missing required fields (values redacted)"))
    }

    #[allow(dead_code)]
    pub fn save(&self) -> anyhow::Result<()> {
        let dir = config_dir();
        fs::create_dir_all(&dir)?;
        let path = dir.join("config.toml");
        let toml_str = toml::to_string_pretty(self)?;
        atomic_write(&path, toml_str.as_bytes())?;
        Ok(())
    }
}

fn atomic_write(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("config"),
        std::process::id()
    ));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Copy legacy settings without overwriting any Yute files. Encryption stays compatible.
pub fn migrate_legacy_config() -> std::io::Result<()> {
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(());
    };
    migrate_config_from(&PathBuf::from(home).join(".config/ytui"), &config_dir())
}
fn migrate_config_from(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if !old.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(new)?;
    fs::set_permissions(new, fs::Permissions::from_mode(0o700))?;
    for name in ["config.toml", "active_account.json", "theme.toml"] {
        let source = old.join(name);
        let dest = new.join(name);
        if source.is_file() && !dest.exists() {
            use std::io::Write;
            let data = fs::read(source)?;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(dest)?;
            file.write_all(&data)?;
        }
    }
    copy_legacy_profile(&old.join("mpv"), &new.join("mpv"))?;
    Ok(())
}
fn copy_legacy_profile(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if !old.is_dir() {
        return Ok(());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(new)?;
    for entry in fs::read_dir(old)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let dest = new.join(entry.file_name());
        if kind.is_dir() {
            copy_legacy_profile(&entry.path(), &dest)?;
        } else if kind.is_file() && !dest.exists() {
            let data = fs::read(entry.path())?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(dest)?;
            file.write_all(&data)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    #[test]
    fn copies_private_legacy_files_without_overwriting_new_settings() {
        let root = std::env::temp_dir().join(format!("yute-migration-{}", std::process::id()));
        let old = root.join("legacy");
        let new = root.join("current");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("auth.json"), "fixture-encrypted-data").unwrap();
        fs::write(old.join("config.toml"), "legacy").unwrap();
        fs::write(new.join("config.toml"), "current").unwrap();
        migrate_config_from(&old, &new).unwrap();
        assert_eq!(
            fs::read_to_string(new.join("config.toml")).unwrap(),
            "current"
        );
        assert!(
            !new.join("auth.json").exists(),
            "credentials migrate only through the encrypted store"
        );
        assert!(old.join("auth.json").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn partial_general_and_backend_preserve_explicit_playback_settings() {
        let config = Config::parse_checked(
            r#"
[general]
start_anonymous = true
[backend]
auth = "guest"
[playback]
adaptive_buffering = true
stream_cache_seconds = 20
max_resolution = "360p"
"#,
        )
        .unwrap();
        assert!(config.general.start_anonymous);
        assert!(config.playback.adaptive_buffering);
        assert_eq!(config.playback.max_resolution, "360p");
        assert_eq!(config.backend.order, BackendConfig::default().order);
        assert!(Config::parse_checked("[playback]\nadaptive_buffering = 123").is_err());
    }

    #[test]
    fn config_atomic_write_replaces_without_leaving_temp_file() {
        let root = std::env::temp_dir().join(format!("yute-atomic-config-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("config.toml");
        fs::write(&path, b"old").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(!root
            .join(format!(".config.toml.tmp-{}", std::process::id()))
            .exists());
        fs::remove_dir_all(root).unwrap();
    }
}

fn default_scrolloff() -> u16 {
    2
}
fn default_sidebar_at_launch() -> String {
    "remember".into()
}

fn default_subscriptions_strip() -> String {
    "on".into()
}
fn auto_mode() -> String {
    "auto".into()
}
fn dark_theme() -> String {
    "gruvbox-dark".into()
}
fn light_theme() -> String {
    "gruvbox-light".into()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TextConfig {
    pub emoji: String,
    #[serde(default = "auto_mode")]
    pub scripts: String,
}
impl Default for TextConfig {
    fn default() -> Self {
        Self {
            emoji: auto_mode(),
            scripts: auto_mode(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadConfig {
    pub directory: String,
    pub video_quality: String,
    pub audio_mode: String,
    pub playlist_subdirectories: bool,
    pub write_metadata: bool,
    pub write_thumbnail: bool,
    pub write_subtitles: bool,
    pub keep_partial: bool,
}
impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            directory: "~/Videos/Yute".into(),
            video_quality: "1080p".into(),
            audio_mode: "best".into(),
            playlist_subdirectories: true,
            write_metadata: false,
            write_thumbnail: false,
            write_subtitles: false,
            keep_partial: true,
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            icons: None,
            strip_emoji: false,
            action_bar: auto_mode(),
            sidebar_channels: false,
            scrolloff: default_scrolloff(),
            sidebar_at_launch: default_sidebar_at_launch(),
            subscriptions_strip: default_subscriptions_strip(),
            confirm_quit: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    pub music_bias: String,
    pub music_words: Vec<String>,
    pub mixes: bool,
    pub remember: bool,
}
impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            music_bias: "auto".into(),
            mixes: false,
            remember: true,
            music_words: [
                "song",
                "songs",
                "music",
                "lyrics",
                "lyrical",
                "audio",
                "mp3",
                "remix",
                "jukebox",
                "ost",
                "video song",
            ]
            .into_iter()
            .map(Into::into)
            .collect(),
        }
    }
}
