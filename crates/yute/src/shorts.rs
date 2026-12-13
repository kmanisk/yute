//! A bounded, transient playback session, independent of the persistent queue.
use crate::backend::models::{Card, LiveState, MembershipState, VideoCard};
use std::collections::HashSet;

const MAX_SHORTS: usize = 256;

pub fn eligible(video: &VideoCard) -> bool {
    video.badges.iter().any(|b| b == "SHORTS")
        && video.live == LiveState::None
        && video.membership() != MembershipState::MembersOnly
}

#[derive(Debug)]
pub struct Session {
    videos: Vec<VideoCard>,
    index: usize,
    pub last_control: u64,
    pub preload_request: Option<(Vec<String>, String, Option<&'static str>)>,
}

impl Session {
    pub fn from_feed<'a>(
        selected: &VideoCard,
        cards: impl Iterator<Item = &'a Card>,
    ) -> Option<Self> {
        if !eligible(selected) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut videos: Vec<_> = cards
            .filter_map(|card| match card {
                Card::Video(v) if eligible(v) && seen.insert(v.id.clone()) => Some(v.clone()),
                _ => None,
            })
            .take(MAX_SHORTS)
            .collect();
        let index = if let Some(index) = videos.iter().position(|v| v.id == selected.id) {
            index
        } else {
            if videos.len() == MAX_SHORTS {
                videos.pop();
            }
            videos.push(selected.clone());
            videos.len() - 1
        };
        Some(Self {
            videos,
            index,
            last_control: 0,
            preload_request: None,
        })
    }

    pub fn upcoming(&self, count: u8) -> Vec<String> {
        self.videos
            .iter()
            .skip(self.index + 1)
            .take(count.min(3) as usize)
            .map(|v| v.id.clone())
            .collect()
    }

    pub fn current_id(&self) -> &str {
        &self.videos[self.index].id
    }

    pub fn position(&self) -> (usize, usize) {
        (self.index + 1, self.videos.len())
    }

    pub fn target(&self, forward: bool) -> Option<(usize, VideoCard)> {
        let index = if forward {
            self.index.checked_add(1)?
        } else {
            self.index.checked_sub(1)?
        };
        self.videos.get(index).cloned().map(|v| (index, v))
    }

    pub fn select(&mut self, index: usize) {
        debug_assert!(index < self.videos.len());
        self.index = index;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn video(id: &str, short: bool) -> VideoCard {
        VideoCard {
            id: id.into(),
            title: id.into(),
            channel: String::new(),
            channel_id: None,
            verified: false,
            duration: None,
            views: None,
            published: None,
            thumb_url: String::new(),
            progress_pct: None,
            live: LiveState::None,
            badges: if short { vec!["SHORTS".into()] } else { vec![] },
            resume_time_sec: None,
        }
    }
    #[test]
    fn session_is_ordered_deduplicated_and_short_only() {
        let a = video("a", true);
        let b = video("b", true);
        let c = video("c", true);
        let mut member = video("member", true);
        member.badges.push("Members only".into());
        let mut live = video("live", true);
        live.live = LiveState::Live;
        let cards = [
            a.clone(),
            video("long", false),
            b.clone(),
            b.clone(),
            member,
            live,
            c.clone(),
        ]
        .map(Card::Video);
        let mut s = Session::from_feed(&b, cards.iter()).unwrap();
        assert_eq!(s.position(), (2, 3));
        assert_eq!(s.upcoming(3), vec!["c"]);
        assert!(s.upcoming(0).is_empty());
        let (i, v) = s.target(true).unwrap();
        assert_eq!(v.id, "c");
        s.select(i);
        assert!(s.target(true).is_none());
        assert_eq!(s.target(false).unwrap().1.id, "b");
        assert!(Session::from_feed(&video("long", false), cards.iter()).is_none());
    }
    #[test]
    fn selected_short_is_retained_when_outside_bounded_feed() {
        let cards = (0..300)
            .map(|i| Card::Video(video(&i.to_string(), true)))
            .collect::<Vec<_>>();
        let selected = video("299", true);
        let s = Session::from_feed(&selected, cards.iter()).unwrap();
        assert_eq!(s.current_id(), "299");
        assert_eq!(s.position(), (256, 256));
        assert!(s.target(true).is_none());
    }
}
