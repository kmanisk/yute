//! Filesystem-event driven theme reloads. Unrelated config writes are ignored.
use crate::{config::Config, events::AppEvent, theme::Theme};
use notify::{RecursiveMode, Watcher};
use std::hash::{Hash, Hasher};
use tokio::sync::mpsc::Sender;

pub fn load(light: Option<bool>) -> anyhow::Result<(Config, Theme)> {
    let c = Config::load_checked()?;
    let t = Theme::resolve(&c, light)?;
    Ok((c, t))
}

/// Signature of only data that can change the resolved theme. Runtime/layout
/// settings intentionally do not participate, so yute's own config saves do
/// not cause a repaint or a reload event.
pub(crate) fn theme_signature(config: &Config, theme: &Theme, light: Option<bool>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    config.general.theme.hash(&mut h);
    config.general.theme_dark.hash(&mut h);
    config.general.theme_light.hash(&mut h);
    light.hash(&mut h);
    format!("{:?}", theme.styles).hash(&mut h);
    h.finish()
}

pub fn watch(tx: Sender<AppEvent>) {
    tokio::spawn(async move {
        let path = crate::config::config_dir();
        if tokio::fs::create_dir_all(path.join("themes"))
            .await
            .is_err()
        {
            return;
        }
        let light = crate::terminal::background_light();
        let mut last_signature = load(light)
            .ok()
            .map(|(config, theme)| theme_signature(&config, &theme, light));
        let mut last_error: Option<String> = None;
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let Ok(mut watcher) =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event {
                    if !matches!(event.kind, notify::EventKind::Access(_))
                        && event.paths.iter().any(|p| {
                            p.file_name().is_some_and(|s| s == "config.toml")
                                || p.components().any(|s| s.as_os_str() == "themes")
                        })
                    {
                        let _ = events.send(());
                    }
                }
            })
        else {
            return;
        };
        if watcher.watch(&path, RecursiveMode::Recursive).is_err() {
            return;
        }
        while rx.recv().await.is_some() {
            while tokio::time::timeout(std::time::Duration::from_millis(150), rx.recv())
                .await
                .is_ok()
            {}
            let light = crate::terminal::background_light();
            let result = tokio::task::spawn_blocking(move || load(light))
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Theme loader failed")));
            match result {
                Ok((config, theme)) => {
                    let signature = theme_signature(&config, &theme, light);
                    last_error = None;
                    if last_signature == Some(signature) {
                        continue;
                    }
                    last_signature = Some(signature);
                    if tx
                        .send(AppEvent::ConfigReloaded(Box::new(Ok((config, theme)))))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) => {
                    let diagnostic = error.to_string();
                    if last_error.as_deref() == Some(&diagnostic) {
                        continue;
                    }
                    last_error = Some(diagnostic);
                    if tx
                        .send(AppEvent::ConfigReloaded(Box::new(Err(error))))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
}

pub fn reload(tx: Sender<AppEvent>, mut c: Config, name: Option<String>, persist: bool) {
    tokio::spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            if let Some(name) = name {
                c.general.theme = name;
            } else if !persist {
                return load(crate::terminal::background_light());
            }
            let theme = Theme::resolve(&c, crate::terminal::background_light())?;
            if persist {
                c.save()?;
            }
            Ok((c, theme))
        })
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Theme loader failed")));
        let _ = tx.send(AppEvent::ConfigReloaded(Box::new(result))).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_config_changes_do_not_change_theme_signature() {
        let mut a = Config::default();
        a.general.theme = "gruvbox-dark".into();
        let ta = Theme::resolve(&a, Some(false)).unwrap();
        let sig = theme_signature(&a, &ta, Some(false));
        let mut b = a.clone();
        b.grid.columns = 7;
        b.ui.sidebar_channels = !b.ui.sidebar_channels;
        b.search.remember = !b.search.remember;
        let tb = Theme::resolve(&b, Some(false)).unwrap();
        assert_eq!(sig, theme_signature(&b, &tb, Some(false)));
    }

    #[test]
    fn resolved_theme_changes_change_signature() {
        let mut a = Config::default();
        a.general.theme = "gruvbox-dark".into();
        let ta = Theme::resolve(&a, Some(false)).unwrap();
        let sig = theme_signature(&a, &ta, Some(false));
        a.general.theme = "gruvbox-light".into();
        let tb = Theme::resolve(&a, Some(false)).unwrap();
        assert_ne!(sig, theme_signature(&a, &tb, Some(false)));
    }
}
