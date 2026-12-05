//! Cache of the Nvidia PCI bus ID, so that integrated -> nvidia works even
//! though the dGPU is removed from the PCI bus in integrated mode.

use crate::ctx::Ctx;
use crate::templates::CACHE_FILE_PATH;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cache {
    /// X.org format, e.g. `PCI:1:0:0` (kept for compatibility with 3.x).
    pub nvidia_gpu_pci_bus: String,
    /// Full sysfs address, e.g. `0000:01:00.0` (new in 4.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nvidia_gpu_pci_address: Option<String>,
}

pub fn read(ctx: &Ctx) -> Option<Cache> {
    let raw = ctx.read(CACHE_FILE_PATH)?;
    match serde_json::from_str(&raw) {
        Ok(c) => Some(c),
        Err(e) => {
            crate::warn!("Ignoring invalid cache {CACHE_FILE_PATH}: {e}");
            None
        }
    }
}

pub fn write(ctx: &Ctx, cache: &Cache) {
    let json = serde_json::to_string_pretty(cache).expect("cache serializes");
    ctx.write(CACHE_FILE_PATH, &(json + "\n"), false);
}

pub fn delete(ctx: &Ctx) {
    ctx.remove(CACHE_FILE_PATH);
    if !ctx.dry_run {
        if let Some(dir) = ctx.path(CACHE_FILE_PATH).parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

pub fn show(ctx: &Ctx) -> String {
    ctx.read(CACHE_FILE_PATH)
        .unwrap_or_else(|| format!("ERROR: Could not read {CACHE_FILE_PATH}"))
}
