//! Bounded account-local collections; no background work.
use crate::backend::models::{ChannelCard, VideoCard};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_NAMES: usize = 32;
const MAX_ITEMS: usize = 128;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bookmark {
    pub video: VideoCard,
    pub seconds: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Collections {
    pub playlists: BTreeMap<String, Vec<VideoCard>>,
    pub bookmarks: BTreeMap<String, Bookmark>,
    pub groups: BTreeMap<String, Vec<ChannelCard>>,
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
}
fn valid_map<T>(map: &BTreeMap<String, Vec<T>>) -> bool {
    map.len() <= MAX_NAMES
        && map
            .iter()
            .all(|(n, v)| valid_name(n) && v.len() <= MAX_ITEMS)
}
fn add<T>(
    map: &mut BTreeMap<String, Vec<T>>,
    name: &str,
    item: T,
    id: impl Fn(&T) -> &str,
) -> Result<()> {
    ensure!(
        valid_name(name),
        "Use 1–48 letters, digits, hyphens or underscores"
    );
    ensure!(valid_id(id(&item)), "Invalid item identity");
    ensure!(
        map.contains_key(name) || map.len() < MAX_NAMES,
        "Collection limit reached"
    );
    let items = map.entry(name.into()).or_default();
    ensure!(
        !items.iter().any(|old| id(old) == id(&item)),
        "Item already exists"
    );
    ensure!(items.len() < MAX_ITEMS, "Item limit reached");
    items.push(item);
    Ok(())
}
fn remove<T>(map: &mut BTreeMap<String, Vec<T>>, name: &str, index: usize) -> Result<()> {
    let items = map.get_mut(name).context("Collection not found")?;
    ensure!(
        index > 0 && index <= items.len(),
        "Item number out of range"
    );
    items.remove(index - 1);
    if items.is_empty() {
        map.remove(name);
    }
    Ok(())
}
impl Collections {
    pub fn path(namespace: &str) -> Result<PathBuf> {
        ensure!(
            namespace.len() == 24 && namespace.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid namespace"
        );
        Ok(crate::config::state_dir().join(format!("collections-{namespace}.json")))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            valid_map(&self.playlists) && valid_map(&self.groups),
            "Collection limits exceeded"
        );
        ensure!(
            self.bookmarks.len() <= MAX_ITEMS
                && self.bookmarks.iter().all(|(n, b)| valid_name(n)
                    && valid_id(&b.video.id)
                    && b.seconds <= 100_000_000),
            "Invalid bookmarks"
        );
        ensure!(
            self.playlists.values().flatten().all(|v| valid_id(&v.id))
                && self
                    .groups
                    .values()
                    .flatten()
                    .all(|c| crate::backend::models::youtube_channel_id(&c.id).is_some()),
            "Invalid item"
        );
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        ensure!(
            meta.is_file() && meta.len() <= MAX_BYTES,
            "Invalid or oversized collection file"
        );
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "Collection exceeds 4 MiB");
        let state: Self = serde_json::from_slice(&bytes)?;
        state.validate()?;
        Ok(state)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "Collection exceeds 4 MiB");
        crate::credentials::atomic_write(path, &bytes)
    }
    pub fn add_video(&mut self, name: &str, mut video: VideoCard) -> Result<()> {
        video.resume_time_sec = None;
        video.progress_pct = None;
        add(&mut self.playlists, name, video, |v| &v.id)
    }
    pub fn remove_video(&mut self, name: &str, index: usize) -> Result<()> {
        remove(&mut self.playlists, name, index)
    }
    pub fn add_channel(&mut self, name: &str, channel: ChannelCard) -> Result<()> {
        ensure!(
            crate::backend::models::youtube_channel_id(&channel.id).is_some(),
            "Select a real YouTube channel"
        );
        add(&mut self.groups, name, channel, |c| &c.id)
    }
    pub fn remove_channel(&mut self, name: &str, index: usize) -> Result<()> {
        remove(&mut self.groups, name, index)
    }
    pub fn add_bookmark(&mut self, name: &str, video: VideoCard, seconds: u64) -> Result<()> {
        ensure!(
            valid_name(name) && valid_id(&video.id) && seconds <= 100_000_000,
            "Invalid bookmark"
        );
        ensure!(
            !self.bookmarks.contains_key(name),
            "Bookmark exists; remove it first"
        );
        ensure!(self.bookmarks.len() < MAX_ITEMS, "Bookmark limit reached");
        self.bookmarks
            .insert(name.into(), Bookmark { video, seconds });
        Ok(())
    }
    pub fn remove_bookmark(&mut self, name: &str) -> Result<()> {
        self.bookmarks.remove(name).context("Bookmark not found")?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn video() -> VideoCard {
        VideoCard {
            id: "abcdefghijk".into(),
            title: "Fixture".into(),
            channel: "Channel".into(),
            channel_id: None,
            verified: false,
            duration: None,
            views: None,
            published: None,
            thumb_url: String::new(),
            progress_pct: None,
            live: crate::backend::models::LiveState::None,
            badges: vec![],
            resume_time_sec: None,
        }
    }
    #[test]
    fn round_trip_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.json");
        let mut s = Collections::load(&path).unwrap();
        s.add_video("study", video()).unwrap();
        assert!(s.add_video("study", video()).is_err());
        s.add_bookmark("point", video(), 42).unwrap();
        assert!(s.add_bookmark("point", video(), 43).is_err());
        s.add_channel(
            "tech",
            ChannelCard {
                id: format!("UC{}", "a".repeat(22)),
                title: "Example".into(),
                handle: None,
                subscribers: None,
                avatar_url: None,
                verified: false,
            },
        )
        .unwrap();
        s.save(&path).unwrap();
        let mut s = Collections::load(&path).unwrap();
        assert_eq!(s.playlists["study"].len(), 1);
        assert_eq!(s.bookmarks["point"].seconds, 42);
        assert_eq!(s.groups["tech"].len(), 1);
        assert!(s.remove_video("study", 0).is_err());
        s.remove_video("study", 1).unwrap();
        s.remove_channel("tech", 1).unwrap();
        s.remove_bookmark("point").unwrap();
        assert!(s.playlists.is_empty() && s.groups.is_empty() && s.bookmarks.is_empty());
    }
    #[test]
    fn rejects_bad_namespace_and_corrupt_data() {
        assert!(Collections::path("../invalid").is_err());
        assert!(Collections::path(&"a".repeat(24)).is_ok());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        std::fs::write(&path, b"not json").unwrap();
        assert!(Collections::load(&path).is_err());
        assert!(Collections::default().add_video("../bad", video()).is_err());
    }
}
