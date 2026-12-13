//! Small command registry shared by parsing, completion and command help.
use crate::app::Screen;
use std::collections::VecDeque;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Navigate(Screen),
    Search(String),
    SearchFilters,
    Details,
    View(String),
    WatchSection(String),
    Comment(String),
    Set(String, String),
    Channel,
    Playlist,
    Play,
    Pause,
    Stats,
    Toggle,
    Stop,
    Next,
    Prev,
    Seek(f64, bool),
    Speed(f64),
    Chapter(String),
    Transcript(String),
    Radio(String),
    LocalCollection(String, String),
    Repeat(bool),
    AbLoop(Option<(f64, f64)>),
    AudioOnly(bool),
    Subtitles(String),
    SponsorBlock(bool),
    Chat(String),
    Sleep(Option<u16>),
    QueueRepeat(bool),
    QueueShuffle,
    DeArrow,
    Volume(f64, bool),
    Mute,
    Quality(Option<String>),
    PlaySelect,
    Audio,
    QueueAdd(bool),
    QueueRemove,
    QueueClear,
    Login,
    Logout,
    Account(String),
    Subscribe(bool),
    Like(bool),
    Open(bool),
    Copy(CopyTarget),
    Refresh,
    Filter(String),
    Shorts(Option<bool>),
    Keys,
    Graphics(String),
    Theme(String),
    Download(String),
    Sidebar(Option<bool>),
    Help(Option<String>),
    HistoryClear(String),
    Quit(bool),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CopyTarget {
    Url,
    Title,
    Channel,
}

pub struct Spec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub usage: &'static str,
    pub description: &'static str,
    parse: fn(&str) -> Result<Command, String>,
}
fn no_args(args: &str, command: Command) -> Result<Command, String> {
    if args.is_empty() {
        Ok(command)
    } else {
        Err("Unexpected argument; use :help <command>".into())
    }
}
fn library(args: &str, screen: Screen) -> Result<Command, String> {
    if args.is_empty() {
        Ok(Command::Navigate(screen))
    } else {
        Err("Use w or Shift-Enter to add/remove Watch Later; :watch-later opens the library".into())
    }
}
fn finite_number(text: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 100_000_000.0)
        .ok_or_else(|| "Expected a finite number".into())
}
fn seek(args: &str) -> Result<Command, String> {
    let relative = args.starts_with('+') || args.starts_with('-');
    if args.is_empty() {
        return Err("Usage: :seek +30, :seek -10 or :seek 1:20".into());
    }
    let value = if args.contains(':') {
        if relative {
            return Err("Use seconds for relative seeks".into());
        }
        let parts = args.split(':').collect::<Vec<_>>();
        if !(2..=3).contains(&parts.len()) {
            return Err("Expected minutes:seconds or hours:minutes:seconds".into());
        }
        let mut seconds = 0.0;
        for (i, part) in parts.iter().enumerate() {
            let n = finite_number(part)?;
            if n < 0.0 || (i > 0 && n >= 60.0) {
                return Err("Invalid time component".into());
            }
            seconds = seconds * 60.0 + n;
        }
        if seconds > 100_000_000.0 {
            return Err("Seek position is too large".into());
        }
        seconds
    } else {
        finite_number(args)?
    };
    if !relative && value < 0.0 {
        return Err("Absolute position cannot be negative".into());
    }
    Ok(Command::Seek(value, relative))
}
fn volume(args: &str) -> Result<Command, String> {
    let relative = args.starts_with('+') || args.starts_with('-');
    let value = finite_number(args)?;
    if value.abs() > 100.0 || (!relative && value < 0.0) {
        return Err("Volume must be 0–100, or a relative change within ±100".into());
    }
    Ok(Command::Volume(value, relative))
}

fn set_command(args: &str) -> Result<Command, String> {
    let Some((key, value)) = args.trim().split_once(char::is_whitespace) else {
        return Err("Usage: :set <key> <value>".into());
    };
    let key = key.trim();
    let value = value.trim();
    if value.is_empty() {
        return Err("Setting value cannot be empty".into());
    }
    match key {
        "graphics" => match value {
            "auto" | "kitty" | "iterm2" | "sixel" | "halfblocks" | "off" | "none" => {}
            _ => return Err("graphics must be auto|kitty|iterm2|sixel|halfblocks|off".into()),
        },
        "icons" => match value {
            "auto" | "nerd" | "unicode" | "ascii" | "none" => {}
            _ => return Err("icons must be auto|nerd|unicode|ascii|none".into()),
        },
        "quality" => match value {
            "480" | "480p" | "720" | "720p" | "1080" | "1080p" | "1440" | "1440p" | "2160"
            | "2160p" | "4k" | "best" => {}
            _ => return Err("quality must be 480p|720p|1080p|1440p|2160p|best".into()),
        },
        "columns" => {
            if value != "auto"
                && !value
                    .parse::<u16>()
                    .is_ok_and(|columns| (1..=8).contains(&columns))
            {
                return Err("columns must be auto or 1..8".into());
            }
        }
        "density" => match value {
            "auto" | "comfortable" | "compact" | "dense" => {}
            _ => return Err("density must be auto|comfortable|compact|dense".into()),
        },
        "card-avatars" => match value {
            "auto" | "on" | "off" => {}
            _ => return Err("card-avatars must be auto|on|off".into()),
        },
        "min-card-width" => match value.parse::<u16>() {
            Ok(width) if (28..=40).contains(&width) => {}
            _ => return Err("min-card-width must be 28..40".into()),
        },
        "scrolloff" => match value.parse::<u16>() {
            Ok(rows) if rows <= 12 => {}
            _ => return Err("scrolloff must be 0..12".into()),
        },
        "cache-seconds" => match value {
            "5" | "10" | "20" | "30" | "40" | "45" | "60" | "90" | "120" => {}
            _ => return Err("cache-seconds must be 5|10|20|30|40|45|60|90|120".into()),
        },
        "thumbnail-cache" => match value.parse::<u64>() {
            Ok(mb) if (32..=2048).contains(&mb) => {}
            _ => return Err("thumbnail-cache must be 32..2048 MiB".into()),
        },
        "prefetch-pages" => match value.parse::<usize>() {
            Ok(pages) if pages <= 4 => {}
            _ => return Err("prefetch-pages must be 0..4".into()),
        },
        "network-engine" => match value {
            "auto" | "mpv" | "proxy" => {}
            _ => return Err("network-engine must be auto, mpv or proxy".into()),
        },
        "codec" => match value {
            "auto" | "av1" | "vp9" | "h264" => {}
            _ => return Err("codec must be auto|av1|vp9|h264".into()),
        },
        "audio-codec" => match value {
            "auto" | "opus" | "aac" => {}
            _ => return Err("audio-codec must be auto|opus|aac".into()),
        },
        "hwdec" => match value {
            "auto-safe" | "auto" | "no" | "nvdec" | "nvdec-copy" | "intel-vaapi" | "vaapi"
            | "vulkan" => {}
            _ => {
                return Err(
                    "hwdec must be auto-safe|auto|no|nvdec|nvdec-copy|intel-vaapi|vaapi|vulkan"
                        .into(),
                )
            }
        },
        "action-bar" => match value {
            "auto" | "off" => {}
            _ => return Err("action-bar must be auto|off".into()),
        },
        "emoji" => match value {
            "auto" | "keep" | "strip" => {}
            _ => return Err("emoji must be auto|keep|strip".into()),
        },
        "sidebar-channels"
        | "start-anonymous"
        | "autoplay"
        | "history-sync"
        | "osd-bar"
        | "user-mpv-config"
        | "search-remember"
        | "enhanced-bitrate"
        | "original-audio"
        | "remember-channel-speed" => match value {
            "on" | "off" | "true" | "false" | "yes" | "no" => {}
            _ => return Err(format!("{key} must be on|off")),
        },
        "sidebar-at-launch" => match value {
            "show" | "hide" | "remember" => {}
            _ => return Err("sidebar-at-launch must be show|hide|remember".into()),
        },
        "language" | "region" | "audio-language" | "subtitle-language" => {
            if value.len() > 32 || value.contains(char::is_whitespace) {
                return Err(format!("{key} must be a short language/region tag"));
            }
        }
        "theme" | "download-dir" | "sidebar-key" | "sidebar-alt-key" | "copy-key"
        | "center-key" | "quit-key" => {}
        _ => return Err("Unknown setting key — :help set".into()),
    }
    Ok(Command::Set(key.into(), value.into()))
}

fn queue(args: &str) -> Result<Command, String> {
    match args {
        "" => Ok(Command::Navigate(Screen::Queue)),
        "add" => Ok(Command::QueueAdd(false)),
        "next" => Ok(Command::QueueAdd(true)),
        "remove" => Ok(Command::QueueRemove),
        "clear" => Ok(Command::QueueClear),
        "shuffle" => Ok(Command::QueueShuffle),
        "repeat on" => Ok(Command::QueueRepeat(true)),
        "repeat off" => Ok(Command::QueueRepeat(false)),
        _ => Err("Usage: :queue [add|next|remove|clear|shuffle|repeat on|repeat off]".into()),
    }
}

fn on_off(args: &str, command: fn(bool) -> Command) -> Result<Command, String> {
    match args {
        "on" => Ok(command(true)),
        "off" => Ok(command(false)),
        _ => Err("Expected on or off".into()),
    }
}

fn ab_loop(args: &str) -> Result<Command, String> {
    if args == "off" {
        return Ok(Command::AbLoop(None));
    }
    let mut parts = args.split_whitespace();
    let parse_time = |value: Option<&str>| -> Result<f64, String> {
        match seek(value.unwrap_or(""))? {
            Command::Seek(seconds, false) if seconds >= 0.0 => Ok(seconds),
            _ => Err("Use absolute nonnegative timestamps".into()),
        }
    };
    let start = parse_time(parts.next())?;
    let end = parse_time(parts.next())?;
    if parts.next().is_some() || end <= start {
        return Err("Usage: :ab-loop <start> <end> (end must follow start) or :ab-loop off".into());
    }
    Ok(Command::AbLoop(Some((start, end))))
}

fn subtitles(args: &str) -> Result<Command, String> {
    if matches!(args, "" | "list" | "off" | "next" | "toggle")
        || args.parse::<u64>().is_ok_and(|id| id > 0)
    {
        Ok(Command::Subtitles(if args.is_empty() {
            "list".into()
        } else {
            args.into()
        }))
    } else {
        Err("Usage: :subtitles [list|off|next|toggle|track-id]".into())
    }
}

fn sleep_timer(args: &str) -> Result<Command, String> {
    if args == "off" {
        return Ok(Command::Sleep(None));
    }
    match args.parse::<u16>() {
        Ok(minutes @ 1..=1440) => Ok(Command::Sleep(Some(minutes))),
        _ => Err("Usage: :sleep 1..1440 (minutes) or :sleep off".into()),
    }
}

pub static REGISTRY: &[Spec] = &[
    Spec { name:"subtitles", aliases:&["subs-track"], usage:"subtitles [list|off|next|toggle|track-id]", description:"List or select available MPV subtitle tracks.", parse:subtitles },
    Spec { name:"chat", aliases:&[], usage:"chat live|off|load|hide|unload", description:"Toggle native live chat or control optional MPV chat replay.", parse:|a| if matches!(a,"live"|"off"|"load"|"hide"|"unload") { Ok(Command::Chat(a.into())) } else { Err("Usage: :chat live|off|load|hide|unload".into()) } },
    Spec { name:"sponsorblock", aliases:&[], usage:"sponsorblock on|off", description:"Opt in to sponsor-segment skipping for this session; sends public video IDs to SponsorBlock.", parse:|a|on_off(a,Command::SponsorBlock) },
    Spec { name:"sleep", aliases:&[], usage:"sleep <minutes>|off", description:"Stop playback after 1–1440 minutes, or cancel the timer.", parse:sleep_timer },
    Spec { name:"repeat", aliases:&[], usage:"repeat on|off", description:"Repeat the current video until disabled or a different video is opened.", parse:|a| on_off(a,Command::Repeat) },
    Spec { name:"ab-loop", aliases:&[], usage:"ab-loop <start> <end>|off", description:"Repeat a section using seconds or mm:ss timestamps.", parse:ab_loop },
    Spec { name:"audio-only", aliases:&[], usage:"audio-only on|off", description:"Prefer audio-only streams on subsequent direct MPV playback.", parse:|a| on_off(a,Command::AudioOnly) },
    Spec { name:"speed", aliases:&[], usage:"speed <0.25..4>", description:"Set playback speed and remember it for this channel.", parse:|a| { let v=finite_number(a)?; if (0.25..=4.0).contains(&v) { Ok(Command::Speed(v)) } else { Err("Speed must be 0.25..4".into()) } } },
    Spec { name:"chapter", aliases:&[], usage:"chapter next|prev|<number>|list|find <text>", description:"Jump to or search video chapters.", parse:|a| if matches!(a,"next"|"prev"|"list") || a.strip_prefix("find ").is_some_and(|q| !q.trim().is_empty()) || a.parse::<usize>().is_ok_and(|n| n>0) { Ok(Command::Chapter(a.into())) } else { Err("Usage: :chapter next|prev|<number>|list|find <text>".into()) } },
    Spec { name:"radio", aliases:&[], usage:"radio [on|off]", description:"Append related videos; on refills at EOF, off stops refilling.", parse:|a| if matches!(a,""|"on"|"off") { Ok(Command::Radio(a.into())) } else { Err("Usage: :radio [on|off]".into()) } },
    Spec { name:"transcript", aliases:&[], usage:"transcript <text>", description:"Search local SRT/VTT or public English YouTube captions.", parse:|a| if !a.trim().is_empty() && a.len() <= 256 { Ok(Command::Transcript(a.into())) } else { Err("Usage: :transcript <text>".into()) } },
    Spec { name:"local-playlist", aliases:&["lp"], usage:"local-playlist list|add <name>|show <name>|browse <name>|queue <name>|remove <name> <number>", description:"Manage local playlists and append them to the queue.", parse:|a| Ok(Command::LocalCollection("playlist".into(),a.into())) },
    Spec { name:"bookmark", aliases:&["bm"], usage:"bookmark list|add <name>|open <name>|browse|remove <name>", description:"Save and reopen a playback timestamp locally.", parse:|a| Ok(Command::LocalCollection("bookmark".into(),a.into())) },
    Spec { name:"group", aliases:&[], usage:"group list|add <name>|show <name>|browse <name>|feed <name>|open <name> <number>|remove <name> <number>", description:"Organize and open local channel groups.", parse:|a| Ok(Command::LocalCollection("group".into(),a.into())) },
    Spec { name:"dearrow", aliases:&[], usage:"dearrow", description:"Request optional community title and thumbnail for the selected video; sends its ID hash to DeArrow.", parse:|a| no_args(a,Command::DeArrow) },
    Spec { name:"play-select", aliases:&[], usage:"play-select", description:"Choose available video or audio streams for the selected video.", parse:|a| if a.is_empty() {Ok(Command::PlaySelect)} else {Err("Usage: :play-select".into())} },
    Spec { name:"audio", aliases:&[], usage:"audio", description:"Choose original audio streams for this playback only.", parse:|a| if a.is_empty() {Ok(Command::Audio)} else {Err("Usage: :audio".into())} },
    Spec { name:"quality", aliases:&[], usage:"quality [480p|720p|1080p|1440p|2160p|best]", description:"Show quality or reload the active stream at its current position with a new limit.", parse:|a| match a { "" => Ok(Command::Quality(None)), "480"|"480p"|"720"|"720p"|"1080"|"1080p"|"1440"|"1440p"|"2160"|"2160p"|"4k"|"best" => Ok(Command::Quality(Some(if a=="4k" {"2160p".into()} else if a.chars().all(|c|c.is_ascii_digit()) {format!("{a}p")} else {a.into()}))), _=> Err("Usage: :quality 480p|720p|1080p|1440p|2160p|best".into()) } },
    Spec { name:"home", aliases:&[], usage:"home", description:"Open Home.", parse:|a| no_args(a,Command::Navigate(Screen::Home)) },
    Spec { name:"subscriptions", aliases:&["subs"], usage:"subscriptions", description:"Open the subscriptions feed.", parse:|a| no_args(a,Command::Navigate(Screen::Subscriptions)) },
    Spec { name:"history", aliases:&[], usage:"history [clear search|command|all]", description:"Open account watch history, or clear persisted input history.", parse:|a| match a {""=>Ok(Command::Navigate(Screen::History)), "clear search"=>Ok(Command::HistoryClear("search".into())), "clear command"=>Ok(Command::HistoryClear("command".into())), "clear all"=>Ok(Command::HistoryClear("all".into())), _=>Err("Usage: :history [clear search|command|all]".into())} },
    Spec { name:"watch-later", aliases:&["wl"], usage:"watch-later", description:"Open YouTube Watch Later. Mutations are unavailable.", parse:|a| library(a,Screen::WatchLater) },
    Spec { name:"liked", aliases:&[], usage:"liked", description:"Open liked videos.", parse:|a| no_args(a,Command::Navigate(Screen::Liked)) },
    Spec { name:"playlists", aliases:&[], usage:"playlists", description:"Open your library playlists.", parse:|a| no_args(a,Command::Navigate(Screen::Playlists)) },
    Spec { name:"queue", aliases:&[], usage:"queue [add|next|remove|clear|shuffle|repeat on|repeat off]", description:"Open, modify, shuffle or repeat the local playback queue.", parse:queue },
    Spec { name:"local", aliases:&[], usage:"local", description:"Browse configured local videos.", parse:|a| no_args(a,Command::Navigate(Screen::LocalVideos)) },
    Spec { name:"settings", aliases:&["config"], usage:"settings", description:"Open settings.", parse:|a| no_args(a,Command::Navigate(Screen::Settings)) },
    Spec { name:"account", aliases:&["accounts", "acc", "a"], usage:"account [name|index|add|remove <name>|anon|whoami]", description:"Switch accounts, add a TV login, remove a saved account, or inspect the active session.", parse:|a| Ok(Command::Account(a.into())) },
    Spec { name:"anonymous", aliases:&[], usage:"anonymous", description:"Switch to the built-in anonymous account.", parse:|a|no_args(a,Command::Account("anon".into())) },
    Spec { name:"search-filters", aliases:&["sf"], usage:"search-filters", description:"Edit verified server-side search filters", parse:|_| Ok(Command::SearchFilters) },
    Spec { name:"search", aliases:&[], usage:"search <query>", description:"Search YouTube. Example: :search linux kernel", parse:|a| if a.is_empty(){Err("Usage: :search <query>".into())}else{Ok(Command::Search(a.into()))} },
    Spec { name:"details", aliases:&["now","watch","video-info"], usage:"details", description:"Open the dashboard for the currently playing video with description, comments and suggestions.", parse:|a| no_args(a,Command::Details) },
    Spec { name:"view", aliases:&[], usage:"view [toggle|grid|list]", description:"Switch the current feed between grid and list immediately.", parse:|a| match a {""|"toggle"|"grid"|"list"=>Ok(Command::View(if a.is_empty(){"toggle".into()}else{a.into()})),_=>Err("Usage: :view [toggle|grid|list]".into())} },
    Spec { name:"grid", aliases:&[], usage:"grid", description:"Use grid view for the current feed.", parse:|a| no_args(a,Command::View("grid".into())) },
    Spec { name:"list", aliases:&[], usage:"list", description:"Use list view for the current feed.", parse:|a| no_args(a,Command::View("list".into())) },
    Spec { name:"comments", aliases:&[], usage:"comments", description:"Open/focus comments for the currently playing video.", parse:|a| no_args(a,Command::WatchSection("comments".into())) },
    Spec { name:"description", aliases:&["desc"], usage:"description", description:"Open/focus the current video's description and chapters.", parse:|a| no_args(a,Command::WatchSection("description".into())) },
    Spec { name:"suggestions", aliases:&["up-next"], usage:"suggestions", description:"Open/focus suggestions for the currently playing video.", parse:|a| no_args(a,Command::WatchSection("suggestions".into())) },
    Spec { name:"comment", aliases:&[], usage:"comment new|reply|delete|like|dislike", description:"Create, reply to, delete, like or dislike comments in the current Watch comments view.", parse:|a| match a {"new"|"reply"|"delete"|"like"|"dislike"=>Ok(Command::Comment(a.into())),_=>Err("Usage: :comment new|reply|delete|like|dislike".into())} },
    Spec { name:"channel", aliases:&[], usage:"channel", description:"Open the selected item's channel when its channel ID is available.", parse:|a| no_args(a,Command::Channel) },
    Spec { name:"playlist", aliases:&[], usage:"playlist", description:"Open the selected playlist, without autoplay.", parse:|a| no_args(a,Command::Playlist) },
    Spec { name:"play", aliases:&[], usage:"play", description:"Activate the selected item; resume current playback if no item is selected.", parse:|a| no_args(a,Command::Play) },
    Spec { name:"stats", aliases:&[], usage:"stats", description:"Toggle native playback diagnostics in Watch.", parse:|a| no_args(a,Command::Stats) },
    Spec { name:"pause", aliases:&[], usage:"pause", description:"Pause yute-managed MPV.", parse:|a| no_args(a,Command::Pause) },
    Spec { name:"toggle", aliases:&[], usage:"toggle", description:"Toggle pause in yute-managed MPV.", parse:|a| no_args(a,Command::Toggle) },
    Spec { name:"stop", aliases:&[], usage:"stop", description:"Stop playback.", parse:|a| no_args(a,Command::Stop) },
    Spec { name:"next", aliases:&[], usage:"next", description:"Play and consume the next queued video.", parse:|a| no_args(a,Command::Next) },
    Spec { name:"prev", aliases:&[], usage:"prev", description:"Return to the previously played video in this session.", parse:|a| no_args(a,Command::Prev) },
    Spec { name:"seek", aliases:&[], usage:"seek <seconds|+seconds|-seconds|m:ss|h:mm:ss>", description:"Seek in MPV. Example: :seek 1:20", parse:seek },
    Spec { name:"volume", aliases:&["vol"], usage:"volume <0..100|+change|-change>", description:"Set or adjust MPV volume. Example: :volume +5", parse:volume },
    Spec { name:"mute", aliases:&[], usage:"mute", description:"Toggle MPV mute.", parse:|a| no_args(a,Command::Mute) },
    Spec { name:"login", aliases:&["auth"], usage:"login", description:"Start YouTube TV device-code login.", parse:|a| no_args(a,Command::Login) },
    Spec { name:"logout", aliases:&[], usage:"logout [name|index|prefix]", description:"Confirm removal of the selected saved account, or the active account when omitted.", parse:|a| if a.trim().is_empty() { Ok(Command::Logout) } else { Ok(Command::Account(format!("remove {}", a.trim()))) } },
    Spec { name:"subscribe", aliases:&[], usage:"subscribe", description:"Subscribe to the selected channel using the authenticated backend.", parse:|a| no_args(a,Command::Subscribe(true)) },
    Spec { name:"unsubscribe", aliases:&[], usage:"unsubscribe", description:"Unsubscribe from the selected channel using the authenticated backend.", parse:|a| no_args(a,Command::Subscribe(false)) },
    Spec { name:"like", aliases:&[], usage:"like", description:"Like the selected video using the authenticated backend.", parse:|a| no_args(a,Command::Like(true)) },
    Spec { name:"unlike", aliases:&[], usage:"unlike", description:"Remove the selected video's rating using the authenticated backend.", parse:|a| no_args(a,Command::Like(false)) },
    Spec { name:"open", aliases:&[], usage:"open [video|channel]", description:"Open the selected entity's URL in the system browser.", parse:|a| match a {""|"video"=>Ok(Command::Open(false)),"channel"=>Ok(Command::Open(true)),_=>Err("Usage: :open [video|channel]".into())} },
    Spec { name:"copy", aliases:&[], usage:"copy [url|title|channel]", description:"Copy selected metadata using the existing clipboard tools.", parse:|a| match a {""|"url"=>Ok(Command::Copy(CopyTarget::Url)),"title"=>Ok(Command::Copy(CopyTarget::Title)),"channel"=>Ok(Command::Copy(CopyTarget::Channel)),_=>Err("Usage: :copy [url|title|channel]".into())} },
    Spec { name:"refresh", aliases:&[], usage:"refresh [hard]", description:"Refresh the current route while keeping existing content.", parse:|a| match a {""|"hard"=>Ok(Command::Refresh),_=>Err("Usage: :refresh [hard]".into())} },
    Spec { name:"goto", aliases:&[], usage:"goto <route>", description:"Navigate to a named route.", parse:|a| {
        if a == "goto" || a.is_empty() { return Err("Usage: :goto home|subscriptions|history|watch-later|liked|playlists|queue|local|settings|account".into()); }
        match spec(a).map(|s| (s.parse)("")) { Some(Ok(command @ Command::Navigate(_))) => Ok(command), _ => Err("Unknown route; use :help goto".into()) }
    } },
    Spec { name:"keys", aliases:&[], usage:"keys", description:"Show keyboard bindings.", parse:|a| no_args(a, Command::Keys) },
    Spec { name:"shorts", aliases:&[], usage:"shorts [on|off|toggle]", description:"Show or hide Shorts in browsing feeds without refetching.", parse:|a| match a {"on"=>Ok(Command::Shorts(Some(true))),"off"=>Ok(Command::Shorts(Some(false))),""|"toggle"=>Ok(Command::Shorts(None)),_=>Err("Usage: :shorts on|off|toggle".into())} },
    Spec { name:"filter", aliases:&[], usage:"filter [all|videos|shorts|live|playlists|channels|members|query]", description:"Choose a content type, or filter loaded titles locally.", parse:|a| Ok(Command::Filter(a.into())) },
    Spec { name:"download", aliases:&[], usage:"download pause|resume|retry|status|list|next|run|discard|remove <number> | [playlist] [video|audio] [quality]", description:"Download selected media or resume the last interrupted download.", parse:|a|{if matches!(a,"pause"|"resume"|"retry"|"status"|"list"|"next"|"run"|"discard") || a.strip_prefix("remove ").is_some_and(|n| n.parse::<usize>().is_ok_and(|n| n>0)) || a.split_whitespace().all(|s|matches!(s,"playlist"|"video"|"audio"|"best"|"2160p"|"1440p"|"1080p"|"720p"|"480p"|"360p"|"opus"|"aac"|"mp3"|"flac"|"m4a")){Ok(Command::Download(a.into()))}else{Err("Invalid download mode or quality".into())}} },
    Spec { name:"theme", aliases:&[], usage:"theme terminal|auto|<name>|reload|list|check", description:"Select, reload or validate a semantic theme.", parse:|a| Ok(Command::Theme(if a.is_empty(){"list".into()}else{a.into()})) },
    Spec { name:"graphics", aliases:&[], usage:"graphics auto|kitty|iterm2|sixel|halfblocks|off", description:"Apply terminal graphics mode.", parse:|a| match a {"auto"|"kitty"|"iterm2"|"sixel"|"halfblocks"|"off"|"none"=>Ok(Command::Graphics(a.into())),_=>Err("Usage: :graphics auto|kitty|iterm2|sixel|halfblocks|off".into())} },
    Spec { name:"set", aliases:&[], usage:"set <key> <value>", description:"Change persistent UI/content/playback settings directly. Tab completes supported keys and common values.", parse:set_command },
    Spec { name:"sidebar", aliases:&[], usage:"sidebar [show|hide]", description:"Toggle or set sidebar visibility.", parse:|a| match a {""|"toggle"=>Ok(Command::Sidebar(None)),"show"=>Ok(Command::Sidebar(Some(true))),"hide"=>Ok(Command::Sidebar(Some(false))),_=>Err("Usage: :sidebar [show|hide]".into())} },
    Spec { name:"help", aliases:&[], usage:"help [command]", description:"Show command help; ? shows keyboard shortcuts.", parse:|a| if a.split_whitespace().count()>1{Err("Usage: :help [command]".into())}else{Ok(Command::Help((!a.is_empty()).then(||a.into())))} },
    Spec { name:"quit", aliases:&["q"], usage:"quit", description:"Quit Yute, confirming while playback or a download is active.", parse:|a| no_args(a,Command::Quit(false)) },
    Spec { name:"quit!", aliases:&["q!"], usage:"quit!", description:"Quit immediately.", parse:|a| no_args(a,Command::Quit(true)) },
];

pub fn spec(name: &str) -> Option<&'static Spec> {
    REGISTRY
        .iter()
        .find(|s| s.name == name || s.aliases.contains(&name))
}
pub fn parse(input: &str) -> Result<Command, String> {
    let input = input
        .trim()
        .strip_prefix(':')
        .unwrap_or(input.trim())
        .trim();
    let (name, args) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    let spec = spec(name).ok_or_else(|| {
        if name.is_empty() {
            "Enter a command; :help lists commands".into()
        } else {
            format!("Unknown command '{name}' — use :help")
        }
    })?;
    (spec.parse)(args.trim())
}
pub fn completions(input: &str) -> Vec<String> {
    completions_with_accounts(input, &[])
}

pub fn completions_with_accounts(input: &str, accounts: &[String]) -> Vec<String> {
    let input = input.trim_start();
    let subcommands: &[(&str, &[&str])] = &[
        ("account", &["add", "remove", "anon", "whoami"]),
        (
            "queue",
            &[
                "add",
                "next",
                "remove",
                "clear",
                "shuffle",
                "repeat on",
                "repeat off",
            ],
        ),
        ("subtitles", &["list", "off", "next"]),
        ("sponsorblock", &["on", "off"]),
        ("sleep", &["off"]),
        ("comment", &["new", "reply", "delete", "like", "dislike"]),
        (
            "filter",
            &["all", "videos", "shorts", "live", "playlists", "channels"],
        ),
        (
            "quality",
            &["480p", "720p", "1080p", "1440p", "2160p", "best"],
        ),
        ("sidebar", &["show", "hide", "toggle"]),
        ("shorts", &["on", "off", "toggle"]),
        (
            "set",
            &[
                "graphics",
                "theme",
                "icons",
                "quality",
                "columns",
                "density",
                "card-avatars",
                "min-card-width",
                "scrolloff",
                "action-bar",
                "sidebar-channels",
                "sidebar-at-launch",
                "start-anonymous",
                "autoplay",
                "history-sync",
                "osd-bar",
                "user-mpv-config",
                "cache-seconds",
                "codec",
                "network-engine",
                "audio-codec",
                "enhanced-bitrate",
                "original-audio",
                "remember-channel-speed",
                "hwdec",
                "audio-language",
                "subtitle-language",
                "language",
                "region",
                "emoji",
                "thumbnail-cache",
                "prefetch-pages",
                "download-dir",
                "sidebar-key",
                "sidebar-alt-key",
                "copy-key",
                "center-key",
                "quit-key",
            ],
        ),
        (
            "set graphics",
            &["sixel", "kitty", "iterm2", "halfblocks", "none", "auto"],
        ),
        (
            "set quality",
            &["480p", "720p", "1080p", "1440p", "2160p", "best"],
        ),
        ("set icons", &["auto", "nerd", "unicode", "ascii", "none"]),
        (
            "set columns",
            &["auto", "1", "2", "3", "4", "5", "6", "7", "8"],
        ),
        ("set density", &["auto", "comfortable", "compact", "dense"]),
        ("set card-avatars", &["auto", "on", "off"]),
        ("set action-bar", &["auto", "off"]),
        ("set codec", &["auto", "av1", "vp9", "h264"]),
        ("set audio-codec", &["auto", "opus", "aac"]),
        (
            "set hwdec",
            &[
                "auto-safe",
                "auto",
                "no",
                "nvdec",
                "nvdec-copy",
                "intel-vaapi",
                "vaapi",
                "vulkan",
            ],
        ),
        (
            "set cache-seconds",
            &["5", "10", "20", "30", "40", "45", "60", "90", "120"],
        ),
        ("set network-engine", &["auto", "mpv", "proxy"]),
        ("set emoji", &["auto", "keep", "strip"]),
        ("set sidebar-channels", &["on", "off"]),
        ("set sidebar-at-launch", &["show", "hide", "remember"]),
        ("set start-anonymous", &["on", "off"]),
        ("set autoplay", &["on", "off"]),
        ("set history-sync", &["on", "off"]),
        ("set search-remember", &["on", "off"]),
        ("set enhanced-bitrate", &["on", "off"]),
        ("set original-audio", &["on", "off"]),
        ("set remember-channel-speed", &["on", "off"]),
        ("chapter", &["next", "prev"]),
        ("repeat", &["on", "off"]),
        ("ab-loop", &["off"]),
        ("audio-only", &["on", "off"]),
        ("history clear", &["search", "command", "all"]),
        ("set osd-bar", &["on", "off"]),
        ("set user-mpv-config", &["on", "off"]),
        ("copy", &["url", "title", "channel"]),
        ("open", &["video", "channel"]),
    ];
    let (head, tail) = input.split_once(' ').unwrap_or((input, ""));
    if matches!(head, "account" | "accounts" | "acc" | "a") && input.contains(' ') {
        return ["add", "remove", "anon", "whoami"]
            .iter()
            .map(|s| s.to_string())
            .chain(accounts.iter().cloned())
            .filter(|s| s.starts_with(tail))
            .map(|s| format!("{head} {s}"))
            .collect();
    }
    let candidates: Vec<String> = if input.starts_with("goto ") {
        REGISTRY
            .iter()
            .filter(|s| s.name != "goto")
            .filter(|s| matches!((s.parse)(""), Ok(Command::Navigate(_))))
            .map(|s| format!("goto {}", s.name))
            .collect()
    } else if let Some((prefix, values)) = subcommands
        .iter()
        .rev()
        .find(|(prefix, _)| input.starts_with(&format!("{prefix} ")))
    {
        values.iter().map(|v| format!("{prefix} {v}")).collect()
    } else {
        REGISTRY.iter().map(|s| s.name.to_string()).collect()
    };
    let mut matches: Vec<_> = candidates
        .into_iter()
        .filter_map(|name| {
            if name.starts_with(input) {
                return Some((0, name));
            }
            if !input.contains(' ') {
                if spec(input).is_some_and(|s| s.name == name) {
                    return Some((0, name));
                }
                let same_initial = input
                    .chars()
                    .next()
                    .zip(name.chars().next())
                    .is_some_and(|(input, candidate)| input == candidate);
                let mut chars = name.chars();
                if same_initial && input.chars().all(|ch| chars.by_ref().any(|c| c == ch)) {
                    return Some((1, name));
                }
            }
            None
        })
        .collect();
    matches.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(&b.1))
    });
    matches.into_iter().map(|(_, name)| name).collect()
}
fn markdown_cell(text: &str) -> String {
    text.replace('|', r"\|").replace('\n', " ")
}

pub fn markdown_reference() -> String {
    let mut out = String::from(
        "# Command mode\n\nGenerated from `crates/yute/src/commands.rs::REGISTRY`. Do not edit the table by hand.\n\nPress `:` to enter command mode. Up/Down and Ctrl-p/Ctrl-n navigate 200-entry prefix-aware persistent history; Down past the newest match restores the draft. Tab completes commands/arguments. `:history clear search|command|all` clears persisted input history.\n\n| Command | Aliases | Description |\n| --- | --- | --- |\n",
    );
    for spec in REGISTRY {
        let aliases = if spec.aliases.is_empty() {
            "—".to_string()
        } else {
            spec.aliases
                .iter()
                .map(|alias| format!("`:{alias}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push_str(&format!(
            "| `:{}` | {} | {} |\n",
            markdown_cell(spec.usage),
            aliases,
            markdown_cell(spec.description),
        ));
    }
    out.push_str("\nCommands are parsed as typed actions; they never evaluate a shell. `?` opens contextual keyboard Help, while `:help [command]` describes command syntax.\n");
    out
}

pub fn help(topic: Option<&str>) -> Result<String, String> {
    if let Some(topic) = topic {
        let s = spec(topic).ok_or_else(|| format!("No command named '{topic}'"))?;
        Ok(format!(":{}\n{}", s.usage, s.description))
    } else {
        Ok("Commands\n:help <name> shows syntax and examples.\nNavigate: home subscriptions history watch-later liked playlists queue local settings account\nVideo: details comments description suggestions play pause toggle stop next prev seek volume mute quality\nBrowse: search filter view grid list channel playlist shorts sidebar\nAccount: login logout subscribe unsubscribe like unlike\nTools: download open copy graphics theme set refresh keys quit\nNormal mode: v toggles grid/list, yy copies URL, zz centers, Space-e or Alt-e sidebar. Tab completes commands.".into())
    }
}

#[derive(Clone, Default)]
pub struct History {
    entries: VecDeque<String>,
    cursor: Option<usize>,
    draft: String,
    prefix: String,
}
impl History {
    pub const LIMIT: usize = 200;
    pub fn record(&mut self, input: &str) {
        let input = input.trim();
        if input.is_empty() {
            self.reset();
            return;
        }
        self.entries.retain(|entry| entry != input);
        self.entries.push_back(input.into());
        while self.entries.len() > Self::LIMIT {
            self.entries.pop_front();
        }
        self.reset();
    }
    pub fn reset(&mut self) {
        self.cursor = None;
        self.draft.clear();
        self.prefix.clear();
    }
    pub fn previous(&mut self, current: &str) -> String {
        if self.entries.is_empty() {
            return current.into();
        }
        let end = if let Some(i) = self.cursor {
            i
        } else {
            self.draft = current.into();
            self.prefix = current.into();
            self.entries.len()
        };
        if let Some(i) = (0..end)
            .rev()
            .find(|i| self.entries[*i].starts_with(&self.prefix))
        {
            self.cursor = Some(i);
            return self.entries[i].clone();
        }
        self.cursor
            .map(|i| self.entries[i].clone())
            .unwrap_or_else(|| current.into())
    }
    pub fn next_entry(&mut self) -> String {
        let Some(i) = self.cursor else {
            return self.draft.clone();
        };
        if let Some(next) =
            (i + 1..self.entries.len()).find(|j| self.entries[*j].starts_with(&self.prefix))
        {
            self.cursor = Some(next);
            return self.entries[next].clone();
        }
        self.cursor = None;
        self.draft.clone()
    }
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }
    pub fn selected_index(&self) -> Option<usize> {
        self.cursor
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn is_browsing(&self) -> bool {
        self.cursor.is_some()
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.reset();
    }
    pub fn remove_current(&mut self) -> bool {
        let Some(index) = self.cursor.take() else {
            return false;
        };
        self.entries.remove(index);
        self.draft.clear();
        self.prefix.clear();
        true
    }
    pub fn from_entries(entries: impl IntoIterator<Item = String>) -> Self {
        let mut history = Self::default();
        for entry in entries {
            history.record(&entry);
        }
        history.reset();
        history
    }
    fn owned_entries(&self) -> Vec<String> {
        self.entries.iter().cloned().collect()
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct HistoryFile {
    search: Vec<String>,
    command: Vec<String>,
}

pub fn history_path(namespace: &str) -> PathBuf {
    yute_core::config::state_dir().join(format!("history-{namespace}.json"))
}

pub fn load_histories(namespace: &str, remember_search: bool) -> (History, History) {
    let data = std::fs::read(history_path(namespace))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<HistoryFile>(&bytes).ok())
        .unwrap_or_default();
    let search = if remember_search {
        History::from_entries(data.search)
    } else {
        History::default()
    };
    (search, History::from_entries(data.command))
}

pub fn save_histories(
    namespace: &str,
    search: &History,
    command: &History,
    remember_search: bool,
) -> std::io::Result<()> {
    let dir = yute_core::config::state_dir();
    std::fs::create_dir_all(&dir)?;
    let target = history_path(namespace);
    let tmp = dir.join(format!(".history-{namespace}-{}.tmp", std::process::id()));
    let payload = HistoryFile {
        search: if remember_search {
            search.owned_entries()
        } else {
            vec![]
        },
        command: command.owned_entries(),
    };
    let bytes = serde_json::to_vec(&payload).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, target)
}
