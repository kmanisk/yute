//! Bounded local playback state; callers choose the account namespace and save
//! only at checkpoints, not on every player event.
use super::queue::PlayQueue;
use crate::backend::models::{LiveState, VideoCard};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 512;
const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    positions: BTreeMap<String, Position>,
    queue: Vec<VideoCard>,
    repeat: bool,
    sequence: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Position {
    seconds: u64,
    updated: u64,
}

impl SessionState {
    pub fn path(namespace: &str) -> PathBuf {
        // Namespace is derived from a digest, never an account display name.
        crate::config::state_dir().join(format!("playback-{namespace}.json"))
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Playback state exceeds size limit"
        );
        let mut state: Self = serde_json::from_slice(&bytes)?;
        state.queue.truncate(MAX_ENTRIES);
        state
            .positions
            .retain(|id, pos| valid_id(id) && pos.seconds >= 10);
        while state.positions.len() > MAX_ENTRIES {
            state.evict_oldest();
        }
        state.sequence = state
            .positions
            .values()
            .map(|p| p.updated)
            .max()
            .unwrap_or(0);
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(self)?;
        anyhow::ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Playback state exceeds size limit"
        );
        crate::credentials::atomic_write(path, &bytes)
    }

    pub fn restore_queue(&self) -> PlayQueue {
        PlayQueue::from_saved(self.queue.clone(), self.repeat)
    }

    pub fn snapshot_queue(&mut self, queue: &PlayQueue) {
        self.queue = queue.items().iter().cloned().collect();
        self.repeat = queue.repeat();
    }

    pub fn resume(&self, id: &str) -> Option<u64> {
        self.positions.get(id).map(|p| p.seconds)
    }

    pub fn record(
        &mut self,
        video: &VideoCard,
        position: f64,
        duration: f64,
        completed: bool,
    ) -> bool {
        if video.live != LiveState::None || !valid_id(&video.id) {
            return false;
        }
        if completed {
            return self.positions.remove(&video.id).is_some();
        }
        if !position.is_finite() || !duration.is_finite() || duration <= 0.0 || position < 0.0 {
            return false;
        }
        if position < 10.0 || position >= duration * 0.95 {
            return self.positions.remove(&video.id).is_some();
        }
        let seconds = position as u64;
        if self.resume(&video.id) == Some(seconds) {
            return false;
        }
        if self.positions.len() >= MAX_ENTRIES && !self.positions.contains_key(&video.id) {
            self.evict_oldest();
        }
        self.sequence = self.sequence.saturating_add(1);
        self.positions.insert(
            video.id.clone(),
            Position {
                seconds,
                updated: self.sequence,
            },
        );
        true
    }

    fn evict_oldest(&mut self) {
        if let Some(key) = self
            .positions
            .iter()
            .min_by_key(|(_, p)| p.updated)
            .map(|(key, _)| key.clone())
        {
            self.positions.remove(&key);
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
}

pub fn private_profile() -> anyhow::Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new().prefix("yute-private-").tempdir()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn video(id: &str) -> VideoCard {
        VideoCard {
            id: id.into(),
            title: "fixture".into(),
            channel: "fixture".into(),
            channel_id: None,
            verified: false,
            duration: None,
            views: None,
            published: None,
            thumb_url: String::new(),
            progress_pct: None,
            live: LiveState::None,
            badges: vec![],
            resume_time_sec: None,
        }
    }

    #[test]
    fn state_roundtrip_and_completion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playback.json");
        let mut state = SessionState::default();
        let mut queue = PlayQueue::new();
        queue.push_back(video("first"));
        queue.push_back(video("second"));
        queue.set_repeat(true);
        state.snapshot_queue(&queue);
        assert!(state.record(&video("first"), 25.0, 100.0, false));
        assert!(!state.record(&video("first"), f64::NAN, 100.0, false));
        state.save(&path).unwrap();
        let mut restored = SessionState::load(&path).unwrap();
        assert_eq!(restored.resume("first"), Some(25));
        let mut queue = restored.restore_queue();
        assert!(queue.repeat());
        assert_eq!(queue.pop_next().unwrap().id, "first");
        assert_eq!(queue.items().back().unwrap().id, "first");
        assert!(restored.record(&video("first"), 99.0, 100.0, true));
        assert_eq!(restored.resume("first"), None);
        assert_eq!(
            SessionState::load(&dir.path().join("other-account.json"))
                .unwrap()
                .resume("first"),
            None
        );
    }

    #[test]
    fn shuffle_is_a_permutation_and_queue_is_bounded() {
        let mut queue = PlayQueue::new();
        for n in 0..600 {
            queue.push_back(video(&format!("video-{n}")));
        }
        assert_eq!(queue.len(), MAX_ENTRIES);
        let mut expected = queue
            .items()
            .iter()
            .map(|v| v.id.clone())
            .collect::<Vec<_>>();
        expected.sort();
        queue.shuffle().unwrap();
        let mut actual = queue
            .items()
            .iter()
            .map(|v| v.id.clone())
            .collect::<Vec<_>>();
        actual.sort();
        assert_eq!(actual, expected);
    }

    #[test]
    fn rewind_clears_resume_but_invalid_telemetry_does_not() {
        let mut state = SessionState::default();
        let video = video("rewound");
        assert!(state.record(&video, 40.0, 100.0, false));
        for position in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            assert!(!state.record(&video, position, 100.0, false));
            assert_eq!(state.resume(&video.id), Some(40));
        }
        assert!(!state.record(&video, 0.0, 0.0, false));
        assert_eq!(state.resume(&video.id), Some(40));
        assert!(state.record(&video, 5.0, 100.0, false));
        assert_eq!(state.resume(&video.id), None);
    }

    #[test]
    fn state_is_bounded() {
        let mut state = SessionState::default();
        for n in 0..600 {
            state.record(&video(&format!("video-{n}")), 20.0, 100.0, false);
        }
        assert_eq!(state.positions.len(), MAX_ENTRIES);
        assert_eq!(state.resume("video-0"), None);
        assert_eq!(state.resume("video-599"), Some(20));
    }
}
