# Keyboard reference

Generated from the key registries in `crates/yute/src/keymap.rs`. Contextual Help and the action bar use the same registry.

| Key | Context | Action |
| --- | --- | --- |
| `←` | Normal | Previous column |
| `↓` | Normal | Next row |
| `↑` | Normal | Previous row |
| `→` | Normal | Next column |
| `Enter` | Normal | Open/play selected entity |
| `Shift-Enter` | Normal | Open item actions |
| `Esc` | Normal | Back / close |
| `Tab` | Normal | Next pane |
| `Shift-Tab` | Normal | Previous pane |
| `Ctrl-d` | Normal | Half page down |
| `Ctrl-u` | Normal | Half page up |
| `Ctrl-f` | Normal | Page down |
| `Ctrl-b` | Normal | Page up |
| `Ctrl-o` | Normal | Back in route history |
| `Ctrl-i` | Normal | Forward in route history |
| `Ctrl-l` | Normal | Redraw terminal |
| `Ctrl-c` | Normal | Quit yute |
| `R` | Normal | Hard refresh |
| `Space e` | Normal | Focus/toggle sidebar |
| `Alt-e` | Normal | Focus/toggle sidebar |
| `yy` | Normal | Copy selected URL |
| `zz` | Normal | Center selected row |
| `zt` | Normal | Align selected row to top |
| `zb` | Normal | Align selected row to bottom |
| `1` | Normal | Focus navigation (Settings/Watch) |
| `Alt-1` | Normal | Focus navigation sidebar |
| `2` | Normal | Focus groups or video (Settings/Watch) |
| `Alt-2` | Normal | Focus main pane or groups |
| `3` | Normal | Focus preferences or comments (Settings/Watch) |
| `Alt-3` | Normal | Focus preferences or comments |
| `h` | Normal | Previous column |
| `j` | Normal | Next row |
| `k` | Normal | Previous row |
| `l` | Normal | Next column |
| `G` | Normal | Last item |
| `b` | Normal | Toggle sidebar |
| `H` | Normal | Back in route history |
| `L` | Normal | Forward in route history |
| `/` | Normal | Search |
| `:` | Normal | Command line |
| `?` | Normal | Keyboard help |
| `f` | Normal | Cycle content type |
| `J` | Normal | Next content tab |
| `K` | Normal | Previous content tab |
| `r` | Normal | Refresh/retry |
| `a` | Normal | Add to queue |
| `w` | Normal | Add to Watch Later |
| `W` | Normal | Remove from Watch Later |
| `s` | Normal | Save to playlist |
| `q` | Normal | Quit confirmation |
| `C` | Normal | Toggle playing video subtitles |
| `A` | Normal | Account (legacy alias) |
| `Y` | Normal | History (legacy alias) |
| `P` | Normal | Playlists (legacy alias) |
| `V` | Normal | Local (legacy alias) |
| `Q` | Normal | Queue (legacy alias) |
| `O` | Normal | Settings (legacy alias) |
| `x` | Normal | Toggle selection |
| `i` | Normal | Toggle item information |
| `m` | Normal | Mark watched |
| `+` | Normal | Like / remove rating |
| `-` | Normal | Dislike / remove rating |
| `S` | Normal | Subscribe / unsubscribe |
| `d` | Normal | Download selected entity |
| `p` | Normal | Play playlist |
| `c` | Normal | Open channel |
| `T` | Normal | Toggle original/transliterated selected title |
| `v` | Normal | Grid/list |
| `[` | Normal | Previous channel tab |
| `]` | Normal | Next channel tab |
| `gg` | Normal | First item |
| `gh` | Normal | Home |
| `gs` | Normal | Subscriptions |
| `gy` | Normal | History |
| `gw` | Normal | Watch Later |
| `gl` | Normal | Liked |
| `gp` | Normal | Playlists |
| `gq` | Normal | Queue |
| `gv` | Normal | Local |
| `ga` | Normal | Account |
| `g,` | Normal | Settings |
| `gn` | Normal | Now Playing |
| `gW` | Normal | Video suggestions |
| `gc` | Normal | Channel |
| `j` | Watch | Move/scroll down |
| `k` | Watch | Move/scroll up |
| `h` | Watch | Previous Watch section |
| `l` | Watch | Next Watch section |
| `d` | Watch | Description |
| `c` | Watch | Comments |
| `+` | Watch | Like video / focused comment |
| `=` | Watch | Like video / focused comment |
| `-` | Watch | Dislike video / focused comment |
| `n` | Watch | Write a comment |
| `r` | Watch | Reply to selected comment |
| `x` | Watch | Delete your selected comment |
| `O` | Watch | Open selected description link |
| `o` | Watch | Open current video in browser |
| `[` | Watch | Previous description link |
| `]` | Watch | Next description link |

On every normal route, plain `q` opens the quit confirmation when `[ui].confirm_quit = true`; text-entry modes still receive the literal character.
