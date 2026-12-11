//! Explicit, temporary public-caption retrieval via the existing yt-dlp dependency.
use anyhow::{Context, Result};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

const MAX_BYTES: u64 = 512 * 1024;
fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn read_caption(path: &Path) -> Result<String> {
    let meta = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        meta.is_file() && meta.len() <= MAX_BYTES,
        "Caption exceeds 512 KiB or is not a regular file"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_BYTES, "Caption exceeds 512 KiB");
    Ok(String::from_utf8(bytes)?)
}
pub async fn public_english_caption(id: &str) -> Result<String> {
    anyhow::ensure!(valid_id(id), "Select a YouTube video");
    let dir = tempfile::tempdir()?;
    let mut cmd = tokio::process::Command::new("yt-dlp");
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "--ignore-config",
            "--no-cache-dir",
            "--no-playlist",
            "--skip-download",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            "en",
            "--sub-format",
            "vtt",
            "--socket-timeout",
            "10",
            "--retries",
            "1",
            "--fragment-retries",
            "1",
            "--js-runtimes",
            "node",
            "--output",
        ])
        .arg(dir.path().join("caption.%(ext)s"))
        .arg(format!("https://www.youtube.com/watch?v={id}"));
    let status = tokio::time::timeout(Duration::from_secs(45), cmd.status())
        .await
        .context("Caption request timed out")?
        .context("Could not launch yt-dlp")?;
    anyhow::ensure!(status.success(), "Public caption request failed");
    let path = dir.path().join("caption.en.vtt");
    anyhow::ensure!(path.is_file(), "No English captions available");
    tokio::task::spawn_blocking(move || {
        let _dir = dir;
        read_caption(&path)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_input_and_read_limits() {
        assert!(valid_id("abcdefghijk"));
        assert!(!valid_id("../abcdefgh"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("caption.en.vtt");
        std::fs::write(&path, b"WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nExample").unwrap();
        assert!(read_caption(&path).unwrap().contains("Example"));
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(read_caption(&path).is_err());
    }
}
