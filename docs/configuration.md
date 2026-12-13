# Configuration notes

Configuration is read from `$XDG_CONFIG_HOME/yute/config.toml` (default
`~/.config/yute/config.toml`); legacy `~/.config/ytui/config.toml` is a fallback.
Cache uses `$XDG_CACHE_HOME/yute`; encrypted data uses `$XDG_DATA_HOME/yute`.
Runtime state such as per-account command/search history uses `$XDG_STATE_HOME/yute`
(default `~/.local/state/yute`). History files are replaced atomically and contain
only the entered query/command strings, never OAuth material.

```toml
[general]
icons = "auto" # auto, nerd, unicode, ascii, none

[ui]
sidebar_at_launch = "remember" # show, hide, remember
subscriptions_strip = "on"     # on, compact, off
confirm_quit = true             # q on Home asks; No is selected by default

[grid]
columns = 0 # Auto; or a fixed value from 1 through 8
density = "auto" # auto, comfortable, compact, dense
card_avatars = "auto" # auto, on, off
min_card_width = 30
sidebar_expanded = false # remembered explicit state when sidebar_at_launch = "remember"

[content]
shorts = "hide" # never, hide, show
members = "show" # show, dim, hide

[search]
remember = true # persist up to 200 deduplicated queries per account

[keys]
quit = "" # other-route normal-mode quit binding; Home q has its safety rule above

[playback]
max_resolution = "1080p"
network_engine = "auto" # auto, mpv, proxy
enhanced_bitrate = true # default for direct MPV
prefer_original_audio = true
audio_only = false # opt-in, next ordinary direct playback
remember_channel_speed = true
stream_cache_seconds = 20 # 64 MiB forward / 16 MiB backward; larger choices remain available
```

Supported saved limits are 480p, 720p, 1080p, 1440p, 2160p and best. Automatic
bounded selectors exclude unknown heights and have no unrestricted fallback.
The media overlay permits a manual format override without changing saved config.

Playback preferences include `default_quality`, `max_resolution`,
`network_engine = "auto|mpv|proxy"`, `stream_cache_seconds`,
`preferred_codec = "auto|av1|vp9|h264"`, and
`preferred_audio_codec = "auto|opus|aac"`. Automatic resolution respects the lower
of the default and maximum quality, then the preferred codec with a compatible
fallback. `enhanced_bitrate = true` (or `:set enhanced-bitrate on`) instead
ranks exposed formats by language preference, resolution, frame rate, then
bitrate using the existing yt-dlp hook. It overrides video codec preference
but retains the resolution ceiling and audio codec preference. Manual
selectors are unchanged. The setting applies when the next video is opened;
explicit proxy transport retains its own selection policy. A higher bitrate does not
guarantee improved visual quality across codecs or access to restricted
formats. Watch displays the measured MPV video/audio bitrates when available.
`audio_language` and `subtitle_language` accept MPV language lists or
`"auto"`. Changes to an already running MPV process require restarting playback.
`:play-select` and `:audio` select actual streams for one playback; an explicit
format selection does not permanently enable audio-only mode.
`:audio-only on` saves an audio-only preference for subsequent ordinary direct
MPV playback, preferring separate audio representations and disabling video
decoding. A combined format is a bounded fallback where no audio-only stream
is exposed. `:audio-only off` restores video playback. Explicit manual format
selection and forced proxy retain their existing policies.
`:repeat on|off` controls whole-video looping and `:ab-loop 30 60` or
`:ab-loop 1:20 2:30` repeats a bounded section. `:ab-loop off` clears it.
Endpoints must be ordered and within the known media duration. Both modes reset
on opening another video; MPV owns the actual looping, not a Yute polling task.

Original audio is preferred when yt-dlp exposes original-language metadata and
the audio-language setting is automatic. Unknown metadata uses normal fallback.
Use `:set original-audio off` to disable the explicit original-track filter.
`:speed 1.5` and Yute's speed shortcuts remember the speed per known channel
in local configuration (up to 256 entries); 1.0 removes the override.
`:set remember-channel-speed off` disables this preference. Changes made
directly inside MPV are not persisted by Yute.
`:chapter next`, `:chapter prev` and `:chapter 3` navigate chapters; the
description marks the active chapter, with MPV chapters as a fallback.
Watch reports hardware decoding and dropped frames when MPV supplies them.
Direct YouTube playback attempts one fresh resolution on an expired stalled
stream or qualifying playback error, retaining the selected video and position.
`:dearrow` optionally requests community branding for the selected video
(or current Watch video) using a four-character SHA-256 prefix. Its thumbnail
request sends the public video ID and timestamp to DeArrow; no credentials
are sent. Untrusted submissions are ignored, and unavailable or mismatched
thumbnail frames fall back to YouTube artwork. No feed-wide background requests.
The replacement is session-local; refreshing the feed restores its originals.

### Local playback state and optional controls

Per-account playback state is stored atomically under
`$XDG_STATE_HOME/yute/playback-<account-digest>.json` (or
`~/.local/state/yute/`). The queue and resume map are each limited to 512
entries, with a 4 MiB file limit. Positions are checkpointed at most every
30 seconds during playback, on queue changes and before switching/stopping/
quitting; rewinding before 10 seconds clears an existing resume position.
Completed media clears its position; live media is not recorded. Invalid
telemetry does not erase valid saved progress. Queue updates are coalesced. Unreadable state is preserved rather
than overwritten. Queue repeat and shuffle are explicit commands:
`:queue repeat on|off`, `:queue shuffle`. With autoplay enabled, actual
MPV end-of-file advances the queue. Manual and automatic next actions reserve
the head until MPV confirms that the matching file loaded. A failed load keeps
the entry available for `:next` retry or removal. Upcoming and members-only
items remain available. If the queue is edited during a pending load, the
reservation is abandoned rather than deleting a potentially different entry.
Failures after file-loaded can still consume an item.

`:subtitles list` shows MPV's loaded subtitle tracks, including language,
title and selected status; `:subtitles <track-id>`, `:subtitles next` and
`:subtitles off` control the current media. This does not download extra
caption tracks or guarantee a remote video supplies captions.

`:sponsorblock on|off` opts into sponsor-only skipping for the current
session (off by default). It sends the public video ID to SponsorBlock once
per selected video, bounds the response, cancels obsolete requests and skips
only valid segments in the current media. Network failure leaves ordinary
playback unchanged. No additional scripts or polling worker are required.

`:sleep <minutes>` (1–1440) schedules a single stop deadline; `:sleep off`
cancels it. The timer is session-local.

Launch `yute --private` for a temporary guest profile with isolated HOME,
XDG config/data/state/cache directories, no normal account hydration, no
saved playback/history, no sign-in or downloads, and no watchtime tracking.
The temporary profile is removed on ordinary exit. SponsorBlock is disabled
in private mode. This is local profile isolation, not network anonymity;
external applications, YouTube/network operators, system logs or an abrupt
process kill can leave traces.

`network_engine = "auto"` and `"mpv"` use direct MPV transport. The
experimental `"proxy"` option explicitly selects finite-range transport and
validates media identities and byte ranges. Earlier proxy-first performance
measurements describe the previous policy. The proxy
binds only to loopback, resolves anonymously with yt-dlp, never receives Yute
OAuth/cookies and terminates with the playback session. See
[playback-network.md](playback-network.md) for the seek harness and measurements.

```toml
[downloads]
directory = "~/Videos/Yute"
video_quality = "1080p"
audio_mode = "best" # best, opus, aac, mp3, flac, m4a
playlist_subdirectories = true
write_metadata = false
write_thumbnail = false
write_subtitles = false
keep_partial = true
```

Downloads run in one owned asynchronous yt-dlp process. Playlist video quality
is a ceiling per item, with best available audio; it does not demand the same
resolution from every video. Playlist subdirectories use a sanitized title and
ordered filenames. A per-job local video-ID archive permits retrying without
redownloading completed items. Cancelling terminates the owned process; partial
files remain for yt-dlp resume when enabled. Archive skips and unavailable-item
categories are not separately counted in the current summary.

Original audio choices do not transcode. MP3, FLAC and M4A are explicitly labelled
conversions and require ffmpeg; ffmpeg may also be needed to merge separate
video/audio streams. Extraction is anonymous and does not receive OAuth tokens
or legacy cookies, so private or restricted downloads can fail explicitly.

`:download` opens the selection menu. Examples:

```text
:download video 1080p
:download audio best
:download playlist video 720p
:download playlist audio opus
```

An explicitly requested single-video resolution is checked against available
formats. Invalid quality text is rejected instead of silently selecting best.


Auto uses portable Unicode unless `YUTE_NERD_FONT=1` opts into Nerd Fonts. Set
`icons = "nerd"` for a terminal configured with Iosevka Nerd Font. `[ui].icons`,
when present, overrides `[general].icons`. No font query blocks the render loop.
Grid Auto uses the pane width after sidebar allocation; resizing does not refetch.
Existing configs keep other settings. The local installation was backed up before
selecting Auto columns and Nerd icons; the legacy ytui config was left untouched.
`yute doctor` checks TOML/type validity and reports malformed configs without values.


## Feed density, subscriptions and membership

`density = "auto"` chooses a compactness level from available terminal height. `comfortable` keeps the older taller text stack, while `compact` and `dense` reserve space for more complete 16:9 rows. Auto never renders a partial bottom row. `card_avatars` controls the two-cell channel avatar beside video titles on wide cards.

`[ui].subscriptions_strip` controls the channel strip on Subscriptions. `on` uses 3–4 rows when space permits, `compact` fixes the strip to three rows, and `off` hides it. The strip supports h/l channel movement, j into the feed, k from the feed, Space to filter by a channel, Esc to clear the filter, and a bounded overflow/All slot. New-content dots are derived from the newest visible subscription upload and account-scoped last-seen state.

`[content].members` is `show`, `dim`, or `hide`. Members-only cards never start MPV directly; they open an access modal. Members-first/early-access cards remain playable when YouTube exposes them as playable. See [members.md](members.md).

Search/command histories are capped at 200 unique entries per account. Search persistence can be disabled with `[search].remember = false`; command history remains persisted. Use `:history clear search|command|all` for explicit removal.

## Themes and live reload

```toml
[general]
theme = "terminal"
theme_dark = "gruvbox-dark"
theme_light = "gruvbox-light"
graphics = "auto" # auto, kitty, iterm2, sixel, halfblocks, off

[ui]
action_bar = "auto" # auto or off; shown on terminals at least 30 rows tall
sidebar_channels = false # subscribed names in the tall sidebar
sidebar_at_launch = "remember" # show, hide, remember

[text]
emoji = "auto" # auto, keep, strip
scripts = "auto" # auto, native, transliterate
```

`sidebar_at_launch = "remember"` atomically persists explicit sidebar toggles in
`grid.sidebar_expanded`. A terminal narrower than 72 columns temporarily suppresses
the sidebar without overwriting that remembered preference. `show` and `hide` force
the next launch state.

`[text].scripts` controls the complex-script fallback selected by the terminal
width probe. See [text-rendering.md](text-rendering.md) for CPR measurements,
grapheme-safe rendering, transliteration limits and font coverage diagnostics.

The terminal theme uses Reset, ANSI colours and modifiers. Custom themes reside
in `~/.config/yute/themes/<name>.toml`; packaged examples are in
`crates/yute/themes/`. For example:

```toml
[roles.text]
fg = "#ebdbb2"
bg = "#282828"

[roles.selection]
modifiers = ["bold", "reversed"]
```

Available roles: `text`, `text_dim`, `border`, `border_focused`, `accent`,
`selection`, `chip_active`, `chip_idle`, `badge`, `badge_live`, `badge_mix`, `badge_members`,
`progress`, `skeleton`, `error`, `warning`, `scrollbar`, `popup`,
`popup_selected`, `status`, `action_hint`. Omitted roles inherit the terminal
styles. Colours accept `reset`, ANSI names, quoted indexes 0–255, or `#rrggbb`.
Modifiers accept `bold`, `dim`, `reversed`, and `underlined`.

`:theme terminal|auto|<name>`, `:theme list`, `:theme reload`, and `:theme check`
apply or inspect themes. Native filesystem notifications debounce config/theme
changes for 150 ms; parsing runs off the render thread. Reload events are emitted
only when the resolved theme signature changes, so ordinary settings writes do not
repaint or show a success toast. A failed theme reload keeps the previous theme and
shows one deduplicated error line. Backend or active-player changes still need a restart. `NO_COLOR` removes decorative
colours; unsupported RGB/indexed colours downgrade to the advertised palette.
Contrast warnings cover known explicit colour pairs; Reset and terminal-defined
ANSI palette entries cannot be measured without their actual RGB values. Identical
explicit foreground/background entries are still detected as zero contrast.

Auto light/dark selection uses terminal replies after first paint, with
`COLORFGBG` as a fallback. Focus events trigger re-querying; there is no idle
polling or desktop dependency. Without a reply or fallback it chooses the dark
configured theme. The TV-code QR remains scanner-oriented black on white.

## Graphics

`:graphics auto|kitty|iterm2|sixel|halfblocks|off` applies live.
`YUTE_GRAPHICS` overrides selection for one process. Auto starts with halfblocks
and requires a confirming terminal response before emitting an image protocol.
Explicitly selecting a protocol assumes the user knows it is supported. Under
tmux or zellij, Yute conservatively uses halfblocks; passthrough negotiation is
not implemented. `off` disables images. `yute doctor` reports capabilities and
configuration without exposing account secrets.

### Optional Intel-only playback (Linux Wayland)

The development `auto` selector checks active internal-panel ownership once per MPV launch. NVIDIA-owned eDP chooses the measured Intel copy path; Intel-owned eDP chooses `vaapi,vaapi-copy`. When ownership, Intel render-node identity, Wayland or driver manifests are unavailable/ambiguous, it retains MPV's normal automatic selection. `auto-safe` remains the existing default pending qualification; explicit `nvdec` is available. Hybrid zero-copy is not yet live-qualified. Intel mode loads only the existing `youtube-chat.lua` when `[chat].mode = "script"` and the file exists, with autoload disabled; SponsorBlock remains native Rust. Restart Yute to change decoder/renderer modes.


Set `hwdec = "intel-vaapi"` and `use_user_mpv_config = false` under `[playback]`, or use `:set hwdec intel-vaapi` and restart Yute. The launcher discovers an Intel DRM render node and Mesa manifests, pins only the MPV child environment, and uses `vaapi-copy` with OpenGL Wayland rendering. This avoids zero-copy display interop failures on NVIDIA-driven hybrid systems. At `stream_cache_seconds = 10`, the cache limits are 48 MiB forward and 8 MiB backward. This mode does not load arbitrary desktop MPV config or scripts; Yute's generated keyboard map is passed explicitly. To revert, set `hwdec = "auto-safe"` and restart Yute. The existing stream selector and resolver fallback are retained.

### Native playback statistics and thumbnail retention

`:stats` toggles playback diagnostics in Watch. Missing media telemetry is shown as unavailable rather than zero; output and decoder drops are separate counters. The panel uses the existing MPV IPC session.

The decoded source cache retains up to 24 MiB of image data. Static encoded covers and animated covers have estimated retained-byte budgets of 16 MiB and 8 MiB respectively, in addition to existing entry limits. Animated downloads are capped at 12 MiB, dimensions at 2048×2048 and decoding/encoding is incremental, up to 24 frames. The disk-cache setting is independent; retained-image accounting is not a process RSS or transient decoder allocation limit.

### Custom shortcuts, chapters, and local transcripts

Optional aliases under `[keys.shortcuts]` accept unused lowercase Alt-letter chords, e.g. `alt-t = "settings"`. Supported actions are home, settings, queue, watch, subscriptions, search, help, refresh and watch-only stats. Reserved or invalid chords are ignored; these are additional aliases, not arbitrary rebinding of modal keys.

Use `:chapter list` or `:chapter find <text>` for matching YouTube chapter metadata, then `:chapter <number>` to seek. `:transcript <text>` searches the current local video's same-name UTF-8 SRT/VTT file (512 KiB maximum), returning up to ten timestamped matches. Public English YouTube captions are also supported as described below.

### Local collections

Use `:lp add <name>`, `:lp show <name>`, `:lp queue <name>` and `:lp remove <name> <number>` for playlists. `:bm add <name>` saves the current non-live playback timestamp; `:bm open <name>` returns to it, including across launches. `:group add <name>`, `:group show <name>` and `:group open <name> <number>` organize explicitly selected YouTube channels. Each supports listing and removal. Names use letters, digits, hyphens and underscores. Show commands display at most ten items. Files are account-local, atomically written, bounded to 4 MiB; collections are disabled in private mode. Collection transactions use nonblocking advisory locks across instances. These are not cloud playlists or synchronized subscription feeds.

Subtitle selection now waits briefly for matching media metadata when requested during loading. It is canceled on a new playback request or stop; no additional idle timer is introduced.

### Download recovery

A new download saves one bounded, account-local checkpoint before starting. Use :download status to inspect it, :download pause to stop the owned download process group, and :download resume or :download retry to restart the last incomplete request. The saved format request, quality preference and destination are retained across relaunches. With keep_partial enabled, yt-dlp is explicitly instructed to continue partial files and avoid overwriting completed files. Partial retention does not guarantee successful remote resumption for every format or upstream server. Private mode disables the controls. The persistent queue and locking behavior are described below.

Canonical YouTube initial "loading failed" errors may trigger one fresh resolution attempt; the existing bounded stream expiry/recovery logic remains in place. Repeated failure is reported rather than looping.

### Persistent download queue (0.1.2)

A new download joins the pending FIFO when an incomplete transfer or older pending requests exist. The queue retains at most 128 requests per account; the current request is stored separately. Use:
- :download list — inspect the pending queue.
- :download next — start the next pending request.
- :download run — resume the incomplete request or start the queue, continuing sequentially until completion, failure, or pause.
- :download pause, :download resume, :download retry, :download status — control the current request.
- :download discard — abandon the incomplete request without deleting partial files.
- :download remove <number> — remove a pending entry without deleting any media.

State transactions use nonblocking advisory locks; a separate active-transfer lock prevents simultaneous downloads for one account. The persisted queue ticket makes interrupted pending-to-active handoffs recoverable. No requests start automatically at application startup.

### Browse and discover

:lp browse <name>, :bm browse and :group browse <name> open navigable local cards. Bookmarks retain the saved position. :group feed <name> fetches the first page of up to eight channels and interleaves up to 16 videos per channel, deduplicating IDs. Partial channel failures can reduce the result set. Reopen the group to refresh it.

:transcript <text> searches a local SRT/VTT sidecar or fetches public English YouTube captions on demand through the existing yt-dlp executable. The remote operation has a 45-second timeout, temporary storage and a 512 KiB caption read limit; it does not pass saved account credentials. Private mode disables remote caption requests.

:radio appends up to 20 related videos. :radio on enables refill when the playback queue becomes empty at EOF; :radio off disables refill without removing queued items. Radio uses available matching Watch metadata, bounded recent history and the existing autoplay preference; it stops if no fresh related videos remain. Existing Mix handling is retained.

### Desktop controls, key overrides and adaptive readahead

[playback] mpris = true explicitly loads a supported system mpv-mpris plugin when available in the dedicated MPV profile. The plugin provides MPV media controls through D-Bus; Yute's separate queue is not an MPV playlist. This is optional and disabled by default; custom user MPV profiles remain under user control.

[playback] adaptive_buffering = true enables opt-in adaptive readahead for remote media in the dedicated profile. After sustained healthy cache/throughput telemetry, the horizon may fall to half the configured ceiling (minimum five seconds); buffering stalls restore the ceiling. The configured byte caps remain unchanged. The policy is sampled during existing playback ticks and introduces no idle timer. Live horizon reduction was verified with a corrected configuration in 0.1.3 development; the feature remains opt-in.

[keys.normal] and [keys.watch] allow single-character contextual overrides, e.g. j = "down" or p = "pause" in Watch. [keys.shortcuts] accepts additional Alt-letter aliases. Safe named navigation/playback actions are supported; quit, count, modal, text-entry and reserved Vim prefix keys are intentionally protected. Keyboard help includes configured overrides.

### Chat and SponsorBlock (0.1.3)

Use :chat load, :chat hide or :chat unload to control an installed youtube-chat.lua plugin from Yute. With a dedicated profile, chat requires [chat] mode = "script"; :chat is unavailable in private mode. The optional plugin can read a local replay sidecar or request an available remote replay. Use yute setup-mpv to install recommended scripts explicitly. Dedicated profiles do not auto-load unrelated Lua or duplicate SponsorBlock scripts; known quality/reload helpers remain available in the non-Intel profile. User-selected custom MPV profiles remain under user control.

Native :sponsorblock on skips sponsor segments with an exact seek, while ordinary navigation retains fast keyframe seeks. Backward keyboard/command seeks can rearm future segments. Partial general and backend configuration tables inherit their normal defaults.

### Interactive text rendering

Interactive startup reuses cached terminal width measurements, or falls back to the default model without painting diagnostic glyphs into the live status row. Explicit text-probe diagnostics can still measure the terminal. The search prompt supports cursor-aware selection, editing, and clipboard paste; see Search prompt editing below.

## Search prompt editing

| Keys | Action |
| --- | --- |
| Left / Right | Move one grapheme |
| Ctrl+Left / Ctrl+Right, Alt+Left / Alt+Right | Move by word |
| Home / End, Ctrl+A / Ctrl+E | Move to beginning / end |
| Ctrl+B / Ctrl+F | Move one grapheme backward / forward |
| Shift+movement | Extend text selection |
| Ctrl+Shift+A | Select entire query |
| Backspace / Delete | Remove previous / next grapheme or selection |
| Ctrl+W, Ctrl+Backspace, Alt+Backspace | Delete previous word |
| Ctrl+Delete, Alt+D | Delete next word |
| Ctrl+U / Ctrl+K | Delete to start / end |
| Ctrl+C / Ctrl+X | Copy / cut selection (whole query if no selection) |
| Ctrl+V, Shift+Insert | Paste at cursor or replace selection |
| Up / Down, Ctrl+P / Ctrl+N | Browse matching history upward from the newest entry at the bottom; Down returns to draft |
| Delete while browsing history | Remove selected history entry |
| Enter / Esc | Submit / cancel |

Terminal clipboard paste (usually Ctrl+Shift+V) is also supported using bracketed paste. Clipboard I/O uses the existing Wayland/X11 helpers on demand. Ctrl+C retains the normal quit action outside search. Multiline paste is flattened to one line; oversized frames are discarded, and queries are bounded to 4096 UTF-8 bytes. Unsupported encoded functional keys do not become text.

### Continuous Shorts playback

Opening a video explicitly tagged SHORTS starts a separate, transient session of up to 256 Shorts from the current filtered feed. Regular videos, live streams and inaccessible members-only cards are excluded; duplicate IDs are ignored. The persistent playback queue is not consumed. In the Watch video pane or MPV window, j/Down advances and k/Up returns to the previous Short. Space toggles pause; Escape ends the Shorts session. Shorts repeat by default. Settings → Playback → Shorts auto-advance enables EOF advancement independently of normal autoplay; the session stops at the end of its snapshot. Use :repeat on/off to loop the current Short. Switching to normal playback resets the Shorts mode. MPV keeps the same process for successive Shorts, with a portrait-friendly natural-aspect window on the dedicated profile (compositor tiling and custom MPV profiles may override geometry). The session does not fetch new pages after exhaustion.

**Shorts preload:** Settings → Playback → Shorts preload selects 0 (off), 1, 2 (default) or 3 upcoming Shorts. Yute uses the existing finite-range transport to resolve and buffer the first 1 MiB of video and, when separate, the first 1 MiB of audio per eligible Short (up to 6 MiB of speculative media payload across three entries). It promotes a ready matching cache to the same MPV process; unavailable or unfinished preloads do not delay direct playback. Entries leaving the upcoming window are canceled and dropped. The optimization is restricted to the automatic network engine with the dedicated MPV profile, automatic audio language, ordinary video playback and non-private sessions. The implementation independently adapts the bounded media-prefix strategy described in Stream-Tube-Desktop's public Shorts preload implementation; it does not run extra video decoders.

**Subtitles:** New videos start with captions off. Press C on any normal Yute route while a video is playing, or c/C in the MPV window (lowercase c in the TUI still opens comments). Existing tracks are preferred according to Subtitle language; the default and legacy auto preference select English. If no preferred loaded track is available, explicit toggle can retrieve public English manual or YouTube-generated/translated WebVTT via the existing yt-dlp helper. If English is unavailable, a supplied track may be used. No local speech recognition is performed. Private mode does not make additional public caption requests. A second press disables captions or cancels pending retrieval; loading requests are scoped to the current video. :subtitles toggle, :subtitles list and :subtitles off are also available.

### MPV session controls

These bindings apply only to windows launched by Yute. No global MPV configuration is changed. Use ? in MPV for the concise player key list.

| Key | Action |
| --- | --- |
| + / = | Like or remove the confirmed existing like |
| - | Dislike or remove the confirmed existing dislike |
| w / W | Add to / remove from Watch Later after server membership check |
| s | Open Add to playlist in Yute for the playing video |
| S | Subscribe / unsubscribe using confirmed channel state |
| a | Queue the playing video |
| B | Save current non-live playback position as a local bookmark |
| Alt+q | Cycle resolution, preserving playback position via existing quality command |
| c / C | Toggle captions |
| H | Toggle native live chat for a supported currently airing stream |
| Alt+Right (hold) | Temporarily use at least 2× speed; release restores previous speed |
| Ctrl+Shift+s | Copy video frame as PNG using wl-copy or xclip, if installed |
| Ctrl+s | Native MPV window screenshot |
| j/k / Down/Up | Next/previous Short in a Shorts session |

Account operations use Yute's active account and current loaded video, refuse guest/private/local media, confirm server state before toggling, and deduplicate pending requests for the same video. OSD feedback is temporary. :chat live toggles the native live-chat overlay from the TUI; :chat off clears it. The native reader displays at most five recent messages, respects server polling intervals with bounded timeouts, and stops on disable, playback change, account change or player exit. It does not depend on the optional chat-replay script. The overlay is read-only. The script for holding speed and copying frames is created in a private temporary directory for each player session. No other player UI replacement or additional runtime package is introduced. Live recording is not enabled because MPV's native stream recording does not reliably capture external audio streams.
