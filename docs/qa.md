# Manual QA

All items below require human verification; unchecked means unverified, not passed.
Run `yute doctor` first. It uses bounded requests and never prints token values.
A doctor success does not establish account/feed correctness.

## Density / membership / repaint delivery, 2026-11-02

Automated Foot-cell geometry uses 14×37 px cells and verifies complete rows only:

| Terminal cells | Sidebar hidden | Sidebar open | Auto density |
| --- | ---: | ---: | --- |
| 80×24 | 3×3 | 2×3 | Dense |
| 100×28 | 4×3 | 3×3 | Dense |
| 135×32 | 5×3 | 4×3 | Compact |
| 200×50 | 7×4 | 6×4 | Compact |
| 320×90 | 8×7 | 8×7 | Compact |

The repaint harness renders through the real `CrosstermBackend<Vec<u8>>`, feeds the emitted ANSI stream into `vt100`, and compares the emulated screen against the intended Ratatui frame after selection movement, scrolling, quit-overlay open/close, sidebar open/close, and 135×32 → 100×28 → 160×40 resize. The fixture mixes Latin, Hindi and emoji. It reproduced and fixed two real bugs: stale trailing cells after `ForcedWidth` complex graphemes, and a raw whole-title-row clear that erased logically unchanged cells outside overlays. Selection-only movement also asserts that no Kitty or Sixel image commands are emitted.

Membership fixtures cover Home/video lockup/tile/playlist shapes, `:filter members`, the semantic green member badge and pre-MPV Members-only blocking. The reported Science to Technology channel is `UCBB9QWLQcK0q_WUJPKJrfbw`; authenticated live comparison of its current members feed is still manual because the anonymous TV/WEB probe did not expose the member labels. The credential-free WEB companion browse never receives OAuth/cookies. See [members.md](members.md).

Metadata QA records the two Think Music India IDs separately: `FhhA5purigQ` (~31.3M views during the probe) and `fLnMzPk_p_M` (~4.63M) are different uploads, so the reported 31M/4.4M difference was not a count-unit conversion bug. Live counts remain time-dependent.

## Account and backend

- [ ] TV OAuth: activation URL, Unicode QR, pending, slow-down, expiry, denial,
  Esc cancellation, successful encrypted save; restart and refresh.
- [ ] Revoke a test session; verify needs re-login and a single refresh/retry.
- [ ] Switch primary/brand/anonymous accounts during slow requests; no stale
  cards, continuations or account state appear after switching.
- [ ] Home, Search, Subscriptions with avatars, date-grouped History, Watch Later,
  Liked, Playlists and playlist contents.
- [ ] Queue while signed out/offline; Local configured directories.
- [ ] Channel advertised tabs, metadata and avatars; Watch details and Up Next.
- [ ] Like/dislike/remove rating, subscribe/unsubscribe, save/remove playlist
  items and history removal; confirm server state independently.
- [ ] History sync on/off and cross-client resume after pause/seek/stop.
- [ ] Shorts success, genuinely empty response, HTTP/parse errors; no endless
  Loading/0-of-0 state. Mixes and live/upcoming content.

## Terminal

- [ ] Resize and fullscreen at 50x15, 80x24, 120x40, 200x60 and 320x90.
- [ ] Hindi, Japanese, accented Latin and grapheme sequences truncate safely.
- [ ] Sixel, Kitty and halfblocks; terminal cell dimensions and graphics hints.
- [ ] Icon modes Nerd, Unicode, ASCII and none; menu/sidebar alignment.

## Requested terminal UX matrix

These checks are intentionally terminal-specific. A blank box stays unchecked unless that exact terminal was exercised; capability/environment hints are not counted as visual proof.

| Terminal | Non-Latin/native toggle | Selection fill/no holes | Search Filters modal | Watch 80x24 / 120x40 / 200x60 / 320x90 | `doctor --seek-test` path |
| --- | --- | --- | --- | --- | --- |
| foot | [ ] | [x] | [x] | [ ] | [ ] |
| kitty | [ ] | [ ] | [ ] | [ ] | [ ] |
| Ghostty | [ ] | [ ] | [ ] | [ ] | [ ] |
| WezTerm | [ ] | [ ] | [ ] | [ ] | [ ] |

For non-Latin checks use at least Hindi plus Russian, Japanese, Korean, Chinese, Thai, Tamil/Bengali, Arabic/Hebrew and emoji. Verify `T` restores the original title where Auto chose transliteration. For selection fill, inspect the entire highlighted title rectangle for unpainted cells. In Search, open `f`, move across all five sections, toggle multiple Features, apply, then continue to another page and confirm order/token continuity. In Watch, inspect loading/content/error and with/without-comments states at each size. The seek harness is sanitized and can be run outside a graphical terminal; the table still records which terminal/session environment was used when the test was launched.

Foot/Sixel evidence from this pass used Iosevka Nerd Font Mono in a native Sway/Wayland window. Valid captures confirmed: Auto fallback on the measured Hindi/Tamil/Bengali width failures; `T` restoring the selected Hindi title to native Devanagari; a fully painted selected-title rectangle with no black holes; the five-column Search Filters modal; and a byte-for-byte identical screenshot after pressing normal `q` inside that modal. The same live instance hid the sidebar at 56 columns and restored it at 115 columns without changing the remembered state. The full non-Latin cell remains unchecked because Korean/Chinese glyph coverage is missing on this machine and the attempted second-page Arabic/Hebrew/emoji capture was obscured by another window. Kitty is installed but was not visually exercised in this pass. Ghostty and WezTerm were not found on PATH. Watch's terminal-specific size matrix and terminal-specific seek-launch cells remain manual.

## Available formats (implemented; live QA pending)

- [ ] Enter plays default video with the configured maximum.
- [ ] Shift-Enter → Play / quality → Video, or `:play-select`.
- [ ] Select available 1080p and 720p; absent qualities never appear.
- [ ] Choose AV1/VP9/H.264 where available; HDR and frame rate labels agree
  with MPV stream properties.
- [ ] `:audio` chooses original audio only; test multiple codecs/languages.
- [ ] Next normal playback returns to configured video defaults.
- [ ] Reopen a video menu within five minutes: cached probe; another video
  invalidates the single current-video cache.
- [ ] Esc during format resolution cancels; normal `q` remains unbound and late results cannot reopen a closed menu.
- [ ] Unavailable requested automatic quality falls back below the ceiling.
- [ ] Missing yt-dlp, network failure and malformed output produce an error.
- [ ] Private/age-restricted media reports a useful error. Authenticated format
  resolution is outstanding; do not put tokens in command arguments.

## Downloads (implemented; live network QA pending)

Automated tests cover argument-only subprocess construction, single-video selectors, playlist quality ceilings, conversion gating, progress parsing, archives, safe templates, continuation after a failed playlist item, and cancellation. Live media downloads remain manual QA.

- [ ] Single video: chosen available video quality.
- [ ] Audio: original best/Opus/AAC versus explicitly labelled MP3/FLAC/M4A conversion.
- [ ] Missing ffmpeg hides conversion choices; no unnecessary conversion.
- [ ] Cancel and resume partial download; quit terminates children.
- [ ] Playlist video <=1080p ceiling with lower-quality per-item fallback.
- [ ] Playlist original audio, Opus/AAC preferences and conversions.
- [ ] One unavailable/failed item does not abort the remaining playlist.
- [ ] Final completed/failed totals stay sanitized.
- [ ] Playlist retry/archive skips completed IDs; safe directory ordering.
- [ ] Filenames/URLs containing shell metacharacters remain literal arguments.

## Theme and terminal graphics matrix

For each available terminal, test dark and light palettes on Wayland and X11 where applicable. Unavailable combinations stay unchecked rather than being inferred.

| Terminal | Graphics expectation | Dark | Light | Overlay ghosts | Live theme/config reload | Resize/fullscreen |
| --- | --- | --- | --- | --- | --- | --- |
| kitty | Kitty | [ ] | [ ] | [ ] | [ ] | [ ] |
| Ghostty | Kitty when query confirms | [ ] | [ ] | [ ] | [ ] | [ ] |
| WezTerm | confirmed Kitty/iTerm2/Sixel path | [ ] | [ ] | [ ] | [ ] | [ ] |
| foot | Sixel | [ ] | [ ] | [ ] | [ ] | [ ] |
| Konsole | Sixel when reported | [ ] | [ ] | [ ] | [ ] | [ ] |
| xterm + Sixel | Sixel | [ ] | [ ] | [ ] | [ ] | [ ] |
| Alacritty | halfblocks | [ ] | [ ] | [ ] | [ ] | [ ] |
| tmux/zellij | halfblocks; passthrough not negotiated | [ ] | [ ] | [ ] | [ ] | [ ] |

Exact manual checks: 16:9 crop with no black strip, no image/text ghosts after every overlay, terminal background/color-scheme response handling, terminal palette switch while unfocused then FocusGained, config/theme hot reload, Hindi/CJK/emoji boundaries, subscribed-channel avatars/sidebar, playlist density and action-menu scrolling at short heights.

## Follow-up delivery evidence, 2026-10-29

The automated suite covers legacy-cookie re-login state, authoritative account
errors, recognized empty feeds, account continuation provenance, avatar variants
and sizing, priority/cancellation, automatic grid bounds, selection retention,
Unicode/grapheme/cursor safety and icon fallbacks. The live anonymous channel
avatar/CDN decode test and three native MPV tests (generated local media with
null audio/video outputs) passed explicitly.

TV OAuth sign-in is user-confirmed working. Read-only OAuth probes exercised
Subscriptions, History, Watch Later, Liked and their next pages, subscribed
channels, and owned-playlist listing/opening. Fresh login/QR behavior, account
mutations and cross-client history/resume still require interactive QA. No cookie
session substituted for account validation. Kitty/Sixel visual review remains
human QA; environment hints are not graphics-negotiation proof.

## Watch dashboard/comment media

- [ ] `:details` opens the active video without restarting MPV; d/c/w and Tab/h/l switch Description, Comments and Suggestions.
- [ ] Comment avatars, reply counts and nested thread opening match the returned YouTube data.
- [ ] Like/dislike on a focused comment resolves the detail continuation first and toggles the correct server action.
- [ ] Image attachments render through the selected graphics protocol; GIFs/WebP animate only while visible and stop driving redraws after leaving Comments.
- [ ] With a freshly authorized TV OAuth account, `n` posts a top-level comment and `r` posts a thread reply; local state changes only after YouTube acknowledges the write. Older tokens should show the one-time `:account add` write-scope re-login message instead of fake success.
- [ ] On every normal route, plain `q` opens the quit modal; Yes is selected when idle and No during active work. Escape navigates back or closes a modal and never initiates quit; `:q` and Ctrl+C quit immediately when idle but confirm while playback/download is active; `yy`, `zz`, `v`, `Space e`, and Alt-e work.
- [ ] Local works with networking disabled and recursively discovers media under `[downloads].directory`.
- [ ] With `MPV seekbar` off, MPV keeps slim OSC transport controls without the draggable seekbar; repeated large seeks must not produce a seek storm. Run `yute doctor --seek-test <id>` with `--seek-engine mpv|proxy|auto --seek-cache 20` on AV1/VP9/H.264 samples. Direct failures must remain bounded, proxy must serve only loopback finite ranges, and Auto may switch at most once per persistent stall while preserving the requested target. Inspect sanitized diagnostics and `~/.cache/yute/mpv.log` on failure.


## Playback network evidence, 2026-10-31

On problem video `g1qNCcxFWRo` with MPV 0.41 and a 20-second cache, forced direct MPV reproduced a first-round 20% seek stall. Forced proxy completed all ten measured seeks; the first healthy sample was about 0.25–1.76 seconds in round one and about 0.25 seconds in round two. The earlier recovery-only Auto mode completed all ten seeks but paid a large first-escalation cost. Auto now starts ordinary finite VODs on the measured faster proxy immediately; a final 60-second-cache run completed all five positions with first healthy progress around 0.5–0.75 seconds and +2-second confirmation around 2.5–2.8 seconds. The loopback fake-origin tests also cover range validation, 403 re-resolution, connection-reset retry and obsolete request cancellation. These measurements prove the tested path, not every CDN/codec/network combination. A follow-up 60-second-cache run reproduced the direct 20% stall again; direct median `cache-speed` was about 0.12 MB/s versus about 2.3 MB/s through the finite-range proxy. Auto now prefers that proxy immediately for normal VODs and keeps direct MPV for live/upcoming/local media.

## Continued delivery checks

- [ ] `[ui].sidebar_at_launch = show|hide|remember` selects the expected startup state. In `remember`, explicit sidebar toggles survive restart; shrinking below 72 columns hides it temporarily and widening restores it without changing the saved preference.
- [ ] `config.toml` writes from sidebar/settings changes replace atomically and do not leave `.config.toml.tmp-*` files.
- [ ] `graphics = "off"` and `:graphics off` hide account/comment images as well as cards.
- [ ] Switching Kitty to halfblocks/off removes previous placements.
- [ ] Focus returns re-query background; exiting restores terminal notification modes.
- [ ] `:download video typo` rejects the value; unavailable explicit single-video
  resolution reports an error instead of silently selecting best.
- [ ] `:download playlist` opens the playlist menu; channel entities cannot start downloads.
- [ ] Owned playlist cards open their returned browse IDs; old mixed library cache
  entries do not appear in Playlists.

Automated PTY checks confirm native config notifications, valid light-theme
reload, malformed-file rejection retaining the previous state, focus query
emission and cleanup. They do not verify physical image placement or font
shaping. The current environment contains Kitty, foot and tmux executables;
Ghostty, WezTerm, Konsole, xterm, Alacritty and zellij were not found on PATH.
No physical terminal/Wayland/X11 cell in the matrix above is marked passed.


Observed TV owned-playlist limitation: the next-page response repeated the same
41 identities with a different token. Verify that this leaves the 41 cards and
selection intact, stops automatic pagination, and shows an explicit retry error.
Do not count replayed cards as new results or a proven additional page.


## Screenshot and scrolling follow-up

Inspected the supplied 1920x1200 recording (14.421 seconds) without audio playback.
It showed a blank intermediate scrolling frame and image/text placement remnants.
An isolated anonymous fixture was then tested in a real Foot terminal on Wayland,
using forced Sixel and Iosevka Nerd Font Mono, without live account writes or MPV.
At 115x31 cells with the sidebar shown, two complete card rows fit. Rapid j/k/h/l
navigation and opening/closing the action menu restored images without text
overprinting in the captured frames. The selected card, thin border progress,
account padding and removal of the generic Content label were also checked.
This is fixture evidence for Foot/Sixel only, not validation of every protocol.

- [ ] Repeat scrolling with real personalized feeds in the user's normal terminal.
- [ ] Check two complete rows at floating-window and fullscreen sizes, with sidebar
  shown/hidden. Fixed-column settings can intentionally limit density.
- [ ] Check the focused card stays aligned with the position counter after resize.
- [ ] Check partially/fully watched cards have a thin bottom-border progress mark,
  with duration badges intact and no full-cell progress block over the image.
- [ ] Repeat action/help/command overlays with Kitty, iTerm2 and halfblocks; verify
  closing them restores images and leaves no text or border remnants.
- [ ] Confirm the account avatar/name has space before the terminal's right edge.

Compatibility regression `BCZGUDZgT1I`: yt-dlp selected manifest-only 1080p VP9 `616` plus finite Opus `251`. The proxy finite-format fallback selected direct 1080p VP9 `248` for video. At a 60-second target, forced Proxy and Auto both completed start/60%/20%/90%/10%; first healthy playback after seeks was about 0.5–0.75 seconds.

## 0.1.0 release baseline (RC9)

The first Linux x86-64 release uses the RC9 optimized TUI build. Validation: formatting, strict core/TUI Clippy, workspace check and 298 workspace tests passed (seven opt-in tests ignored). The repaint test requires a pseudo-terminal; run the suite using `script -qec 'stty cols 160 rows 40; cargo test --locked --workspace' /dev/null`.

Isolated real MPV fixtures verified queue persistence and EOF advancement, resume after relaunch, rewind clearing old progress, subtitle selection, one-minute sleep without queue advancement, temporary private-profile isolation and terminal restoration on exit/signals. The release executable was built with `cargo build --locked --release -p yute`. No new dependencies or background services were introduced in the RC9 pass.

Remaining limitations: remote SponsorBlock skip and remote subtitle availability, real authenticated-account switching, asynchronous playback failure after queue launch acceptance, full release-mode test suite and extended playback performance are not qualified.

## 0.1.1-rc.1

The local candidate retains the explicit Intel playback mode and adds opt-in mode-aware automatic selection, selective chat script loading and queue reservation through MPV file-loaded confirmation. The full workspace suite passed 305 tests (8 opt-in ignored), strict core/TUI Clippy and release build. Isolated MPV/PTy fixtures verified missing-file failure retention followed by successful retry, queue advancement and persistence, resume, subtitles, private isolation, terminal restoration and automatic Intel mode on the current NVIDIA-driven panel. Actual Hybrid and battery comparison remain unqualified; the default is unchanged.

## 0.1.1-rc.2

308 workspace tests passed (8 opt-in ignored), workspace check, strict Clippy and optimized build passed. Retained-image budget eviction/replacement and native stats IPC/render tests passed. Actual MPV diagnostics toggle and missing-file retry passed. Session/terminal/Intel fixtures passed with a one-second subtitle readiness margin; the unmodified session fixture failed at immediate subtitle selection twice, so that timing window remains unqualified. No thumbnail-heavy process RSS A/B, Hybrid or battery qualification yet.

## 0.1.1 release qualification

RC3 passed 310 workspace tests and RC4/RC5 passed 312 (8 opt-in ignored), strict core/TUI Clippy and locked optimized builds. RC5 isolated MPV/PTy fixtures verified subtitle selection without the previous readiness delay, local playlists and queue append, bookmark seek and reopen across launches, private isolation, failed-load retry, native stats, terminal restoration, and Intel hardware decoding with selective script loading. Synthetic 1080p60 MPV PSS was 178319 KiB; offline terminal first-frame median 3.4 ms (n=4). Earlier real YouTube codec, ten-minute seek soak, and fallback results are retained in local handoff evidence. Intel automatic selection is opt-in; battery/Hybrid topology, remote captions, live chat content, authenticated switching, remote SponsorBlock and thumbnail-heavy RSS comparison remain unqualified. Local collection writes are atomic but not coordinated across simultaneous processes. GUI package is not published.

## 0.2.0-rc.1

318 workspace tests passed (8 opt-in ignored), strict Clippy and locked optimized build passed. Fake IPC validates a single generic startup retry with preserved position and final failure. Optimized PTY tests validate last-download checkpoint restart/pause/retry using a simulated downloader, private isolation, terminal restoration and real MPV queue retry. Actual remote transfer recovery and YouTube expiry injection remain unqualified.

## 0.2.0-rc.2 / rc.3 consolidated feature qualification

RC2 implements the persistent FIFO, collection locking and navigable views, grouped channel feeds, public caption retrieval, optional mpv-mpris integration, contextual key overrides, radio and opt-in adaptive readahead. RC3 adds ticketed recovery of interrupted FIFO handoffs and preserves ordering when new requests arrive behind an existing queue.

RC2 optimized fixtures verified two queued transfers in FIFO order using a simulated downloader, pause/resume across relaunch, collection navigation, bookmark seek/reopen, private isolation, and actual playerctl pause/play on an isolated D-Bus. Real yt-dlp HTTP Range continuation against a local 8 MiB fixture retained 2,096,128 bytes, resumed at that offset and produced byte-identical output. A public English YouTube caption retrieval using the same yt-dlp options returned six cues successfully. This is a retrieval smoke test, not a full remote TUI search qualification.

Controlled 300-image cached-feed Kitty-protocol PTY browsing with identical local HTTP thumbnail payloads compared the preserved 0.1.0 binary to RC2: median process PSS 126.78 vs 74.26 MiB; peak 133.57 vs 77.65 MiB; final 132.08 vs 75.06 MiB. Both requested all 300 images. This compares versions, not just the isolated cache patch; it excludes terminal-side graphics memory and is not a real network feed measurement.

The RC2 original playback regression suite passed resume, subtitle selection, queue advancement, private isolation, stats and terminal restoration (median first frame 3.5 ms). First graphical Intel fixture failed to advance; isolated rerun passed real 1080p60 VAAPI-copy, selected-chat-only loading and cache caps, PSS 152888 KiB. No root cause was established for the transient failure.

Remaining environmental/coverage limitations: authenticated account switching, actual Hybrid/battery comparisons, live remote fault injection, real YouTube interrupted transfer, full remote transcript TUI and group feed/radio end-to-end behavior, real adaptive-buffer throughput tests, and remote SponsorBlock/live chat remain unqualified. MPRIS requires an optional installed plugin and does not expose Yute's queue as MPV's playlist. Reserved key combinations remain protected. No public release is authorized by this local qualification alone.

Final RC3: 324 passed, zero failures, eight opt-in ignored; strict Clippy, locked optimized build and all final isolated integration fixtures passed, including graphical Intel on rerun. Candidate and detailed evidence retained locally.

## 0.2.0-rc.4 local deployment

325 workspace tests passed; zero failures, eight opt-in ignored. Strict Clippy, optimized build, real public TUI caption/group/radio checks, real YouTube interrupted video-only download/resume and saved-account guest/authenticated round-trip passed. Installed binary smoke passed. Adaptive full-cache criterion has unit coverage but live horizon reduction remains unqualified; feature stays opt-in. See local qualification summary for evidence and environmental limitations.

## 0.1.2

Version correction of the tested 0.2.0-rc.4 code, with no functional changes. Adaptive buffering remains experimental and disabled by default; Hybrid/battery, expired-stream injection, live SponsorBlock and chat replay qualification remain deferred.

## 0.1.3-rc.3

328 workspace tests, zero failures, eight opt-in ignored. Strict Clippy, locked optimized build and final isolated integration passed. The earlier adaptive test failure was traced to invalid partial configuration; corrected 0.1.2 and RC1 live tests both reduced the MPV cache horizon from 20 to 10 seconds. Expired CDN stall/pause/retry is verified by fake IPC, not genuine expired signed-URL injection. Real public SponsorBlock skip now uses exact seeking and cleared the segment end; local chat parser/controls verified using an instrumented isolated copy of the installed Lua plugin, not a live remote chat replay. Actual Hybrid/battery and remote chat replay remain unqualified.

## 0.1.3

Promotes the qualified RC3 playback and configuration fixes. No functional changes from RC3. Remote chat availability, genuine expired signed-CDN injection and Hybrid-mode battery comparison remain unqualified. Adaptive buffering remains opt-in.

## 0.1.3 local search editor patch

333 workspace tests passed, strict Clippy and optimized build passed. Foot-compatible isolated PTY input tests verify legacy/CSI-u keys, word movement, Unicode, selection, simulated clipboard helpers, history restoration, fragmented and oversized bracketed paste, and exact terminal cleanup. Explicit font diagnostics remain available; interactive startup does not paint uncached diagnostic samples. Real physical keyboard and compositor clipboard remain user verification items.

## 0.1.3 navigation polish

337 tests passed. All 16 routes handle explicit quit, root Escape is safe, gs/gq preserved, Settings titles share a row, and Help has at most 15 rows with no sidebar rendering. Isolated optimized terminal navigation/search and cleanup passed. Authenticated playlist writes were not exercised.

## 0.1.3 Watch Later action polish

341 tests passed. Explicit add/remove intent checks server membership before mutation, rejects unknown membership, deduplicates pending requests and ignores old-account results. Picker title rendering tested. No live authenticated writes exercised.

## Local 0.1.3 Shorts baseline

345 workspace tests passed, zero failures, eight opt-in ignored; workspace check, strict Clippy and locked optimized build passed. Debug and optimized isolated real MPV playback tests exercised portrait-format local fixtures, tagged Shorts selection, regular-video exclusion, TUI next, MPV keypress previous/next, pause/resume, current-file loop, automatic EOF advancement, exhaustion without queue consumption, and MPV Escape. The MPV IPC socket remained the same during transitions. Normal queue failure/retry and terminal restoration regressions passed. Actual remote Shorts CDN startup/latency and compositor portrait geometry remain unqualified; speculative media prefetch and unbounded feed continuation are not implemented.

## Local 0.1.3 Shorts options and captions

347 tests passed, zero failures, eight opt-in ignored. Workspace check, formatting, strict Clippy and optimized build passed. Actual optimized MPV PTY fixtures verified default repeat, separately enabled auto-advance while normal autoplay is false, English sidecar selection with C/c, default-off captions, switching without restarting MPV, queue isolation, and terminal restoration. Controlled loopback HTTP range-server plus fixture yt-dlp metadata tested all 0–3 preload counts; exact requested upcoming window, ready cache reuse with no second upstream range for the warmed media, and on-demand VTT selection in MPV passed. Warm transitions measured 161–244 ms on loopback in three single-run scenarios (not a public CDN latency benchmark). Actual Settings persisted auto-advance and all preload counts. Live YouTube CDN preloading and translated-caption availability are unqualified.

## Local 0.1.3 MPV controls

351 tests passed, zero failures, eight ignored. Strict Clippy, optimized build, mock account transactions and real MPV isolated control/queue/bookmark/speed/subtitle/default-preload tests passed. Native chat overlay add/remove IPC accepted; screenshot PNG captured and copied to fixture clipboard. Real authenticated writes and live network chat delivery remain unqualified.

## 0.1.4

Locked optimized TUI build and 351 workspace tests passed (eight opt-in ignored). The repaint test passed with actual PTY geometry; the prior headless invocation returned WouldBlock. Strict Clippy passed for yute and yute-core, including all targets; the unchanged GTK GUI retains 12 lint errors under workspace-wide strict Clippy. Live authenticated account actions, live remote chat delivery and physical clipboard integration remain unqualified.
