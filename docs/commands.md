# Command mode

Generated from `crates/yute/src/commands.rs::REGISTRY`. Do not edit the table by hand.

Press `:` to enter command mode. Up/Down and Ctrl-p/Ctrl-n navigate 200-entry prefix-aware persistent history; Down past the newest match restores the draft. Tab completes commands/arguments. `:history clear search|command|all` clears persisted input history.

| Command | Aliases | Description |
| --- | --- | --- |
| `:subtitles [list\|off\|next\|toggle\|track-id]` | `:subs-track` | List or select available MPV subtitle tracks. |
| `:chat live\|off\|load\|hide\|unload` | — | Toggle native live chat or control optional MPV chat replay. |
| `:sponsorblock on\|off` | — | Opt in to sponsor-segment skipping for this session; sends public video IDs to SponsorBlock. |
| `:sleep <minutes>\|off` | — | Stop playback after 1–1440 minutes, or cancel the timer. |
| `:repeat on\|off` | — | Repeat the current video until disabled or a different video is opened. |
| `:ab-loop <start> <end>\|off` | — | Repeat a section using seconds or mm:ss timestamps. |
| `:audio-only on\|off` | — | Prefer audio-only streams on subsequent direct MPV playback. |
| `:speed <0.25..4>` | — | Set playback speed and remember it for this channel. |
| `:chapter next\|prev\|<number>\|list\|find <text>` | — | Jump to or search video chapters. |
| `:radio [on\|off]` | — | Append related videos; on refills at EOF, off stops refilling. |
| `:transcript <text>` | — | Search local SRT/VTT or public English YouTube captions. |
| `:local-playlist list\|add <name>\|show <name>\|browse <name>\|queue <name>\|remove <name> <number>` | `:lp` | Manage local playlists and append them to the queue. |
| `:bookmark list\|add <name>\|open <name>\|browse\|remove <name>` | `:bm` | Save and reopen a playback timestamp locally. |
| `:group list\|add <name>\|show <name>\|browse <name>\|feed <name>\|open <name> <number>\|remove <name> <number>` | — | Organize and open local channel groups. |
| `:dearrow` | — | Request optional community title and thumbnail for the selected video; sends its ID hash to DeArrow. |
| `:play-select` | — | Choose available video or audio streams for the selected video. |
| `:audio` | — | Choose original audio streams for this playback only. |
| `:quality [480p\|720p\|1080p\|1440p\|2160p\|best]` | — | Show quality or reload the active stream at its current position with a new limit. |
| `:home` | — | Open Home. |
| `:subscriptions` | `:subs` | Open the subscriptions feed. |
| `:history [clear search\|command\|all]` | — | Open account watch history, or clear persisted input history. |
| `:watch-later` | `:wl` | Open YouTube Watch Later. Mutations are unavailable. |
| `:liked` | — | Open liked videos. |
| `:playlists` | — | Open your library playlists. |
| `:queue [add\|next\|remove\|clear\|shuffle\|repeat on\|repeat off]` | — | Open, modify, shuffle or repeat the local playback queue. |
| `:local` | — | Browse configured local videos. |
| `:settings` | `:config` | Open settings. |
| `:account [name\|index\|add\|remove <name>\|anon\|whoami]` | `:accounts`, `:acc`, `:a` | Switch accounts, add a TV login, remove a saved account, or inspect the active session. |
| `:anonymous` | — | Switch to the built-in anonymous account. |
| `:search-filters` | `:sf` | Edit verified server-side search filters |
| `:search <query>` | — | Search YouTube. Example: :search linux kernel |
| `:details` | `:now`, `:watch`, `:video-info` | Open the dashboard for the currently playing video with description, comments and suggestions. |
| `:view [toggle\|grid\|list]` | — | Switch the current feed between grid and list immediately. |
| `:grid` | — | Use grid view for the current feed. |
| `:list` | — | Use list view for the current feed. |
| `:comments` | — | Open/focus comments for the currently playing video. |
| `:description` | `:desc` | Open/focus the current video's description and chapters. |
| `:suggestions` | `:up-next` | Open/focus suggestions for the currently playing video. |
| `:comment new\|reply\|delete\|like\|dislike` | — | Create, reply to, delete, like or dislike comments in the current Watch comments view. |
| `:channel` | — | Open the selected item's channel when its channel ID is available. |
| `:playlist` | — | Open the selected playlist, without autoplay. |
| `:play` | — | Activate the selected item; resume current playback if no item is selected. |
| `:stats` | — | Toggle native playback diagnostics in Watch. |
| `:pause` | — | Pause yute-managed MPV. |
| `:toggle` | — | Toggle pause in yute-managed MPV. |
| `:stop` | — | Stop playback. |
| `:next` | — | Play and consume the next queued video. |
| `:prev` | — | Return to the previously played video in this session. |
| `:seek <seconds\|+seconds\|-seconds\|m:ss\|h:mm:ss>` | — | Seek in MPV. Example: :seek 1:20 |
| `:volume <0..100\|+change\|-change>` | `:vol` | Set or adjust MPV volume. Example: :volume +5 |
| `:mute` | — | Toggle MPV mute. |
| `:login` | `:auth` | Start YouTube TV device-code login. |
| `:logout [name\|index\|prefix]` | — | Confirm removal of the selected saved account, or the active account when omitted. |
| `:subscribe` | — | Subscribe to the selected channel using the authenticated backend. |
| `:unsubscribe` | — | Unsubscribe from the selected channel using the authenticated backend. |
| `:like` | — | Like the selected video using the authenticated backend. |
| `:unlike` | — | Remove the selected video's rating using the authenticated backend. |
| `:open [video\|channel]` | — | Open the selected entity's URL in the system browser. |
| `:copy [url\|title\|channel]` | — | Copy selected metadata using the existing clipboard tools. |
| `:refresh [hard]` | — | Refresh the current route while keeping existing content. |
| `:goto <route>` | — | Navigate to a named route. |
| `:keys` | — | Show keyboard bindings. |
| `:shorts [on\|off\|toggle]` | — | Show or hide Shorts in browsing feeds without refetching. |
| `:filter [all\|videos\|shorts\|live\|playlists\|channels\|members\|query]` | — | Choose a content type, or filter loaded titles locally. |
| `:download pause\|resume\|retry\|status\|list\|next\|run\|discard\|remove <number> \| [playlist] [video\|audio] [quality]` | — | Download selected media or resume the last interrupted download. |
| `:theme terminal\|auto\|<name>\|reload\|list\|check` | — | Select, reload or validate a semantic theme. |
| `:graphics auto\|kitty\|iterm2\|sixel\|halfblocks\|off` | — | Apply terminal graphics mode. |
| `:set <key> <value>` | — | Change persistent UI/content/playback settings directly. Tab completes supported keys and common values. |
| `:sidebar [show\|hide]` | — | Toggle or set sidebar visibility. |
| `:help [command]` | — | Show command help; ? shows keyboard shortcuts. |
| `:quit` | `:q` | Quit Yute, confirming while playback or a download is active. |
| `:quit!` | `:q!` | Quit immediately. |

Commands are parsed as typed actions; they never evaluate a shell. `?` opens contextual keyboard Help, while `:help [command]` describes command syntax.
