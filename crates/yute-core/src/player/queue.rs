use crate::backend::models::VideoCard;
use std::collections::VecDeque;

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct PlayQueue {
    items: VecDeque<VideoCard>,
    repeat: bool,
    revision: u64,
}

#[allow(dead_code)]
impl PlayQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_back(&mut self, video: VideoCard) {
        if self.items.len() < 512 {
            self.items.push_back(video);
            self.changed();
        }
    }

    pub fn push_front(&mut self, video: VideoCard) {
        if self.items.len() < 512 {
            self.items.push_front(video);
            self.changed();
        }
    }

    pub fn pop_next(&mut self) -> Option<VideoCard> {
        let video = self.items.pop_front()?;
        if self.repeat {
            let mut repeated = video.clone();
            repeated.resume_time_sec = None;
            repeated.progress_pct = None;
            self.items.push_back(repeated);
        }
        self.changed();
        Some(video)
    }

    pub fn from_saved(items: Vec<VideoCard>, repeat: bool) -> Self {
        Self {
            items: items.into_iter().take(512).collect(),
            repeat,
            revision: 0,
        }
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn repeat(&self) -> bool {
        self.repeat
    }
    pub fn set_repeat(&mut self, repeat: bool) {
        if self.repeat != repeat {
            self.repeat = repeat;
            self.changed();
        }
    }

    pub fn shuffle(&mut self) -> anyhow::Result<()> {
        let len = self.items.len();
        if len < 2 {
            return Ok(());
        }
        // Generate the entire permutation before mutating the queue.
        let mut indices = Vec::with_capacity(len - 1);
        for i in (1..len).rev() {
            let bound = (i + 1) as u64;
            let j = loop {
                let mut bytes = [0u8; 8];
                getrandom::fill(&mut bytes)
                    .map_err(|_| anyhow::anyhow!("OS random source unavailable"))?;
                let n = u64::from_ne_bytes(bytes);
                if n < u64::MAX - u64::MAX % bound {
                    break (n % bound) as usize;
                }
            };
            indices.push((i, j));
        }
        for (i, j) in indices {
            self.items.swap(i, j);
        }
        self.changed();
        Ok(())
    }

    pub fn items(&self) -> &VecDeque<VideoCard> {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn remove(&mut self, index: usize) -> Option<VideoCard> {
        let removed = self.items.remove(index);
        if removed.is_some() {
            self.changed();
        }
        removed
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.changed();
        }
    }
}
