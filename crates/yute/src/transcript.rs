//! Bounded, on-demand local sidecar search; no automatic remote requests.
use std::{io::Read, path::Path};
const MAX_BYTES: u64 = 512 * 1024;
const MAX_MATCHES: usize = 10;

pub fn search_text(text: &str, query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    if query.trim().is_empty() {
        return Vec::new();
    }
    let normalized = text.replace("\r\n", "\n");
    normalized
        .split("\n\n")
        .filter_map(|block| {
            let mut lines = block.lines();
            let timing = lines.find(|line| line.contains(" --> "))?;
            let start = timing.split(" --> ").next()?.trim().replace(',', ".");
            let start = start.split('.').next()?;
            if !start.chars().all(|c| c.is_ascii_digit() || c == ':') || !start.contains(':') {
                return None;
            }
            let body = lines.map(str::trim).collect::<Vec<_>>().join(" ");
            if !body.to_lowercase().contains(&query) {
                return None;
            }
            let excerpt: String = body.chars().filter(|c| !c.is_control()).take(160).collect();
            Some(format!("{start}  {excerpt}"))
        })
        .take(MAX_MATCHES)
        .collect()
}

pub fn search_sidecar(video: &Path, query: &str) -> anyhow::Result<Vec<String>> {
    anyhow::ensure!(
        video.is_absolute() && video.is_file(),
        "Local video with a sidecar required"
    );
    for ext in ["srt", "vtt"] {
        let path = video.with_extension(ext);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        anyhow::ensure!(
            meta.is_file() && meta.len() <= MAX_BYTES,
            "Subtitle sidecar is not a regular file or exceeds 512 KiB"
        );
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Subtitle sidecar exceeds 512 KiB"
        );
        return Ok(search_text(std::str::from_utf8(&bytes)?, query));
    }
    anyhow::bail!("No matching .srt or .vtt sidecar")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_is_case_insensitive_timestamped_and_bounded() {
        let block = "1\r\n00:00:03,000 --> 00:00:04,000\r\nHello World\r\n\r\n";
        let matches = search_text(&block.repeat(20), "WORLD");
        assert_eq!(matches.len(), 10);
        assert_eq!(matches[0], "00:00:03  Hello World");
        assert!(search_text(block, "other").is_empty());
        assert_eq!(
            search_text("WEBVTT\n\n00:02.000 --> 00:03.000\nneedle", "needle"),
            ["00:02  needle"]
        );
    }
}
