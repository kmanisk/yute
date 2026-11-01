# Members-only and members-first videos

Yute treats membership access as structured state derived from YouTube's badge labels. `Members only` is blocked before MPV; `Members first` / early-access cards remain playable because they may already be public for the current account/time. The TUI uses the semantic `badge_members` role and never hardcodes palette values in renderers.

## Channel Videos fallback

The reported channel is `Science to Technology` (`UCBB9QWLQcK0q_WUJPKJrfbw`). A public search identified `ILnNnNxQwOA` as “Space Radiation Explained in Hindi | How astronauts survive?”. During the 2026-11-01 read-only probe, anonymous direct TVHTML5 and WEB `browse` requests did not expose channel tab/card renderers, and the public channel HTML did not contain the two membership labels, so a live TV-vs-WEB card comparison could not be captured without an account. This remains a manual authenticated QA item.

SmartTube's read-only protocol reference documents the older TV symptom in its video model: entries can have a duration and channel identity while lacking a video ID, with a comment identifying that shape as a possible members-only video; its model then rejects entries without a video ID. Yute does not copy that code. Instead, Channel Videos keeps the normal TV response and additionally makes a credential-free WEB browse, merging unique video IDs when WEB returns cards. OAuth tokens, cookies, page identity and account identifiers are deliberately not copied into that WEB request. If WEB returns nothing, the TV page is unchanged.

Server-provided Channel chips and sort controls remain authoritative. Yute preserves opaque chip/tab continuation params rather than inventing `Members only`, `Public`, `Latest`, `Popular` or `Oldest` controls when YouTube did not send them.
