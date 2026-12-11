use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    // Navigation
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
    PageDown,
    PageUp,
    HalfPageDown,
    HalfPageUp,
    CycleFocusForward,
    CycleFocusBackward,
    ToggleSidebar,
    FocusSidebar,
    FocusPane(u8),
    PrevChip,
    NextChip,
    FocusSearch,
    Filter,
    PrevFilter,
    NextFilter,
    Refresh,
    HardRefresh,
    NavHome,
    NavWatch,
    NavSubs,
    NavHistory,
    NavWatchLater,
    NavPlaylists,
    NavLiked,
    NavLocal,
    NavQueue,
    NavSettings,
    NavAccounts,
    NavChannel,
    NavBackHistory,
    NavForwardHistory,
    Back,
    Quit,
    ForceQuit,
    CommandLine,
    Help,
    Redraw,
    CenterSelection,
    AlignTop,
    AlignBottom,

    // Cards / lists
    PlayDefault,
    Download,
    PlayAll,
    ItemActions,
    PlayWindow,
    OpenBrowser,
    QueueAppend,
    QueuePrepend,
    ToggleSelect,
    ToggleViewMode,
    SelectAll,
    ToggleInfo,
    ToggleText,
    YankUrl,
    YankTitleAndUrl,
    MarkWatched,
    AddToWatchLater,

    // Watch screen / mpv
    PauseResume,
    SeekBack5,
    SeekForward5,
    SeekBack30,
    SeekForward30,
    NextItem,
    PrevItem,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    SpeedDown,
    SpeedUp,
    PrevChapter,
    NextChapter,
    CycleSubtitles,
    ToggleSponsorBlock,
    ToggleChat,
    ToggleDescription,
    ToggleFullscreen,
    ToggleAutoplay,
    ToggleStats,
    StopPlayback,
    LikeVideo,
    DislikeVideo,
    ToggleSubscribe,
    ToggleComments,
    FocusSuggestions,
    ComposeComment,
    ReplyComment,
    DeleteComment,
    OpenDescriptionLink,
}

/// Normal bindings shared by dispatch and keyboard help.
pub const BINDINGS: &[(char, Action, &str)] = &[
    ('h', Action::Left, "Previous column"),
    ('j', Action::Down, "Next row"),
    ('k', Action::Up, "Previous row"),
    ('l', Action::Right, "Next column"),
    ('G', Action::Last, "Last item"),
    ('b', Action::ToggleSidebar, "Toggle sidebar"),
    ('H', Action::NavBackHistory, "Back in route history"),
    ('L', Action::NavForwardHistory, "Forward in route history"),
    ('/', Action::FocusSearch, "Search"),
    (':', Action::CommandLine, "Command line"),
    ('?', Action::Help, "Keyboard help"),
    ('f', Action::Filter, "Cycle content type"),
    ('J', Action::NextFilter, "Next content tab"),
    ('K', Action::PrevFilter, "Previous content tab"),
    ('r', Action::Refresh, "Refresh/retry"),
    ('a', Action::QueueAppend, "Add to queue"),
    ('w', Action::AddToWatchLater, "Toggle Watch Later"),
    ('+', Action::LikeVideo, "Like / remove rating"),
    ('-', Action::DislikeVideo, "Dislike / remove rating"),
    ('S', Action::ToggleSubscribe, "Subscribe / unsubscribe"),
    ('d', Action::Download, "Download selected entity"),
    ('p', Action::PlayAll, "Play playlist"),
    ('c', Action::NavChannel, "Open channel"),
    (
        'T',
        Action::ToggleText,
        "Toggle original/transliterated selected title",
    ),
    ('v', Action::ToggleViewMode, "Grid/list"),
    ('[', Action::PrevChip, "Previous channel tab"),
    (']', Action::NextChip, "Next channel tab"),
];
pub const G_BINDINGS: &[(char, Action, &str)] = &[
    ('g', Action::First, "First item"),
    ('h', Action::NavHome, "Home"),
    ('s', Action::NavSubs, "Subscriptions"),
    ('y', Action::NavHistory, "History"),
    ('w', Action::NavWatchLater, "Watch Later"),
    ('l', Action::NavLiked, "Liked"),
    ('p', Action::NavPlaylists, "Playlists"),
    ('q', Action::NavQueue, "Queue"),
    ('v', Action::NavLocal, "Local"),
    ('a', Action::NavAccounts, "Account"),
    (',', Action::NavSettings, "Settings"),
    ('n', Action::NavWatch, "Now Playing"),
    ('c', Action::NavChannel, "Channel"),
];

/// Aliases, action, help text and whether a numeric repeat applies.
pub const WATCH_BINDINGS: &[(&str, Action, &str, bool)] = &[
    ("j", Action::Down, "Move/scroll down", true),
    ("k", Action::Up, "Move/scroll up", true),
    ("h", Action::Left, "Previous Watch section", false),
    ("l", Action::Right, "Next Watch section", false),
    ("d", Action::ToggleDescription, "Description", false),
    ("c", Action::ToggleComments, "Comments", false),
    ("w", Action::FocusSuggestions, "Video suggestions", false),
    (
        "+=",
        Action::LikeVideo,
        "Like video / focused comment",
        false,
    ),
    (
        "-",
        Action::DislikeVideo,
        "Dislike video / focused comment",
        false,
    ),
    ("n", Action::ComposeComment, "Write a comment", false),
    (
        "r",
        Action::ReplyComment,
        "Reply to selected comment",
        false,
    ),
    (
        "x",
        Action::DeleteComment,
        "Delete your selected comment",
        false,
    ),
    (
        "O",
        Action::OpenDescriptionLink,
        "Open selected description link",
        false,
    ),
    (
        "o",
        Action::OpenBrowser,
        "Open current video in browser",
        false,
    ),
    ("[", Action::PrevChip, "Previous description link", false),
    ("]", Action::NextChip, "Next description link", false),
];

/// Non-character bindings that are also part of the public keyboard contract.
pub const CORE_BINDINGS: &[(&str, Action, &str)] = &[
    ("←", Action::Left, "Previous column"),
    ("↓", Action::Down, "Next row"),
    ("↑", Action::Up, "Previous row"),
    ("→", Action::Right, "Next column"),
    ("Enter", Action::PlayDefault, "Open/play selected entity"),
    ("Shift-Enter", Action::ItemActions, "Open item actions"),
    ("Esc", Action::Back, "Back / close"),
    ("Tab", Action::CycleFocusForward, "Next pane"),
    ("Shift-Tab", Action::CycleFocusBackward, "Previous pane"),
    ("Ctrl-d", Action::HalfPageDown, "Half page down"),
    ("Ctrl-u", Action::HalfPageUp, "Half page up"),
    ("Ctrl-f", Action::PageDown, "Page down"),
    ("Ctrl-b", Action::PageUp, "Page up"),
    ("Ctrl-o", Action::NavBackHistory, "Back in route history"),
    (
        "Ctrl-i",
        Action::NavForwardHistory,
        "Forward in route history",
    ),
    ("Ctrl-l", Action::Redraw, "Redraw terminal"),
    ("Ctrl-c", Action::ForceQuit, "Quit yute"),
    ("R", Action::HardRefresh, "Hard refresh"),
    ("Space e", Action::FocusSidebar, "Focus/toggle sidebar"),
    ("Alt-e", Action::FocusSidebar, "Focus/toggle sidebar"),
    ("yy", Action::YankUrl, "Copy selected URL"),
    ("zz", Action::CenterSelection, "Center selected row"),
    ("zt", Action::AlignTop, "Align selected row to top"),
    ("zb", Action::AlignBottom, "Align selected row to bottom"),
];

// Numeric pane keys are context-specific so feed counts remain available.
const PANE_BINDINGS: &[(char, u8, &str, &str)] = &[
    (
        '1',
        1,
        "Focus navigation (Settings/Watch)",
        "Focus navigation sidebar",
    ),
    (
        '2',
        2,
        "Focus groups or video (Settings/Watch)",
        "Focus main pane or groups",
    ),
    (
        '3',
        3,
        "Focus preferences or comments (Settings/Watch)",
        "Focus preferences or comments",
    ),
];

pub fn direct_pane(key: KeyEvent, allow_bare: bool) -> Option<u8> {
    if key.modifiers != KeyModifiers::ALT && !(allow_bare && key.modifiers.is_empty()) {
        return None;
    }
    PANE_BINDINGS
        .iter()
        .find_map(|(ch, pane, _, _)| (key.code == KeyCode::Char(*ch)).then_some(*pane))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingHelp {
    pub key: String,
    pub action: Action,
    pub description: &'static str,
    pub watch_only: bool,
}

// Extra aliases are intentionally limited to unused Alt-letter chords. Existing
// modal, quit, pane, count and Vim prefix handling cannot be overridden.
fn named_action(name: &str) -> Option<(Action, &'static str, bool)> {
    use Action::*;
    Some(match name {
        "home" => (NavHome, "Home", false),
        "settings" => (NavSettings, "Settings", false),
        "queue" => (NavQueue, "Queue", false),
        "watch" => (NavWatch, "Now Playing", false),
        "subscriptions" => (NavSubs, "Subscriptions", false),
        "search" => (FocusSearch, "Search", false),
        "help" => (Help, "Keyboard help", false),
        "refresh" => (Refresh, "Refresh", false),
        "up" => (Up, "Previous row", false),
        "down" => (Down, "Next row", false),
        "left" => (Left, "Previous column", false),
        "right" => (Right, "Next column", false),
        "first" => (First, "First item", false),
        "last" => (Last, "Last item", false),
        "page-up" => (PageUp, "Page up", false),
        "page-down" => (PageDown, "Page down", false),
        "play" => (PlayDefault, "Play selected", false),
        "download" => (Download, "Download", false),
        "queue-append" => (QueueAppend, "Append queue", false),
        "queue-prepend" => (QueuePrepend, "Prepend queue", false),
        "history" => (NavHistory, "History", false),
        "playlists" => (NavPlaylists, "Playlists", false),
        "local" => (NavLocal, "Local videos", false),
        "liked" => (NavLiked, "Liked", false),
        "watch-later" => (NavWatchLater, "Watch Later", false),
        "accounts" => (NavAccounts, "Accounts", false),
        "view" => (ToggleViewMode, "Grid/list", false),
        "filter" => (Filter, "Content filter", false),
        "stats" => (ToggleStats, "Playback statistics", true),
        "pause" => (PauseResume, "Play/pause", true),
        "seek-back" => (SeekBack5, "Seek backward", true),
        "seek-forward" => (SeekForward5, "Seek forward", true),
        "next" => (NextItem, "Next video", true),
        "previous" => (PrevItem, "Previous video", true),
        "volume-up" => (VolumeUp, "Volume up", true),
        "volume-down" => (VolumeDown, "Volume down", true),
        "mute" => (ToggleMute, "Mute", true),
        "speed-up" => (SpeedUp, "Increase speed", true),
        "speed-down" => (SpeedDown, "Decrease speed", true),
        "chapter-next" => (NextChapter, "Next chapter", true),
        "chapter-prev" => (PrevChapter, "Previous chapter", true),
        "subtitles" => (CycleSubtitles, "Cycle subtitles", true),
        "fullscreen" => (ToggleFullscreen, "Fullscreen", true),
        "description" => (ToggleDescription, "Description", true),
        "chat" => (ToggleChat, "Live chat", true),
        "autoplay" => (ToggleAutoplay, "Autoplay", true),
        "stop" => (StopPlayback, "Stop playback", true),
        _ => return None,
    })
}

fn single_overrides(
    keys: &crate::config::KeyConfig,
    watch: bool,
) -> Vec<(char, Action, &'static str)> {
    let map = if watch { &keys.watch } else { &keys.normal };
    map.iter()
        .filter_map(|(key, name)| {
            let mut chars = key.chars();
            let ch = chars.next()?;
            if chars.next().is_some()
                || !ch.is_ascii_graphic()
                || ch.is_ascii_digit()
                || matches!(
                    ch,
                    'g' | 'z' | 'q' | 'Q' | 'H' | 'L' | ':' | '?' | '/' | 'y'
                )
            {
                return None;
            }
            if [
                &keys.sidebar,
                &keys.sidebar_alt,
                &keys.copy_url,
                &keys.center,
                &keys.quit,
            ]
            .iter()
            .any(|b| b.starts_with(ch))
            {
                return None;
            }
            let (action, description, watch_only) = named_action(name)?;
            if watch_only && !watch {
                return None;
            }
            Some((ch, action, description))
        })
        .collect()
}

fn extra_bindings(keys: &crate::config::KeyConfig) -> Vec<(char, Action, &'static str, bool)> {
    let mut result = Vec::new();
    for (key, name) in &keys.shortcuts {
        let Some(ch) = key.strip_prefix("alt-").and_then(|v| {
            let mut chars = v.chars();
            let ch = chars.next()?;
            (ch.is_ascii_lowercase() && chars.next().is_none() && ch != 'e').then_some(ch)
        }) else {
            continue;
        };
        if [&keys.sidebar, &keys.sidebar_alt]
            .iter()
            .any(|v| v.eq_ignore_ascii_case(key))
        {
            continue;
        }
        let Some((action, description, watch_only)) = named_action(name) else {
            continue;
        };
        result.push((ch, action, description, watch_only));
    }
    result
}

pub fn configured_registry(keys: &crate::config::KeyConfig) -> Vec<BindingHelp> {
    let mut result = binding_registry();
    for watch in [false, true] {
        for (ch, action, description) in single_overrides(keys, watch) {
            let key = ch.to_string();
            result.retain(|b| b.key != key || b.watch_only != watch);
            result.push(BindingHelp {
                key,
                action,
                description,
                watch_only: watch,
            });
        }
    }
    result.extend(
        extra_bindings(keys)
            .into_iter()
            .map(|(ch, action, description, watch_only)| BindingHelp {
                key: format!("Alt-{ch}"),
                action,
                description,
                watch_only,
            }),
    );
    result
}

pub fn binding_registry() -> Vec<BindingHelp> {
    let mut out = CORE_BINDINGS
        .iter()
        .map(|(key, action, description)| BindingHelp {
            key: (*key).into(),
            action: *action,
            description,
            watch_only: false,
        })
        .collect::<Vec<_>>();
    for &(key, pane, bare, alt) in PANE_BINDINGS {
        out.push(BindingHelp {
            key: key.to_string(),
            action: Action::FocusPane(pane),
            description: bare,
            watch_only: false,
        });
        out.push(BindingHelp {
            key: format!("Alt-{key}"),
            action: Action::FocusPane(pane),
            description: alt,
            watch_only: false,
        });
    }
    out.extend(
        BINDINGS
            .iter()
            .map(|(key, action, description)| BindingHelp {
                key: key.to_string(),
                action: *action,
                description,
                watch_only: false,
            }),
    );
    out.extend(
        G_BINDINGS
            .iter()
            .map(|(key, action, description)| BindingHelp {
                key: format!("g{key}"),
                action: *action,
                description,
                watch_only: false,
            }),
    );
    out.extend(
        WATCH_BINDINGS
            .iter()
            .flat_map(|(keys, action, description, _)| {
                keys.chars().map(move |key| BindingHelp {
                    key: key.to_string(),
                    action: *action,
                    description,
                    watch_only: true,
                })
            }),
    );
    out
}

pub fn markdown_reference() -> String {
    let mut out = String::from(
        "# Keyboard reference\n\nGenerated from the key registries in `crates/yute/src/keymap.rs`. Contextual Help and the action bar use the same registry.\n\n| Key | Context | Action |\n| --- | --- | --- |\n",
    );
    for binding in binding_registry() {
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            binding.key.replace('|', r"\|"),
            if binding.watch_only {
                "Watch"
            } else {
                "Normal"
            },
            binding.description.replace('|', r"\|"),
        ));
    }
    out.push_str("\nHome adds one route-specific safety rule: plain `q` opens the quit confirmation when `[ui].confirm_quit = true`; text-entry modes still receive the literal character.\n");
    out
}

pub fn binding_for_action(action: Action, watch: bool) -> Option<BindingHelp> {
    let registry = binding_registry();
    if watch {
        if let Some(binding) = registry
            .iter()
            .find(|binding| binding.action == action && binding.watch_only)
        {
            return Some(binding.clone());
        }
    }
    registry
        .into_iter()
        .find(|binding| binding.action == action && !binding.watch_only)
}

pub fn preferred_binding(action: Action) -> Option<BindingHelp> {
    binding_for_action(action, false)
}

#[derive(Default)]
pub struct KeymapState {
    count_buf: String,
    prefix_char: Option<char>,
    prefix_at: Option<std::time::Instant>,
}

impl KeymapState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle_key(&mut self, key: KeyEvent, in_watch: bool) -> Option<(Action, usize)> {
        self.handle_key_with_config(key, in_watch, &crate::config::KeyConfig::default())
    }

    pub fn handle_key_with_config(
        &mut self,
        key: KeyEvent,
        in_watch: bool,
        keys: &crate::config::KeyConfig,
    ) -> Option<(Action, usize)> {
        if self.prefix_at.is_some_and(|at| at.elapsed().as_secs() >= 4) {
            self.prefix_char = None;
            self.prefix_at = None;
        }
        let key = normalize_key(key);
        let code = key.code;
        let mods = key.modifiers;
        let two = |binding: &str| -> Option<(char, char)> {
            let binding = binding.trim();
            let parts = binding.split_whitespace().collect::<Vec<_>>();
            if parts.len() == 2 {
                let first = if parts[0].eq_ignore_ascii_case("space") {
                    ' '
                } else {
                    parts[0].chars().next()?
                };
                let second = parts[1].chars().next()?;
                return Some((first, second));
            }
            let chars = binding.chars().collect::<Vec<_>>();
            if chars.len() == 2 {
                Some((chars[0], chars[1]))
            } else {
                None
            }
        };
        let modified = |binding: &str| -> Option<(KeyModifiers, char)> {
            let binding = binding.trim().to_ascii_lowercase();
            let (modifier, key) = binding.split_once('-')?;
            let modifier = match modifier {
                "alt" => KeyModifiers::ALT,
                "ctrl" | "control" => KeyModifiers::CONTROL,
                _ => return None,
            };
            Some((modifier, key.chars().next()?))
        };
        let single = |binding: &str| -> Option<char> {
            let binding = binding.trim();
            if binding.eq_ignore_ascii_case("space") {
                return Some(' ');
            }
            let mut chars = binding.chars();
            let first = chars.next()?;
            chars.next().is_none().then_some(first)
        };

        // Quit now
        if mods == KeyModifiers::CONTROL && code == KeyCode::Char('c') {
            return Some((Action::ForceQuit, 1));
        }

        for binding in [&keys.sidebar, &keys.sidebar_alt] {
            if let Some((modifier, expected)) = modified(binding) {
                if mods == modifier && code == KeyCode::Char(expected) {
                    return Some((Action::FocusSidebar, 1));
                }
            }
        }
        if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            match code {
                KeyCode::Char('H') => return Some((Action::NavBackHistory, 1)),
                KeyCode::Char('L') => return Some((Action::NavForwardHistory, 1)),
                _ => {}
            }
        }

        if let Some((_, action, _, _)) =
            extra_bindings(keys)
                .into_iter()
                .find(|(c, _, _, watch_only)| {
                    mods == KeyModifiers::ALT
                        && code == KeyCode::Char(*c)
                        && (!watch_only || in_watch)
                })
        {
            self.prefix_char = None;
            self.prefix_at = None;
            self.take_count();
            return Some((action, 1));
        }

        // Multi-key handler. `g` stays Vim-like; a small set of frequently
        // customized actions can be rebound in config.toml without rebuilding Yute.
        if let Some(prefix) = self.prefix_char {
            self.prefix_char = None;
            self.prefix_at = None;
            let count = self.take_count();
            if let KeyCode::Char(c) = code {
                for (binding, action) in [
                    (&keys.sidebar, Action::FocusSidebar),
                    (&keys.sidebar_alt, Action::FocusSidebar),
                    (&keys.copy_url, Action::YankUrl),
                    (&keys.center, Action::CenterSelection),
                    (&"zt".to_string(), Action::AlignTop),
                    (&"zb".to_string(), Action::AlignBottom),
                    (&keys.quit, Action::Quit),
                ] {
                    if two(binding).is_some_and(|pair| pair == (prefix, c)) {
                        return Some((action, count));
                    }
                }
                if prefix == 'g' {
                    if c == 'o' {
                        return Some((Action::NavSettings, count));
                    }
                    return G_BINDINGS
                        .iter()
                        .find(|(key, _, _)| *key == c)
                        .map(|(_, action, _)| (*action, count));
                }
            }
            return None;
        }

        // Digit prefix for counts (1..9, or 0 if count_buf is not empty)
        if mods.is_empty() {
            if let KeyCode::Char(c) = code {
                if c.is_ascii_digit() && (c != '0' || !self.count_buf.is_empty()) {
                    self.count_buf.push(c);
                    return None;
                }
            }
        }

        let count = self.take_count();

        if mods.is_empty() {
            if let KeyCode::Char(c) = code {
                for (binding, action) in [
                    (&keys.copy_url, Action::YankUrl),
                    (&keys.center, Action::CenterSelection),
                    (&"zt".to_string(), Action::AlignTop),
                    (&"zb".to_string(), Action::AlignBottom),
                    (&keys.quit, Action::Quit),
                    (&keys.sidebar, Action::FocusSidebar),
                ] {
                    if single(binding) == Some(c) {
                        return Some((action, count));
                    }
                }
                if [
                    &keys.sidebar,
                    &keys.sidebar_alt,
                    &keys.copy_url,
                    &keys.center,
                    &keys.quit,
                ]
                .iter()
                .filter_map(|binding| two(binding))
                .any(|(first, _)| first == c)
                {
                    self.prefix_char = Some(c);
                    self.prefix_at = Some(std::time::Instant::now());
                    return None;
                }
            }
        }

        if !mods.intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) {
            if let KeyCode::Char(ch) = code {
                if let Some((_, action, _)) = single_overrides(keys, in_watch)
                    .into_iter()
                    .find(|(c, _, _)| *c == ch)
                {
                    return Some((action, count));
                }
            }
        }

        // Control combinations
        if mods == KeyModifiers::CONTROL {
            match code {
                KeyCode::Char('d') => return Some((Action::HalfPageDown, count)),
                KeyCode::Char('u') => return Some((Action::HalfPageUp, count)),
                KeyCode::Char('f') => return Some((Action::PageDown, count)),
                KeyCode::Char('b') => return Some((Action::PageUp, count)),
                KeyCode::Char('o') => return Some((Action::NavBackHistory, 1)),
                KeyCode::Char('i') => return Some((Action::NavForwardHistory, 1)),
                KeyCode::Char('l') => return Some((Action::Redraw, 1)),
                _ => {}
            }
        }

        if code == KeyCode::Enter && mods.contains(KeyModifiers::SHIFT) {
            return Some((Action::ItemActions, 1));
        }

        // Watch mode bindings
        if in_watch {
            if let KeyCode::Char(c) = code {
                if let Some((_, action, _, repeat)) = WATCH_BINDINGS
                    .iter()
                    .find(|(keys, _, _, _)| keys.contains(c))
                {
                    return Some((*action, if *repeat { count } else { 1 }));
                }
            }
            match code {
                KeyCode::Down => return Some((Action::Down, count)),
                KeyCode::Up => return Some((Action::Up, count)),
                KeyCode::Enter => return Some((Action::PlayDefault, 1)),
                KeyCode::Esc => return Some((Action::Back, 1)),
                _ => {}
            }
        }

        if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            if let KeyCode::Char(c) = code {
                if let Some((_, action, _)) = BINDINGS.iter().find(|(key, _, _)| *key == c) {
                    return Some((*action, count));
                }
            }
        }

        // Standard browsing bindings
        match code {
            KeyCode::Left => Some((Action::Left, count)),
            KeyCode::Down => Some((Action::Down, count)),
            KeyCode::Up => Some((Action::Up, count)),
            KeyCode::Right => Some((Action::Right, count)),
            KeyCode::Char('g') => {
                self.prefix_char = Some('g');
                self.prefix_at = Some(std::time::Instant::now());
                None
            }
            KeyCode::Tab => {
                if mods.contains(KeyModifiers::SHIFT) {
                    Some((Action::CycleFocusBackward, 1))
                } else {
                    Some((Action::CycleFocusForward, 1))
                }
            }
            KeyCode::BackTab => Some((Action::CycleFocusBackward, 1)),
            KeyCode::Char('R') => Some((Action::HardRefresh, 1)),
            KeyCode::Char('H') => Some((Action::NavBackHistory, 1)),
            KeyCode::Char('S') => Some((Action::NavSubs, 1)),
            KeyCode::Char('Y') => Some((Action::NavHistory, 1)),
            KeyCode::Char('P') => Some((Action::NavPlaylists, 1)),
            KeyCode::Char('W') => Some((Action::NavWatchLater, 1)),
            KeyCode::Char('L') => Some((Action::NavForwardHistory, 1)),
            KeyCode::Char('V') => Some((Action::NavLocal, 1)),
            KeyCode::Char('Q') => Some((Action::NavQueue, 1)),
            KeyCode::Char('O') => Some((Action::NavSettings, 1)),
            KeyCode::Esc => Some((Action::Back, 1)),
            KeyCode::Enter => Some((Action::PlayDefault, 1)),
            KeyCode::Char('w') => Some((Action::PlayWindow, 1)),
            KeyCode::Char('o') => Some((Action::OpenBrowser, 1)),
            KeyCode::Char('A') | KeyCode::Char('C') => Some((Action::NavAccounts, 1)),
            KeyCode::Char('x') => Some((Action::ToggleSelect, 1)),
            KeyCode::Char('i') => Some((Action::ToggleInfo, 1)),
            KeyCode::Char('s') => Some((Action::ToggleSubscribe, 1)),
            KeyCode::Char('m') => Some((Action::MarkWatched, 1)),
            _ => None,
        }
    }

    pub fn has_pending(&self) -> bool {
        self.prefix_at.is_some()
    }

    pub fn which_key_visible(&mut self) -> bool {
        let Some(at) = self.prefix_at else {
            return false;
        };
        if at.elapsed().as_secs() >= 4 {
            self.prefix_char = None;
            self.prefix_at = None;
            return false;
        }
        self.prefix_char == Some('g') && at.elapsed().as_millis() >= 400
    }

    fn take_count(&mut self) -> usize {
        if self.count_buf.is_empty() {
            1
        } else {
            let cnt = self.count_buf.parse::<usize>().unwrap_or(1).max(1);
            self.count_buf.clear();
            cnt
        }
    }
}

/// Terminals may report shifted ASCII as lowercase+SHIFT or uppercase.
pub fn normalize_key(mut key: KeyEvent) -> KeyEvent {
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        if let KeyCode::Char(c) = key.code {
            key.code = KeyCode::Char(match c {
                ';' => ':',
                '/' => '?',
                c if c.is_ascii_lowercase() => c.to_ascii_uppercase(),
                c => c,
            });
        }
    }
    key
}

#[cfg(test)]
mod configurable_alias_tests {
    use super::*;
    #[test]
    fn configured_aliases_respect_reserved_keys_and_watch_scope() {
        let mut keys = crate::config::KeyConfig::default();
        for (k, v) in [
            ("alt-t", "settings"),
            ("alt-e", "queue"),
            ("alt-1", "home"),
            ("alt-z", "stats"),
            ("alt-x", "unknown"),
        ] {
            keys.shortcuts.insert(k.into(), v.into());
        }
        let mut state = KeymapState::new();
        let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        assert_eq!(
            state.handle_key_with_config(alt('t'), false, &keys),
            Some((Action::NavSettings, 1))
        );
        assert_eq!(
            state.handle_key_with_config(alt('e'), false, &keys),
            Some((Action::FocusSidebar, 1))
        );
        assert_eq!(
            state.handle_key_with_config(alt('z'), true, &keys),
            Some((Action::ToggleStats, 1))
        );
        assert_eq!(state.handle_key_with_config(alt('z'), false, &keys), None);
        assert!(configured_registry(&keys)
            .iter()
            .any(|b| b.key == "Alt-t" && b.action == Action::NavSettings));
    }
}

#[cfg(test)]
mod override_tests {
    use super::*;
    #[test]
    fn overrides_are_contextual_and_cannot_replace_reserved_prefixes() {
        let mut cfg = crate::config::KeyConfig::default();
        cfg.normal.insert("j".into(), "up".into());
        cfg.watch.insert("j".into(), "pause".into());
        cfg.normal.insert("q".into(), "down".into());
        cfg.normal.insert("g".into(), "play".into());
        let mut state = KeymapState::new();
        let press = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert_eq!(
            state.handle_key_with_config(press('j'), false, &cfg),
            Some((Action::Up, 1))
        );
        assert_eq!(
            state.handle_key_with_config(press('j'), true, &cfg),
            Some((Action::PauseResume, 1))
        );
        assert_eq!(
            state.handle_key_with_config(press('q'), false, &cfg),
            KeymapState::new().handle_key_with_config(press('q'), false, &Default::default())
        );
        assert_eq!(state.handle_key_with_config(press('g'), false, &cfg), None);
    }
}
