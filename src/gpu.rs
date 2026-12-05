//! GPU discovery straight from sysfs (no dependency on `lspci`).

use crate::ctx::Ctx;
use std::fs;
use std::path::{Path, PathBuf};

pub const VENDOR_NVIDIA: u32 = 0x10de;
pub const VENDOR_INTEL: u32 = 0x8086;
pub const VENDOR_AMD: u32 = 0x1002;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    /// Full PCI address, e.g. `0000:01:00.0`.
    pub address: String,
    pub vendor: u32,
    pub device: u32,
    pub class: u32,
    /// Bound kernel driver (`nvidia`, `i915`, `amdgpu`, `nouveau`...).
    pub driver: Option<String>,
    pub boot_vga: bool,
    /// `active`, `suspended`, ...
    pub runtime_status: Option<String>,
    /// `auto` or `on`.
    pub power_control: Option<String>,
    pub sysfs: PathBuf,
}

impl Gpu {
    pub fn is_nvidia(&self) -> bool {
        self.vendor == VENDOR_NVIDIA
    }
    pub fn is_integrated_candidate(&self) -> bool {
        matches!(self.vendor, VENDOR_INTEL | VENDOR_AMD)
    }
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor {
            VENDOR_NVIDIA => "NVIDIA",
            VENDOR_INTEL => "Intel",
            VENDOR_AMD => "AMD",
            _ => "Unknown",
        }
    }
    /// X.org `BusID` format: `PCI:bus:device:function` in decimal.
    pub fn xorg_bus_id(&self) -> Option<String> {
        xorg_bus_id(&self.address)
    }
}

pub fn xorg_bus_id(address: &str) -> Option<String> {
    // [domain:]bus:device.function, all hexadecimal
    let parts: Vec<&str> = address.split(':').collect();
    let (bus, devfn) = match parts.as_slice() {
        [_, bus, devfn] | [bus, devfn] => (*bus, *devfn),
        _ => return None,
    };
    let (dev, func) = devfn.split_once('.')?;
    let h = |s: &str| u32::from_str_radix(s, 16).ok();
    Some(format!("PCI:{}:{}:{}", h(bus)?, h(dev)?, h(func)?))
}

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn read_hex(p: &Path) -> Option<u32> {
    let s = read_trim(p)?;
    u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

fn link_name(p: &Path) -> Option<String> {
    fs::read_link(p)
        .ok()
        .and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()))
}

/// All display controllers (PCI class 0x03xxxx), sorted by address.
pub fn list_gpus(ctx: &Ctx) -> Vec<Gpu> {
    let dir = ctx.sys.join("bus/pci/devices");
    let Ok(entries) = fs::read_dir(&dir) else {
        return vec![];
    };
    let mut gpus: Vec<Gpu> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let class = read_hex(&p.join("class"))?;
            if class >> 16 != 0x03 {
                return None;
            }
            Some(Gpu {
                address: e.file_name().to_string_lossy().into_owned(),
                vendor: read_hex(&p.join("vendor"))?,
                device: read_hex(&p.join("device")).unwrap_or(0),
                class,
                driver: link_name(&p.join("driver")),
                boot_vga: read_trim(&p.join("boot_vga")).as_deref() == Some("1"),
                runtime_status: read_trim(&p.join("power/runtime_status")),
                power_control: read_trim(&p.join("power/control")),
                sysfs: p,
            })
        })
        .collect();
    gpus.sort_by(|a, b| a.address.cmp(&b.address));
    gpus
}

pub fn nvidia_gpu(gpus: &[Gpu]) -> Option<&Gpu> {
    gpus.iter().find(|g| g.is_nvidia())
}

pub fn integrated_gpu(gpus: &[Gpu]) -> Option<&Gpu> {
    // prefer the boot VGA device, then any Intel/AMD display controller
    gpus.iter()
        .filter(|g| g.is_integrated_candidate())
        .max_by_key(|g| g.boot_vga)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    /// e.g. `eDP-1`
    pub name: String,
    pub connected: bool,
}

impl Connector {
    pub fn is_internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"]
            .iter()
            .any(|p| self.name.starts_with(p))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrmCard {
    /// e.g. `card1`
    pub name: String,
    /// PCI address of the parent device.
    pub pci: Option<String>,
    pub connectors: Vec<Connector>,
}

impl DrmCard {
    pub fn minor(&self) -> Option<u32> {
        self.name.strip_prefix("card")?.parse().ok()
    }
    pub fn drives_internal_panel(&self) -> bool {
        self.connectors
            .iter()
            .any(|c| c.connected && c.is_internal())
    }
}

pub fn list_drm_cards(ctx: &Ctx) -> Vec<DrmCard> {
    let dir = ctx.sys.join("class/drm");
    let Ok(entries) = fs::read_dir(&dir) else {
        return vec![];
    };
    let names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let mut cards: Vec<DrmCard> = names
        .iter()
        .filter(|n| n.starts_with("card") && !n.contains('-'))
        .map(|card| {
            let prefix = format!("{card}-");
            let mut connectors: Vec<Connector> = names
                .iter()
                .filter_map(|n| n.strip_prefix(&prefix).map(|c| (n, c)))
                .map(|(full, c)| Connector {
                    name: c.to_string(),
                    connected: read_trim(&dir.join(full).join("status")).as_deref()
                        == Some("connected"),
                })
                .collect();
            connectors.sort_by(|a, b| a.name.cmp(&b.name));
            DrmCard {
                name: card.clone(),
                pci: link_name(&dir.join(card).join("device")),
                connectors,
            }
        })
        .collect();
    cards.sort_by(|a, b| a.name.cmp(&b.name));
    cards
}

pub fn card_for<'a>(cards: &'a [DrmCard], gpu: &Gpu) -> Option<&'a DrmCard> {
    cards
        .iter()
        .find(|c| c.pci.as_deref() == Some(gpu.address.as_str()))
}

/// Does the udev database say this DRM card carries `tag`?
pub fn card_has_udev_tag(ctx: &Ctx, card: &DrmCard, tag: &str) -> bool {
    let Some(minor) = card.minor() else {
        return false;
    };
    let Some(db) = read_trim(&ctx.run.join(format!("udev/data/c226:{minor}"))) else {
        return false;
    };
    db.lines()
        .any(|l| (l.starts_with("G:") || l.starts_with("Q:")) && &l[2..] == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_id_conversion() {
        assert_eq!(xorg_bus_id("0000:01:00.0").unwrap(), "PCI:1:0:0");
        assert_eq!(xorg_bus_id("0000:0a:1f.7").unwrap(), "PCI:10:31:7");
        assert_eq!(xorg_bus_id("01:00.0").unwrap(), "PCI:1:0:0");
        assert!(xorg_bus_id("garbage").is_none());
    }
}
