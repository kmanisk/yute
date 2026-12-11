//! Intel-only MPV environment and display-aware selection. Never changes the parent environment.
use anyhow::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const MODE: &str = "intel-vaapi";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeMode {
    Copy,
    DirectWithCopyFallback,
}

/// A connected internal panel provides a stronger signal than card numbering.
/// Ambiguous or absent panel ownership is not an automatic Intel selection.
fn panel_vendor(sys: &Path) -> Option<String> {
    let mut vendor: Option<String> = None;
    for entry in fs::read_dir(sys).ok()?.filter_map(|e| e.ok()) {
        let name = entry.file_name();
        let name = name.to_str()?;
        let Some((card, _)) = name.split_once("-eDP-") else {
            continue;
        };
        if fs::read_to_string(entry.path().join("status"))
            .ok()
            .as_deref()
            .map(str::trim)
            != Some("connected")
        {
            continue;
        }
        if fs::read_to_string(entry.path().join("enabled"))
            .ok()
            .as_deref()
            .map(str::trim)
            == Some("disabled")
        {
            continue;
        }
        let current = fs::read_to_string(sys.join(card).join("device/vendor"))
            .ok()?
            .trim()
            .to_owned();
        if vendor.as_ref().is_some_and(|v| v != &current) {
            return None;
        }
        vendor = Some(current);
    }
    vendor
}

fn mode_for_panel(vendor: Option<&str>) -> Option<DecodeMode> {
    match vendor {
        Some("0x8086") => Some(DecodeMode::DirectWithCopyFallback),
        Some("0x10de") => Some(DecodeMode::Copy),
        _ => None,
    }
}

pub struct PlaybackPlan {
    node: PathBuf,
    prime: String,
    icd: &'static str,
    mode: DecodeMode,
}

const MESA_EGL: &str = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";

impl PlaybackPlan {
    /// Resolve once per MPV launch; auto is opportunistic, explicit Intel is strict.
    /// Non-Wayland, non-Intel and ambiguous external-display-only setups retain MPV auto.
    pub fn resolve(hwdec: &str, user_profile: bool) -> Result<Option<Self>> {
        if user_profile || !matches!(hwdec, MODE | "auto") {
            return Ok(None);
        }
        let sys = Path::new("/sys/class/drm");
        let mode = if hwdec == MODE {
            DecodeMode::Copy
        } else {
            if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                return Ok(None);
            }
            let Some(mode) = mode_for_panel(panel_vendor(sys).as_deref()) else {
                return Ok(None);
            };
            mode
        };
        let plan = intel_render_node(sys, Path::new("/dev/dri")).and_then(|(node, prime)| {
            let icd = [
                "/usr/share/vulkan/icd.d/intel_icd.json",
                "/usr/share/vulkan/icd.d/intel_icd.x86_64.json",
            ]
            .into_iter()
            .find(|p| Path::new(p).is_file())?;
            Path::new(MESA_EGL).is_file().then_some(Self {
                node,
                prime,
                icd,
                mode,
            })
        });
        if hwdec == MODE && plan.is_none() {
            anyhow::bail!("Intel render node or Mesa manifests unavailable; choose auto-safe hardware decoding");
        }
        Ok(plan)
    }

    pub fn hwdec(&self) -> &'static str {
        match self.mode {
            DecodeMode::Copy => "vaapi-copy",
            DecodeMode::DirectWithCopyFallback => "vaapi,vaapi-copy",
        }
    }
}

fn intel_render_node(sys: &Path, dev: &Path) -> Option<(PathBuf, String)> {
    let mut entries = fs::read_dir(sys)
        .ok()?
        .filter_map(|e| e.ok())
        .collect::<Vec<_>>();
    entries.sort_by_key(|e| e.file_name());
    let mut selected = None;
    for entry in entries {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("renderD") {
            continue;
        }
        let device = entry.path().join("device");
        if fs::read_to_string(device.join("vendor"))
            .ok()
            .as_deref()
            .map(str::trim)
            != Some("0x8086")
        {
            continue;
        }
        let Ok(pci) = fs::canonicalize(&device) else {
            continue;
        };
        let Some(address) = pci.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let node = dev.join(name);
        if node.exists() {
            // Do not silently choose a wrong GPU when more than one Intel node exists.
            if selected.is_some() {
                return None;
            }
            selected = Some((node, format!("pci-{}", address.replace([':', '.'], "_"))));
        }
    }
    selected
}

impl PlaybackPlan {
    pub fn configure(&self, cmd: &mut Command) {
        for key in [
            "__NV_PRIME_RENDER_OFFLOAD",
            "__GLX_VENDOR_LIBRARY_NAME",
            "__VK_LAYER_NV_optimus",
            "VK_ICD_FILENAMES",
            "VK_ADD_DRIVER_FILES",
            "__EGL_VENDOR_LIBRARY_DIRS",
            "GBM_BACKEND",
            "MESA_LOADER_DRIVER_OVERRIDE",
        ] {
            cmd.env_remove(key);
        }
        cmd.env("VK_DRIVER_FILES", self.icd)
            .env("__EGL_VENDOR_LIBRARY_FILENAMES", MESA_EGL)
            .env("LIBVA_DRIVER_NAME", "iHD")
            .env("DRI_PRIME", &self.prime)
            .args([
                "--vo=gpu",
                "--gpu-api=opengl",
                "--gpu-context=wayland",
                "--hwdec-extra-frames=2",
                "--load-console=no",
                "--load-auto-profiles=no",
            ])
            .arg(format!("--hwdec={}", self.hwdec()))
            .arg(format!("--vaapi-device={}", self.node.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_policy_uses_connected_panel_not_card_index() {
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path();
        for (card, vendor) in [("card0", "0x8086"), ("card1", "0x10de")] {
            let d = sys.join(card).join("device");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("vendor"), vendor).unwrap();
            let panel = sys.join(format!("{card}-eDP-1"));
            fs::create_dir_all(&panel).unwrap();
            fs::write(
                panel.join("status"),
                if card == "card1" {
                    "connected"
                } else {
                    "disconnected"
                },
            )
            .unwrap();
        }
        assert_eq!(
            mode_for_panel(panel_vendor(sys).as_deref()),
            Some(DecodeMode::Copy)
        );
        fs::write(sys.join("card0-eDP-1/status"), "connected").unwrap();
        assert_eq!(mode_for_panel(panel_vendor(sys).as_deref()), None);
        fs::write(sys.join("card1-eDP-1/status"), "disconnected").unwrap();
        assert_eq!(
            mode_for_panel(panel_vendor(sys).as_deref()),
            Some(DecodeMode::DirectWithCopyFallback)
        );
        fs::write(sys.join("card0-eDP-1/enabled"), "disabled").unwrap();
        assert_eq!(mode_for_panel(panel_vendor(sys).as_deref()), None);
        fs::write(sys.join("card0-eDP-1/enabled"), "enabled").unwrap();
        fs::write(sys.join("card0-eDP-1/status"), "disconnected").unwrap();
        assert_eq!(mode_for_panel(panel_vendor(sys).as_deref()), None);
    }

    #[test]
    fn selects_intel_not_first_render_node() {
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().join("sys");
        let dev = tmp.path().join("dev");
        fs::create_dir_all(&dev).unwrap();
        for (name, vendor) in [("renderD128", "0x10de"), ("renderD129", "0x8086")] {
            let d = sys.join(name).join("device");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("vendor"), vendor).unwrap();
            fs::write(dev.join(name), "").unwrap();
        }
        assert_eq!(
            intel_render_node(&sys, &dev).unwrap().0,
            dev.join("renderD129")
        );
        let d = sys.join("renderD130/device");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("vendor"), "0x8086").unwrap();
        fs::write(dev.join("renderD130"), "").unwrap();
        assert!(intel_render_node(&sys, &dev).is_none());
    }
}
