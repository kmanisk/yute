use crate::backend::auth::AuthContext;
use crate::backend::innertube::InnerTubeBackend;
use crate::backend::models::{Card, Chip, WatchData};
use crate::backend::ytdlp::YtDlpBackend;
use crate::backend::{Backend, BackendChain};
use crate::config::{resolve_path, Config};
use crate::media::thumbs::ThumbnailManager;
use crate::player::Player;
use crate::theme::Theme;
use ratatui_image::picker::Picker;
use std::collections::HashSet;
use std::sync::Arc;
use yute_core::media::cache::DiskCache;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Search,
    Watch,
    Subscriptions,
    History,
    WatchLater,
    Playlists,
    PlaylistView,
    ChannelView,
    Liked,
    LocalVideos,
    Collections,
    Queue,
    Settings,
    Accounts,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Focus {
    Sidebar,
    SubscriptionsStrip,
    Chips,
    Content,
    SearchInput,
    CommandLine,
    CommentInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ViewMode {
    Grid,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FilterKind {
    All,
    Videos,
    Shorts,
    Live,
    Playlists,
    Channels,
    Members,
}

impl FilterKind {
    pub fn all() -> &'static [FilterKind] {
        &[
            FilterKind::All,
            FilterKind::Videos,
            FilterKind::Shorts,
            FilterKind::Live,
            FilterKind::Playlists,
            FilterKind::Channels,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            FilterKind::All => "All",
            FilterKind::Videos => "Videos",
            FilterKind::Shorts => "Shorts",
            FilterKind::Live => "Live",
            FilterKind::Playlists => "Playlists",
            FilterKind::Channels => "Channels",
            FilterKind::Members => "Members",
        }
    }

    pub fn next(&self) -> Self {
        match self {
            FilterKind::All => FilterKind::Videos,
            FilterKind::Videos => FilterKind::Shorts,
            FilterKind::Shorts => FilterKind::Live,
            FilterKind::Live => FilterKind::Playlists,
            FilterKind::Playlists => FilterKind::Channels,
            FilterKind::Channels => FilterKind::All,
            FilterKind::Members => FilterKind::All,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TabState {
    pub items: Vec<Card>,
    pub continuation: Option<String>,
    pub selected: usize,
    pub scroll: usize,
}

#[derive(Clone, Debug)]
pub struct ChannelState {
    pub channel: crate::backend::models::ChannelCard,
    pub tabs: Vec<crate::backend::models::ChannelLink>,
    pub active: usize,
    pub subscribed: Option<bool>,
    pub details: Option<crate::backend::models::ChannelDetails>,
    pub description_expanded: bool,
    pub pages: std::collections::HashMap<Option<String>, TabState>,
}

#[derive(Clone, Debug)]
pub enum DetailRoute {
    Channel(Box<ChannelState>),
    Playlist(crate::backend::models::PlaylistCard),
    LocalCollection { title: String, bookmarks: bool },
}

#[derive(Clone, Debug)]
pub struct NavState {
    pub screen: Screen,
    pub detail_route: Option<DetailRoute>,
    pub selected_index: usize,
    pub scroll_row: usize,
    pub filter_kind: FilterKind,
    pub home_source: FilterKind,
    pub items: Vec<Card>,
    pub search_query: String,
    pub chips: Vec<Chip>,
    pub active_chip_index: usize,
    pub status_text: String,
    pub feed_error: Option<String>,
    pub continuation_token: Option<String>,
    pub filter_text: String,
    pub view_mode: ViewMode,
    pub search_view_mode: ViewMode,
}

pub use yute_core::accounts::Account as AccountProfile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchPane {
    Video,
    Description,
    Comments,
    Suggestions,
}
#[derive(Clone, Debug)]
pub enum SettingEditor {
    Choice {
        setting: usize,
        title: String,
        options: Vec<String>,
        cursor: usize,
    },
    Text {
        setting: usize,
        title: String,
        value: String,
    },
}

#[derive(Clone, Debug)]
pub struct CommentThread {
    pub parent_id: String,
    pub parent_author: String,
    pub comments: Vec<crate::backend::models::CommentItem>,
    pub root_cursor: usize,
}

#[derive(Clone)]
pub struct CommentDraft {
    pub video_id: String,
    pub parent_id: Option<String>,
    pub reply: bool,
    pub author: Option<String>,
}

pub struct App {
    pub trace_subscriptions: Option<std::time::Instant>,
    pub trace_account_frame: Option<std::time::Instant>,
    pub trace_subscriptions_complete: Option<std::time::Instant>,
    pub action_menu: Option<crate::actions::ActionMenu>,
    pub menu_request: u64,
    pub format_resolver: yute_core::media::formats::FormatResolver,
    pub subscribed_channels: Vec<Card>,
    pub channels_loading: bool,
    pub channels_loaded: bool,
    pub channels_error: Option<String>,
    pub terminal_height: u16,
    pub ratings: std::collections::HashMap<String, i8>,
    pub subscriptions: std::collections::HashMap<String, bool>,
    pub watch_later: HashSet<String>,
    pub watch_later_pending: HashSet<String>,
    pub ffmpeg: bool,
    pub download_active: bool,
    pub download_request: u64,
    pub download_task: Option<tokio::task::AbortHandle>,
    pub download_checkpoint: Option<(std::path::PathBuf, yute_core::downloads::Checkpoint)>,
    pub download_lock: Option<std::sync::Arc<std::fs::File>>,
    pub download_auto: Option<String>,
    pub watch_pane: WatchPane,
    pub watch_right_queue: bool,
    pub watch_queue_cards: Vec<Card>,
    pub watch_control: usize,
    pub watch_channel: Option<crate::backend::models::ChannelCard>,
    pub watch_error: Option<String>,
    pub description_expanded: bool,
    pub description_scroll: u16,
    pub watch_link_index: usize,
    pub comments_loading: bool,
    pub comment_thread: Option<CommentThread>,
    pub comment_input: String,
    pub comment_draft: Option<CommentDraft>,
    pub comment_posting: bool,
    pub owned_comment_ids: HashSet<String>,
    pub pending_comment_delete: Option<(String, String)>,

    pub home_pages: std::collections::HashMap<FilterKind, TabState>,
    pub channel_items: Vec<Card>,
    pub channels_revision: (u64, usize),

    pub config: Config,
    pub theme: Theme,
    pub screen: Screen,
    pub detail_route: Option<DetailRoute>,
    pub focus: Focus,
    pub sidebar_expanded: bool,
    pub sidebar_index: usize,
    pub subscriptions_strip_index: usize,
    pub subscription_filter_channel: Option<String>,
    pub subscription_new_channels: HashSet<String>,
    pub subscription_latest: std::collections::HashMap<String, String>,
    pub subscription_seen: std::collections::HashMap<String, String>,
    pub subscriptions_seen_loaded: bool,
    pub settings_index: usize,
    pub settings_group_focus: bool,
    pub settings_filtering: bool,
    pub settings_query: String,
    pub setting_editor: Option<SettingEditor>,
    pub chips: Vec<Chip>,
    pub active_chip_index: usize,
    pub items: Vec<Card>,
    pub selected_index: usize,
    pub continuation_token: Option<String>,
    pub search_query: String,
    pub search_options: yute_core::search::Options,
    pub search_modal: Option<crate::ui::search_filters::Modal>,
    pub music_bias_disabled: bool,
    pub search_input: String,
    pub search_anchor: Option<usize>,
    pub search_notice: Option<&'static str>,
    /// Focus that opened the current search prompt; sidebar search is global.
    pub search_origin: Focus,
    pub search_suggestions: Vec<String>,
    pub suggestion_index: Option<usize>,
    pub cmd_input: String,
    pub search_history: crate::commands::History,
    pub command_history: crate::commands::History,
    pub completion_base: Option<String>,
    pub completion_index: usize,
    pub command_help: Option<String>,
    pub overlay_area: Option<ratatui::layout::Rect>,
    pub confirming_logout: bool,
    pub playback_history: Vec<crate::backend::models::VideoCard>,
    status_seen: String,
    status_deadline: Option<std::time::Instant>,
    pub status_text: String,
    pub is_loading: bool,
    pub feed_error: Option<String>,
    pub rendered_columns: usize,
    pub rendered_rows: usize,
    pub autofill_pages: u8,
    pub which_key: bool,
    pub input_cursor: Option<usize>,
    pub feed_generation: u64,
    pub metadata_generation: u64,
    pub metadata_cancelled: yute_core::oauth::CancellationToken,
    pub metadata_pending: HashSet<String>,
    pub dearrow_pending: bool,
    pub metadata_slots: Arc<tokio::sync::Semaphore>,
    pub metadata_attempted: HashSet<String>,
    pub help_scroll: u16,
    pub help_filter: String,
    pub help_filtering: bool,
    pub is_loading_more: bool,
    pub continuation_failed: bool,
    pub player: Player,
    pub thumbs: ThumbnailManager,
    pub watch_data: Option<WatchData>,
    pub show_chat: bool,
    pub show_description: bool,
    pub show_playback_stats: bool,
    pub filter_text: String,
    pub is_filtering: bool,
    pub selected_ids: HashSet<String>,
    pub nav_history: Vec<NavState>,
    pub nav_future: Vec<NavState>,
    pub backend: Arc<BackendChain>,
    pub auth: std::sync::Arc<std::sync::Mutex<AuthContext>>,
    pub auth_generation: Arc<std::sync::atomic::AtomicU64>,
    pub should_quit: bool,
    pub confirming_quit: bool,
    pub quit_confirm_yes: bool,
    pub members_modal: Option<MembersModal>,
    pub account_initial: String,
    pub account_name: String,
    pub account_handle: String,
    pub accounts: Vec<AccountProfile>,
    pub account_store: yute_core::accounts::Accounts,
    pub account_picker: bool,
    pub credentials_loaded: bool,
    pub credentials_pending: bool,
    pub login_modal: Option<crate::ui::signin::LoginModal>,
    pub pending_remove: Option<usize>,
    pub active_account_index: usize,
    pub accounts_cursor: usize,
    pub cell_w_px: f32,
    pub cell_h_px: f32,
    pub view_mode: ViewMode,
    pub search_view_mode: ViewMode,
    pub filter_kind: FilterKind,
    pub home_source: FilterKind,
    pub scroll_row: usize,
    pub watch_tracker: Option<yute_core::player::tracking::WatchTracker>,
    pub playback_state: yute_core::player::session::SessionState,
    playback_path: Option<std::path::PathBuf>,
    playback_initialized: bool,
    saved_queue_revision: u64,
    last_checkpoint: Option<std::time::Instant>,
    playback_state_dirty: bool,
    pub private_session: bool,
    pub sleep_deadline: Option<std::time::Instant>,
    pub sponsor_enabled: bool,
    pub sponsor_generation: u64,
    pub sponsor_request: Option<tokio::task::AbortHandle>,
    pub sponsor_tracker: Option<yute_core::backend::sponsorblock::SponsorBlockTracker>,
    pub eof_handled: bool,
    pub radio_enabled: bool,
    pub radio_recent: std::collections::VecDeque<String>,
    /// Queue head reserved until matching MPV file-loaded confirmation.
    pub pending_queue_launch: Option<(String, u64)>,
    pub shorts: Option<crate::shorts::Session>,
    /// Pending subtitle request tied to the current media, bounded by a deadline.
    pub pending_subtitle: Option<(String, String, std::time::Instant)>,
    pub caption_generation: u64,
    pub caption_task: Option<tokio::task::AbortHandle>,
    pub last_subtitle_control: u64,
    pub player_controls: crate::player_controls::State,
    pub adaptive_buffer: yute_core::player::adaptive::AdaptiveBuffer,
    pub transcript_request: u64,
    pub transcript_task: Option<tokio::task::AbortHandle>,
    pub watch_right_mode: WatchRightMode,
    pub comments_cursor: usize,
}

#[derive(Clone, Debug)]
pub struct MembersModal {
    pub video: crate::backend::models::VideoCard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchRightMode {
    UpNext,
    Comments,
}

impl App {
    pub fn command_choices(&self) -> Vec<String> {
        crate::commands::completions_with_accounts(
            self.completion_base.as_deref().unwrap_or(&self.cmd_input),
            &self
                .accounts
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>(),
        )
    }

    pub fn remember_sidebar_state(&mut self) {
        if self.config.ui.sidebar_at_launch == "remember" {
            self.config.grid.sidebar_expanded = self.sidebar_expanded;
        }
    }

    pub fn new(config: Config, picker: Picker) -> Self {
        let theme = Theme::load(&config.general.theme);
        let font_size = picker.font_size();
        let (cell_w_px, cell_h_px) = if font_size.width > 0 && font_size.height > 0 {
            (font_size.width as f32, font_size.height as f32)
        } else {
            (10.0, 25.0)
        };
        let disk_cache = DiskCache::new(config.cache.max_mb);
        let thumbs =
            ThumbnailManager::new(picker, disk_cache.with_limit(config.thumbnails.cache_mb));
        let player = Player::new(&config);

        let auth = AuthContext::from_config(&config);
        // Credentials and keyring access are deferred to a blocking worker.
        let account_store = yute_core::accounts::Accounts::bootstrap(
            &auth,
            config.general.start_anonymous || config.backend.auth == "guest",
        );
        let auth = std::sync::Arc::new(std::sync::Mutex::new(account_store.current_context()));
        let accounts = account_store.profiles.clone();
        let active_account_index = account_store.active_index();
        let active_name = accounts[active_account_index].name.clone();
        let active_handle = accounts[active_account_index].handle.clone();
        let chain = backend_for_session(&config, Arc::clone(&auth));

        let authenticated = {
            let auth = auth.lock().unwrap();
            auth.has_oauth() && !auth.needs_login
        };
        let sidebar_expanded = match config.ui.sidebar_at_launch.as_str() {
            "show" => true,
            "hide" => false,
            _ => config.grid.sidebar_expanded,
        };
        let (search_history, command_history) = crate::commands::load_histories(
            &account_store.cache_namespace(),
            config.search.remember,
        );
        Self {
            cell_w_px,
            cell_h_px,
            view_mode: ViewMode::Grid,
            search_view_mode: ViewMode::Grid,
            filter_kind: FilterKind::All,
            home_source: FilterKind::All,
            action_menu: None,
            menu_request: 0,
            format_resolver: Default::default(),
            subscribed_channels: vec![],
            channels_loading: false,
            channels_loaded: false,
            channels_error: None,
            terminal_height: 0,
            ratings: Default::default(),
            subscriptions: Default::default(),
            watch_later: Default::default(),
            watch_later_pending: Default::default(),
            ffmpeg: false,
            download_active: false,
            download_request: 0,
            download_task: None,
            download_checkpoint: None,
            download_lock: None,
            download_auto: None,
            trace_subscriptions: None,
            trace_account_frame: None,
            trace_subscriptions_complete: None,
            home_pages: Default::default(),
            watch_pane: WatchPane::Video,
            watch_right_queue: false,
            watch_queue_cards: Vec::new(),
            watch_control: 0,
            watch_channel: None,
            watch_error: None,
            description_expanded: false,
            description_scroll: 0,
            watch_link_index: 0,
            comments_loading: false,
            comment_thread: None,
            comment_input: String::new(),
            comment_draft: None,
            comment_posting: false,
            owned_comment_ids: HashSet::new(),
            pending_comment_delete: None,
            channel_items: Vec::new(),
            channels_revision: (u64::MAX, 0),
            scroll_row: 0,
            watch_tracker: None,
            playback_state: Default::default(),
            playback_path: None,
            playback_initialized: false,
            saved_queue_revision: 0,
            last_checkpoint: None,
            playback_state_dirty: false,
            private_session: false,
            sleep_deadline: None,
            sponsor_enabled: false,
            sponsor_generation: 0,
            sponsor_request: None,
            sponsor_tracker: None,
            eof_handled: false,
            radio_enabled: false,
            radio_recent: Default::default(),
            pending_queue_launch: None,
            shorts: None,
            pending_subtitle: None,
            caption_generation: 0,
            caption_task: None,
            last_subtitle_control: 0,
            player_controls: Default::default(),
            adaptive_buffer: Default::default(),
            transcript_request: 0,
            transcript_task: None,
            auth: std::sync::Arc::clone(&auth),
            auth_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            sidebar_expanded,
            config,
            theme,
            screen: Screen::Home,
            detail_route: None,
            focus: Focus::Content,
            sidebar_index: 0,
            subscriptions_strip_index: 0,
            subscription_filter_channel: None,
            subscription_new_channels: Default::default(),
            subscription_latest: Default::default(),
            subscription_seen: Default::default(),
            subscriptions_seen_loaded: false,
            settings_index: 0,
            settings_group_focus: false,
            settings_filtering: false,
            settings_query: String::new(),
            setting_editor: None,
            chips: Vec::new(),
            active_chip_index: 0,
            items: Vec::new(),
            selected_index: 0,
            continuation_token: None,
            search_query: String::new(),
            search_options: Default::default(),
            search_modal: None,
            music_bias_disabled: false,
            search_input: String::new(),
            search_anchor: None,
            search_notice: None,
            search_origin: Focus::Content,
            search_suggestions: Vec::new(),
            suggestion_index: None,
            cmd_input: String::new(),
            search_history,
            command_history,
            completion_base: None,
            completion_index: 0,
            command_help: None,
            overlay_area: None,
            confirming_logout: false,
            playback_history: Vec::new(),
            status_seen: String::new(),
            status_deadline: None,
            status_text: "Ready".to_string(),
            is_loading: false,
            feed_error: None,
            rendered_columns: 1,
            rendered_rows: 1,
            autofill_pages: 0,
            which_key: false,
            input_cursor: None,
            feed_generation: 0,
            metadata_generation: 0,
            metadata_cancelled: Default::default(),
            metadata_pending: HashSet::new(),
            dearrow_pending: false,
            metadata_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            metadata_attempted: HashSet::new(),
            help_scroll: 0,
            help_filter: String::new(),
            help_filtering: false,
            is_loading_more: false,
            continuation_failed: false,
            player,
            thumbs,
            watch_data: None,
            show_chat: false,
            show_description: false,
            show_playback_stats: false,
            filter_text: String::new(),
            is_filtering: false,
            selected_ids: HashSet::new(),
            nav_history: Vec::new(),
            nav_future: Vec::new(),
            backend: chain,
            should_quit: false,
            confirming_quit: false,
            quit_confirm_yes: false,
            members_modal: None,
            account_initial: if authenticated { "S" } else { "G" }.into(),
            account_name: active_name,
            account_handle: active_handle,
            accounts,
            account_store,
            account_picker: false,
            credentials_loaded: false,
            credentials_pending: false,
            login_modal: None,
            pending_remove: None,
            active_account_index,
            accounts_cursor: 0,
            watch_right_mode: WatchRightMode::UpNext,
            comments_cursor: 0,
        }
    }

    pub fn visible_comments(&self) -> &[crate::backend::models::CommentItem] {
        if let Some(thread) = &self.comment_thread {
            &thread.comments
        } else {
            self.watch_data
                .as_ref()
                .map(|watch| watch.comments.as_slice())
                .unwrap_or(&[])
        }
    }

    pub fn selected_comment(&self) -> Option<&crate::backend::models::CommentItem> {
        self.visible_comments().get(self.comments_cursor)
    }

    pub fn comment_is_own(&self, comment: &crate::backend::models::CommentItem) -> bool {
        if self.owned_comment_ids.contains(&comment.id) {
            return true;
        }
        fn normalized(value: &str) -> String {
            value.trim().trim_start_matches('@').to_ascii_lowercase()
        }
        let active = normalized(&self.account_handle);
        !active.is_empty()
            && comment
                .author_handle
                .as_deref()
                .is_some_and(|handle| normalized(handle) == active)
    }

    pub fn close_comment_thread(&mut self) -> bool {
        let Some(thread) = self.comment_thread.take() else {
            return false;
        };
        self.comments_cursor = thread.root_cursor;
        true
    }

    pub fn save_active_account(&self) {
        if let Some(acc) = self.accounts.get(self.active_account_index) {
            let path = resolve_path("~/.config/yute/active_account.json");
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(acc) {
                let _ = std::fs::write(path, json);
            }
        }
    }

    pub fn anonymous_library(&self) -> bool {
        !self.has_oauth_session()
            && matches!(
                self.screen,
                Screen::Subscriptions
                    | Screen::History
                    | Screen::Liked
                    | Screen::WatchLater
                    | Screen::Playlists
            )
    }
    pub fn has_oauth_session(&self) -> bool {
        let auth = self.auth.lock().unwrap();
        !auth.needs_login
            && (auth.access_token.as_ref().is_some_and(|t| !t.is_empty())
                || auth.refresh_token.as_ref().is_some_and(|t| !t.is_empty()))
    }
    pub fn is_authenticated(&self) -> bool {
        self.has_oauth_session()
    }
    pub fn session_label(&self) -> String {
        if self.auth.lock().unwrap().needs_login {
            format!("Needs re-login · {}", self.account_name)
        } else if self.has_oauth_session() {
            format!("OAuth · {}", self.account_name)
        } else {
            "Anonymous".into()
        }
    }
    pub fn empty_feed_message(&self) -> String {
        if self.screen == Screen::Search {
            if self.search_query.is_empty() {
                return "Press / to search YouTube".into();
            }
            if self.is_loading {
                return "Searching YouTube…".into();
            }
            if let Some(error) = &self.feed_error {
                return format!("Search failed\n{error}\nr retry · f filters");
            }
            if self.is_loading_more
                || (!self.continuation_failed && self.continuation_token.is_some())
            {
                return "Looking for more matching results…".into();
            }
            if self.continuation_failed {
                return "No matches in the pages checked.\nf adjust filters · r retry · / new search".into();
            }
            if !self.items.is_empty() {
                return "No results match the active filters.\nf filters · M remove music filter · / new search".into();
            }
            return "No search results found.\n/ new search · f filters · r retry".into();
        }
        if self.screen == Screen::Home && self.filter_kind == FilterKind::Channels {
            if !self.is_authenticated() {
                return if self.auth.lock().unwrap().needs_login {
                    "This account needs re-login. Use :account add".into()
                } else {
                    "Sign in with :account add".into()
                };
            }
            if self.channels_loading {
                return "Loading subscribed channels...".into();
            }
            if self.channels_error.is_some() {
                return "Couldn't load channels · r retry".into();
            }
            return "No subscribed channels yet.".into();
        }
        let route = match self.screen {
            Screen::Subscriptions => "subscriptions",
            Screen::History => "history",
            Screen::WatchLater => "Watch Later videos",
            Screen::Liked => "liked videos",
            Screen::Playlists => "playlists",
            Screen::LocalVideos => "local videos",
            Screen::Queue => "queued videos",
            Screen::Home => "recommendations",
            Screen::Search => "search results",
            _ => "items",
        };
        if self.anonymous_library() {
            if self.auth.lock().unwrap().needs_login {
                "This account needs re-login.
Use :account add to sign in with a TV code."
                    .into()
            } else {
                format!(
                    "Sign in to view {route}.
Sign in with :account add"
                )
            }
        } else if self.is_loading {
            format!("Loading {route}…")
        } else if self.feed_error.is_some() {
            format!(
                "Could not load {route}.
{}
r retry · :account",
                self.feed_error.as_deref().unwrap_or_default()
            )
        } else {
            format!("No {route} found.")
        }
    }
    pub fn rebuild_backend(&mut self) {
        self.action_menu = None;
        self.home_pages.clear();
        self.subscribed_channels.clear();
        self.subscription_filter_channel = None;
        self.subscription_new_channels.clear();
        self.subscription_latest.clear();
        self.subscription_seen.clear();
        self.subscriptions_seen_loaded = false;
        self.subscriptions_strip_index = 0;
        self.channels_loaded = false;
        self.channels_loading = false;
        self.channels_error = None;
        self.ratings.clear();
        self.subscriptions.clear();
        self.watch_later.clear();
        self.watch_later_pending.clear();
        self.home_source = FilterKind::All;
        self.channel_items.clear();
        self.channels_revision = (u64::MAX, 0);
        self.backend = backend_for_session(&self.config, Arc::clone(&self.auth));
    }

    pub fn load_playback_state(&mut self) {
        if self.private_session {
            return;
        }
        self.playback_initialized = true;
        let path =
            yute_core::player::session::SessionState::path(&self.account_store.cache_namespace());
        match yute_core::player::session::SessionState::load(&path) {
            Ok(state) => {
                self.player.queue = state.restore_queue();
                self.playback_state = state;
                self.playback_path = Some(path);
                self.saved_queue_revision = self.player.queue.revision();
                self.playback_state_dirty = false;
                self.last_checkpoint = None;
            }
            Err(_) => {
                self.playback_path = None;
                self.player.queue = Default::default();
                self.playback_state = Default::default();
                self.status_text = "Playback state unreadable; existing file preserved".into();
            }
        }
    }

    /// Saves on bounded intervals, queue changes, and explicit lifecycle edges.
    /// Tests that construct App directly have no persistence path.
    pub fn checkpoint_playback(&mut self, force: bool) {
        let Some(path) = self.playback_path.as_ref() else {
            return;
        };
        let queue_changed = self.saved_queue_revision != self.player.queue.revision();
        let elapsed = self.last_checkpoint.map(|t| t.elapsed());
        let due = elapsed.is_none_or(|t| t.as_secs() >= 30);
        if !force && !due && !(queue_changed && elapsed.is_none_or(|t| t.as_secs() >= 2)) {
            return;
        }
        self.last_checkpoint = Some(std::time::Instant::now());
        if self.player.status_matches_video() {
            if let Some(video) = self.player.current_video.as_ref() {
                self.playback_state_dirty |= self.playback_state.record(
                    video,
                    self.player.status.time_pos,
                    self.player.status.duration,
                    self.player.status.eof_reached,
                );
            }
        }
        if !queue_changed && !self.playback_state_dirty {
            return;
        }
        if queue_changed {
            self.playback_state.snapshot_queue(&self.player.queue);
        }
        match self.playback_state.save(path) {
            Ok(()) => {
                self.saved_queue_revision = self.player.queue.revision();
                self.playback_state_dirty = false;
            }
            Err(_) => self.status_text = "Could not save playback state".into(),
        }
    }

    pub fn cancel_caption_request(&mut self) {
        self.caption_generation = self.caption_generation.wrapping_add(1);
        if let Some(task) = self.caption_task.take() {
            task.abort();
        }
    }

    pub fn reset_playback_scope(&mut self) {
        self.player_controls.stop_chat();
        self.player_controls.pending.clear();
        self.player_controls.last_seq = 0;
        self.shorts = None;
        self.checkpoint_playback(true);
        self.player.stop();
        self.player.current_video = None;
        self.watch_tracker = None;
        self.sponsor_generation = self.sponsor_generation.wrapping_add(1);
        if let Some(task) = self.sponsor_request.take() {
            task.abort();
        }
        self.sponsor_tracker = None;
        self.sleep_deadline = None;
        self.eof_handled = false;
        self.radio_enabled = false;
        self.radio_recent.clear();
        self.download_auto = None;
        self.pending_queue_launch = None;
        self.pending_subtitle = None;
        self.cancel_caption_request();
        self.show_playback_stats = false;
    }

    pub fn switch_account(&mut self, index: usize) -> bool {
        let start = std::time::Instant::now();
        let route = format!("{:?}", self.screen);
        let saved_route = if self.screen == Screen::Home && self.home_source != FilterKind::All {
            format!("Home:{:?}", self.home_source)
        } else {
            route.clone()
        };
        self.account_store.remember_feed(
            &saved_route,
            crate::backend::models::FeedPage {
                items: self.items.clone(),
                chips: vec![],
                continuation: self.continuation_token.clone(),
            },
        );
        let next = match self.account_store.activate(index, &self.auth) {
            Ok(auth) => auth,
            Err(_) => {
                self.status_text = "Account unavailable".into();
                return false;
            }
        };
        self.reset_playback_scope();
        self.auth = next;
        if self.playback_initialized {
            self.load_playback_state();
        }
        self.account_store.persist_background();
        self.active_account_index = index;
        self.account_name = self.accounts[index].name.clone();
        self.account_handle = self.accounts[index].handle.clone();
        (self.search_history, self.command_history) = crate::commands::load_histories(
            &self.account_store.cache_namespace(),
            self.config.search.remember,
        );
        self.account_initial = self.accounts[index].initial.clone();
        self.config.backend.auth = if index == 0 { "guest" } else { "tv_oauth" }.into();
        self.auth_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.feed_generation = self.feed_generation.wrapping_add(1);
        self.metadata_generation = self.metadata_generation.wrapping_add(1);
        self.metadata_cancelled.cancel();
        self.metadata_cancelled = Default::default();
        self.metadata_pending.clear();
        self.metadata_attempted.clear();
        self.nav_history.clear();
        self.nav_future.clear();
        self.detail_route = None;
        self.watch_data = None;
        self.rebuild_backend();
        self.selected_index = 0;
        self.scroll_row = 0;
        self.filter_kind = FilterKind::All;
        self.filter_text.clear();
        self.screen = Screen::Home;
        self.items.clear();
        self.continuation_token = None;
        if let Some(page) = self.account_store.cached_feed("Home") {
            self.items = page.items;
            self.continuation_token = page.continuation;
        }
        self.is_loading = false;
        self.is_loading_more = false;
        self.account_picker = false;
        self.focus = Focus::Content;
        self.status_text = format!("Switched to {}", self.account_name);
        // Trace measures cached state availability; first-frame placement is measured separately.
        yute_core::trace::duration("account_switch", start.elapsed(), self.items.len());
        if yute_core::trace::enabled() {
            self.trace_account_frame = Some(start);
        }
        true
    }

    /// A new full feed request supersedes older work, including continuation loads.
    pub fn begin_feed_request(&mut self) -> u64 {
        if self.screen == Screen::Subscriptions && yute_core::trace::enabled() {
            let start = std::time::Instant::now();
            self.trace_subscriptions = Some(start);
            self.trace_subscriptions_complete = Some(start);
        }
        self.metadata_cancelled.cancel();
        self.metadata_cancelled = Default::default();
        self.metadata_pending.clear();
        self.metadata_attempted.clear();
        self.metadata_generation = self.feed_generation.wrapping_add(1);
        self.feed_error = None;
        self.autofill_pages = 0;
        self.feed_generation = self.feed_generation.wrapping_add(1);
        self.is_loading = true;
        self.is_loading_more = false;
        self.continuation_failed = false;
        self.feed_generation
    }

    pub fn current_view_mode(&self) -> ViewMode {
        if self.screen == Screen::Search {
            self.search_view_mode
        } else {
            self.view_mode
        }
    }

    pub fn toggle_view_mode(&mut self) {
        if self.screen == Screen::Search {
            self.search_view_mode = match self.search_view_mode {
                ViewMode::Grid => ViewMode::List,
                ViewMode::List => ViewMode::Grid,
            };
        } else {
            self.view_mode = match self.view_mode {
                ViewMode::Grid => ViewMode::List,
                ViewMode::List => ViewMode::Grid,
            };
        }
    }

    pub fn cycle_filter_kind(&mut self) {
        self.filter_kind = self.filter_kind.next();
        self.selected_index = 0;
        self.scroll_row = 0;
        self.status_text = format!("Filter: {}", self.filter_kind.label());
    }

    pub fn refresh_channel_items(&mut self) {
        let revision = (self.feed_generation, self.items.len());
        if self.channels_revision == revision {
            return;
        }
        self.channels_revision = revision;
        let avatars = self
            .channel_items
            .iter()
            .filter_map(|card| match card {
                Card::Channel(c) => c.avatar_url.as_ref().map(|url| (c.id.clone(), url.clone())),
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>();
        self.channel_items.clear();
        let mut ids = self
            .items
            .iter()
            .filter_map(|c| {
                if let Card::Channel(c) = c {
                    Some(c.id.clone())
                } else {
                    None
                }
            })
            .collect::<HashSet<_>>();
        for card in &self.items {
            if let Card::Video(video) = card {
                if let Some(id) = video.channel_id.as_ref().filter(|id| !id.is_empty()) {
                    if !video.channel.is_empty() && ids.insert(id.clone()) {
                        self.channel_items.push(Card::Channel(
                            crate::backend::models::ChannelCard {
                                id: id.clone(),
                                title: video.channel.clone(),
                                handle: None,
                                subscribers: None,
                                avatar_url: avatars.get(id).cloned(),
                                verified: video.verified,
                            },
                        ));
                    }
                }
            }
        }
    }

    /// Lazily yields cards visible under the current screen/filter policy.
    ///
    /// Rendering asks for counts, positions, visible windows and prefetch windows
    /// several times per frame. Keep those paths allocation-free instead of
    /// rebuilding a temporary `Vec<&Card>` for each query.
    pub fn filtered_cards(&self) -> impl Iterator<Item = &Card> {
        let saved = matches!(
            self.screen,
            Screen::History
                | Screen::Liked
                | Screen::WatchLater
                | Screen::PlaylistView
                | Screen::Queue
                | Screen::LocalVideos
                | Screen::Collections
        );
        let shorts_tab = matches!(&self.detail_route, Some(DetailRoute::Channel(route)) if route.tabs.get(route.active).is_some_and(|tab| tab.title.eq_ignore_ascii_case("shorts")));
        let explicit_shorts = shorts_tab || self.filter_kind == FilterKind::Shorts;
        let allow_shorts = explicit_shorts
            || match self.config.content.shorts {
                crate::config::ShortsVisibility::Show => true,
                crate::config::ShortsVisibility::Hide => saved,
                crate::config::ShortsVisibility::Never => false,
            };
        let filter_kind = self.filter_kind;
        let on_search = self.screen == Screen::Search;
        let allow_mixes = self.config.search.mixes;
        let filter_query = if self.filter_text.is_empty() {
            None
        } else {
            Some(self.filter_text.to_lowercase())
        };

        self.items
            .iter()
            .chain(
                self.channel_items
                    .iter()
                    .filter(move |_| filter_kind == FilterKind::Channels),
            )
            .filter(move |c| {
                if on_search
                    && filter_kind != FilterKind::Playlists
                    && !allow_mixes
                    && matches!(c,Card::Playlist(p) if p.is_mix)
                {
                    return false;
                }
                if !allow_shorts
                    && matches!(c, Card::Video(v) if v.badges.iter().any(|b| b == "SHORTS"))
                {
                    return false;
                }
                if self.config.content.members == crate::config::MembersVisibility::Hide
                    && matches!(c, Card::Video(v) if v.membership() != crate::backend::models::MembershipState::None)
                {
                    return false;
                }
                if self.screen == Screen::Subscriptions {
                    if let Some(channel_id) = self.subscription_filter_channel.as_deref() {
                        if !matches!(c, Card::Video(v) if v.channel_id.as_deref() == Some(channel_id)) {
                            return false;
                        }
                    }
                }
                let kind_matches = match filter_kind {
                    FilterKind::All => true,
                    FilterKind::Videos => match c {
                        Card::Video(v) => {
                            !v.badges.iter().any(|b| b == "SHORTS")
                                && v.live == crate::backend::models::LiveState::None
                        }
                        _ => false,
                    },
                    FilterKind::Shorts => match c {
                        Card::Video(v) => v.badges.iter().any(|b| b == "SHORTS"),
                        _ => false,
                    },
                    FilterKind::Live => match c {
                        Card::Video(v) => v.live == crate::backend::models::LiveState::Live,
                        _ => false,
                    },
                    FilterKind::Playlists => matches!(c, Card::Playlist(_)),
                    FilterKind::Channels => matches!(c, Card::Channel(_)),
                    FilterKind::Members => matches!(c, Card::Video(v) if v.membership() != crate::backend::models::MembershipState::None),
                };
                kind_matches
                    && match filter_query.as_deref() {
                        None => true,
                        Some(query) => c.title().to_lowercase().contains(query),
                    }
            })
    }

    pub fn filtered_count(&self) -> usize {
        self.filtered_cards().count()
    }

    pub fn filtered_items(&self) -> Vec<&Card> {
        self.filtered_cards().collect()
    }

    pub fn watch_suggestion_cards(&self) -> impl Iterator<Item = &Card> {
        let queue = self.watch_right_queue;
        let hide_shorts = matches!(
            self.config.content.shorts,
            crate::config::ShortsVisibility::Never
        );
        self.watch_queue_cards
            .iter()
            .filter(move |_| queue)
            .chain(
                self.watch_data
                    .iter()
                    .flat_map(|watch| watch.up_next.iter())
                    .filter(move |card| {
                        !queue
                            && !(hide_shorts
                                && matches!(card, Card::Video(v) if v.badges.iter().any(|b| b == "SHORTS")))
                    }),
            )
    }

    pub fn watch_suggestion_count(&self) -> usize {
        self.watch_suggestion_cards().count()
    }

    pub fn watch_suggestions(&self) -> Vec<&Card> {
        self.watch_suggestion_cards().collect()
    }

    pub fn selected_card(&self) -> Option<&Card> {
        if self.screen == Screen::Subscriptions && self.focus == Focus::SubscriptionsStrip {
            return self.subscribed_channels.get(self.subscriptions_strip_index);
        }
        if self.screen == Screen::Watch {
            return self.watch_suggestion_cards().nth(self.selected_index);
        }
        self.filtered_cards().nth(self.selected_index)
    }

    pub fn set_screen(&mut self, screen: Screen) {
        self.transition(screen, false);
    }

    pub fn transition(&mut self, screen: Screen, force: bool) {
        if force || self.screen != screen {
            self.metadata_cancelled.cancel();
            self.metadata_cancelled = Default::default();
            self.metadata_pending.clear();
            self.feed_generation = self.feed_generation.wrapping_add(1);
            self.nav_history.push(NavState {
                screen: self.screen,
                detail_route: self.detail_route.clone(),
                view_mode: self.view_mode,
                search_view_mode: self.search_view_mode,
                selected_index: self.selected_index,
                scroll_row: self.scroll_row,
                filter_kind: self.filter_kind,
                home_source: self.home_source,
                items: self.items.clone(),
                search_query: self.search_query.clone(),
                chips: self.chips.clone(),
                active_chip_index: self.active_chip_index,
                status_text: self.status_text.clone(),
                feed_error: self.feed_error.clone(),
                continuation_token: self.continuation_token.clone(),
                filter_text: self.filter_text.clone(),
            });
            self.nav_future.clear();
            self.feed_error = None;
            self.screen = screen;
            if screen == Screen::Home {
                self.home_source = FilterKind::All;
            }
            self.detail_route = None;
            self.filter_kind = FilterKind::All;
            self.filter_text.clear();
            self.selected_index = 0;
            self.scroll_row = 0;
            self.items.clear();
            self.continuation_token = None;
            self.is_loading = false;
            self.is_loading_more = false;
            self.continuation_failed = false;
        }
    }

    pub fn nav_back(&mut self) {
        self.metadata_cancelled.cancel();
        self.metadata_cancelled = Default::default();
        self.metadata_pending.clear();
        self.feed_generation = self.feed_generation.wrapping_add(1);
        self.is_loading = false;
        self.is_loading_more = false;
        if let Some(prev) = self.nav_history.pop() {
            self.nav_future.push(NavState {
                screen: self.screen,
                detail_route: self.detail_route.clone(),
                view_mode: self.view_mode,
                search_view_mode: self.search_view_mode,
                selected_index: self.selected_index,
                scroll_row: self.scroll_row,
                filter_kind: self.filter_kind,
                home_source: self.home_source,
                items: self.items.clone(),
                search_query: self.search_query.clone(),
                chips: self.chips.clone(),
                active_chip_index: self.active_chip_index,
                status_text: self.status_text.clone(),
                feed_error: self.feed_error.clone(),
                continuation_token: self.continuation_token.clone(),
                filter_text: self.filter_text.clone(),
            });
            self.screen = prev.screen;
            self.detail_route = prev.detail_route;
            self.view_mode = prev.view_mode;
            self.search_view_mode = prev.search_view_mode;
            self.selected_index = prev.selected_index;
            self.scroll_row = prev.scroll_row;
            self.filter_kind = prev.filter_kind;
            self.home_source = prev.home_source;
            self.items = prev.items;
            self.search_query = prev.search_query;
            self.chips = prev.chips;
            self.active_chip_index = prev.active_chip_index;
            self.status_text = prev.status_text;
            self.feed_error = prev.feed_error;
            self.continuation_token = prev.continuation_token;
            self.filter_text = prev.filter_text;
            self.sidebar_index =
                crate::ui::sidebar::index_of(self.screen).unwrap_or(self.sidebar_index);
        } else if self.screen != Screen::Home {
            self.set_screen(Screen::Home);
            self.sidebar_index = 0;
        }
    }

    pub fn nav_forward(&mut self) {
        self.metadata_cancelled.cancel();
        self.metadata_cancelled = Default::default();
        self.metadata_pending.clear();
        self.feed_generation = self.feed_generation.wrapping_add(1);
        self.is_loading = false;
        self.is_loading_more = false;
        if let Some(next) = self.nav_future.pop() {
            self.nav_history.push(NavState {
                screen: self.screen,
                detail_route: self.detail_route.clone(),
                view_mode: self.view_mode,
                search_view_mode: self.search_view_mode,
                selected_index: self.selected_index,
                scroll_row: self.scroll_row,
                filter_kind: self.filter_kind,
                home_source: self.home_source,
                items: self.items.clone(),
                search_query: self.search_query.clone(),
                chips: self.chips.clone(),
                active_chip_index: self.active_chip_index,
                status_text: self.status_text.clone(),
                feed_error: self.feed_error.clone(),
                continuation_token: self.continuation_token.clone(),
                filter_text: self.filter_text.clone(),
            });
            self.screen = next.screen;
            self.detail_route = next.detail_route;
            self.view_mode = next.view_mode;
            self.search_view_mode = next.search_view_mode;
            self.selected_index = next.selected_index;
            self.scroll_row = next.scroll_row;
            self.filter_kind = next.filter_kind;
            self.home_source = next.home_source;
            self.items = next.items;
            self.search_query = next.search_query;
            self.chips = next.chips;
            self.active_chip_index = next.active_chip_index;
            self.status_text = next.status_text;
            self.feed_error = next.feed_error;
            self.continuation_token = next.continuation_token;
            self.filter_text = next.filter_text;
            self.sidebar_index =
                crate::ui::sidebar::index_of(self.screen).unwrap_or(self.sidebar_index);
        }
    }

    pub fn needs_tick(&self) -> bool {
        self.player.has_session()
            || self.pending_subtitle.is_some()
            || (self.playback_path.is_some()
                && self.saved_queue_revision != self.player.queue.revision())
            || self.thumbs.has_active_animation()
            || self.status_text != self.status_seen
            || self.status_deadline.is_some()
    }

    pub fn expire_sleep_timer(&mut self) -> bool {
        if !self
            .sleep_deadline
            .is_some_and(|t| std::time::Instant::now() >= t)
        {
            return false;
        }
        self.sleep_deadline = None;
        self.player_controls.stop_chat();
        self.player
            .send_command(yute_core::player::ipc::IpcCommand::LiveChatOverlay(None));
        self.shorts = None;
        self.pending_queue_launch = None;
        self.pending_subtitle = None;
        self.cancel_caption_request();
        self.checkpoint_playback(true);
        self.player.stop_playback();
        self.watch_tracker = None;
        self.sponsor_tracker = None;
        if let Some(task) = self.sponsor_request.take() {
            task.abort();
        }
        self.sponsor_generation = self.sponsor_generation.wrapping_add(1);
        self.status_text = "Sleep timer: playback stopped".into();
        true
    }

    pub fn tick(&mut self) -> bool {
        let mut dirty = false;
        if self.auth.lock().unwrap().needs_login {
            if let Some(account) = self.accounts.get_mut(self.active_account_index) {
                if account.status != yute_core::accounts::AccountStatus::NeedsLogin {
                    account.status = yute_core::accounts::AccountStatus::NeedsLogin;
                    self.status_text = "Account needs re-login · :account add".into();
                    dirty = true;
                }
            }
        }
        if self.status_text != self.status_seen {
            self.status_seen.clone_from(&self.status_text);
            self.status_deadline = if self.status_text.is_empty()
                || self.status_text.starts_with("Login:")
                || self.feed_error.is_some()
            {
                None
            } else {
                Some(std::time::Instant::now() + std::time::Duration::from_secs(6))
            };
        }
        if self
            .status_deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.status_text.clear();
            self.status_seen.clear();
            self.status_deadline = None;
            dirty = true;
        }

        // Poll thumbnail loading. Animated media only requests redraws while
        // visible; there is no permanent animation timer when the page is hidden.
        if self.thumbs.poll_loaded() || self.thumbs.animation_due() {
            dirty = true;
        }

        // Poll mpv playback status
        let was_playing = self.player.status.is_alive;
        if self.player.poll_updates() {
            if let Some(error) = &self.player.status.playback_error {
                self.status_text = format!("Playback error: {error}");
            } else if self.player.status.stall_error && !self.status_text.contains("stalled") {
                self.status_text =
                    "Playback error: stream stalled (check ~/.cache/yute/mpv.log)".to_string();
            }
            dirty = true;
        }

        if self.player.status_matches_video()
            && self.player.status.file_loaded
            && !self.config.playback.use_user_mpv_config
        {
            if let Some(id) = self.player.current_video_id() {
                let remote = id.len() == 11
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
                if let Some(seconds) = self.adaptive_buffer.sample(
                    std::time::Instant::now(),
                    self.config.playback.adaptive_buffering && remote,
                    id,
                    self.config.playback.stream_cache_seconds,
                    &self.player.status,
                ) {
                    for name in ["cache-secs", "demuxer-readahead-secs"] {
                        self.player
                            .send_command(yute_core::player::ipc::IpcCommand::SetProperty(
                                name,
                                serde_json::json!(seconds),
                            ));
                    }
                }
            }
        }
        self.checkpoint_playback(false);
        dirty |= self.expire_sleep_timer();
        if self.player.status_matches_video()
            && self.player.status.file_loaded
            && !self.player.status.paused
            && !self.player.status.seeking
            && !self.player.status.paused_for_cache
            && !self.player.status.eof_reached
        {
            if let Some(tracker) = self.sponsor_tracker.as_mut() {
                if self.player.current_video_id() == Some(tracker.video_id.as_str()) {
                    if let Some((target, msg)) = tracker.check_position(self.player.status.time_pos)
                    {
                        if target < self.player.status.duration {
                            self.player.send_command(
                                yute_core::player::ipc::IpcCommand::SeekExact(target),
                            );
                            self.status_text = msg;
                            dirty = true;
                        }
                    }
                }
            }
        }

        // Periodic tracking pings with real mpv time-pos
        if !self.private_session
            && self.config.playback.mark_watched
            && self.player.is_alive()
            && self.player.status.file_loaded
            && !self.player.status.paused
        {
            let pos = self.player.status.time_pos;
            if let Some(ref mut tracker) = self.watch_tracker {
                if !tracker.playback_ping_sent && pos > 0.0 {
                    tracker.playback_ping_sent = true;
                    let backend = Arc::clone(&self.backend);
                    let vid = tracker.video_id.clone();
                    let cpn = tracker.cpn.clone();
                    tokio::spawn(async move {
                        let _ = backend.ping_playback(&vid, &cpn).await;
                    });
                }
                if tracker.should_ping_watchtime(pos) {
                    let (st, et, cmt) = tracker.record_ping(pos);
                    let backend = Arc::clone(&self.backend);
                    let vid = tracker.video_id.clone();
                    let cpn = tracker.cpn.clone();
                    tokio::spawn(async move {
                        let _ = backend.ping_watchtime(&vid, &cpn, st, et, cmt, false).await;
                    });
                }
            }
        }

        // Automatically return from watch screen when mpv closes and send final watchtime ping
        if was_playing && !self.player.status.is_alive {
            if let Some(tracker) = self
                .watch_tracker
                .take()
                .filter(|_| !self.private_session && self.config.playback.mark_watched)
            {
                let final_pos = self.player.status.time_pos;
                if final_pos > 0.0 {
                    let backend = Arc::clone(&self.backend);
                    tokio::spawn(async move {
                        let _ = backend
                            .ping_watchtime(
                                &tracker.video_id,
                                &tracker.cpn,
                                tracker.last_ping_pos,
                                final_pos,
                                final_pos,
                                true,
                            )
                            .await;
                    });
                }
            }
            if self.screen == Screen::Watch {
                self.nav_back();
                self.status_text = match &self.player.status.playback_error {
                    Some(error) => format!("Playback error: {error}"),
                    None => "Playback finished".to_string(),
                };
                dirty = true;
            }
        }

        dirty
    }
}

fn backend_for_session(
    _config: &Config,
    auth: Arc<std::sync::Mutex<AuthContext>>,
) -> Arc<BackendChain> {
    Arc::new(BackendChain::new(vec![
        Box::new(InnerTubeBackend::from_arc(auth)),
        Box::new(YtDlpBackend::new(None, None)),
    ]))
}
