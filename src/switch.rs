//! Mode switching: writes config files, enables services, rebuilds initramfs.

use crate::cache::{self, Cache};
use crate::ctx::{capture, systemd_unit_active, systemd_unit_exists, which, Ctx};
use crate::gpu::{VENDOR_AMD, VENDOR_INTEL};
use crate::mode::{Mode, SystemState};
use crate::templates::*;
use crate::{error, info, warn};

#[derive(Debug, Clone, Default)]
pub struct SwitchOptions {
    pub display_manager: Option<String>,
    pub force_comp: bool,
    pub coolbits: Option<u32>,
    pub rtd3: Option<u8>,
    pub use_nvidia_current: bool,
}

const NVIDIA_SLEEP_UNITS: &[&str] = &[
    "nvidia-suspend.service",
    "nvidia-hibernate.service",
    "nvidia-resume.service",
];

fn set_service(ctx: &Ctx, unit: &str, enable: bool) {
    if !systemd_unit_exists(unit) {
        info!("{unit} not installed, skipping");
        return;
    }
    let verb = if enable { "enable" } else { "disable" };
    if ctx.run("systemctl", &[verb, unit]) {
        println!("Successfully {verb}d {unit}");
    } else {
        error!("An error occurred while trying to {verb} {unit}");
    }
}

pub fn warn_conflicts() {
    if systemd_unit_active("supergfxd.service") {
        warn!(
            "supergfxd is running and manages the same GPU settings; it may override EnvyControl. \
             Consider: sudo systemctl disable --now supergfxd"
        );
    }
}

/// Integrated mode removes the dGPU: refuse when nothing else could drive the screen.
pub fn check_integrated_possible(st: &SystemState) -> Result<(), String> {
    if st.nvidia().is_none() {
        return Ok(()); // already integrated
    }
    match st.igpu() {
        Some(g) if g.driver.is_some() => Ok(()),
        _ => Err(
            "no active integrated GPU found (iGPU disabled, or MUX set to discrete): \
             integrated mode would leave you with a black screen. Enable the iGPU / hybrid \
             graphics in the firmware setup first."
                .into(),
        ),
    }
}

pub fn switch(ctx: &Ctx, st: &SystemState, mode: Mode, opts: &SwitchOptions) {
    if mode == Mode::Integrated {
        if let Err(e) = check_integrated_possible(st) {
            error!("{e}");
            std::process::exit(1);
        }
    }
    println!("Switching to {mode} mode");
    let bus = refresh_cache(ctx, st);

    match mode {
        Mode::Integrated => {
            set_service(ctx, "nvidia-persistenced.service", false);
            cleanup(ctx);
            ctx.write(BLACKLIST_PATH, &blacklist(), false);
            ctx.write(UDEV_INTEGRATED_PATH, UDEV_INTEGRATED, false);
        }
        Mode::Hybrid => {
            println!(
                "Enable PCI-Express Runtime D3 (RTD3) Power Management: {}",
                opts.rtd3.map_or("false".into(), |v| v.to_string())
            );
            cleanup(ctx);
            set_service(ctx, "nvidia-persistenced.service", true);
            for u in NVIDIA_SLEEP_UNITS {
                set_service(ctx, u, true);
            }
            ctx.write(
                MODESET_PATH,
                &modeset(opts.use_nvidia_current, opts.rtd3),
                false,
            );
            if opts.rtd3.is_some() {
                ctx.write(UDEV_PM_PATH, UDEV_PM, false);
            }
        }
        Mode::Nvidia => {
            println!("Enable ForceCompositionPipeline: {}", opts.force_comp);
            println!(
                "Enable Coolbits: {}",
                opts.coolbits.map_or("false".into(), |v| v.to_string())
            );
            let Some((bus_id, address)) = bus else {
                error!("Could not find the NVIDIA GPU and no cache is available");
                println!("Try switching to hybrid mode first!");
                std::process::exit(1);
            };
            set_service(ctx, "nvidia-persistenced.service", true);
            for u in NVIDIA_SLEEP_UNITS {
                set_service(ctx, u, true);
            }
            if systemd_unit_exists("nvidia-powerd.service") {
                set_service(ctx, "nvidia-powerd.service", true);
            }
            cleanup(ctx);

            let igpu = st.igpu();
            let igpu_driver = igpu.and_then(|g| match g.vendor {
                VENDOR_INTEL => Some("modesetting"),
                VENDOR_AMD => Some("amdgpu"),
                _ => None,
            });

            // --- X11 ---
            if let Some(drv) = igpu_driver {
                ctx.write(XORG_PATH, &xorg(&bus_id, drv), false);
            } else {
                info!("No iGPU detected, no xorg.conf needed");
            }
            ctx.write(MODESET_PATH, &modeset(opts.use_nvidia_current, None), false);
            if let Some(extra) = extra_xorg(opts.force_comp, opts.coolbits) {
                ctx.write(EXTRA_XORG_PATH, &extra, false);
            }

            // --- Wayland ---
            match address {
                Some(addr) => {
                    let igpu_addr = igpu.map(|g| g.address.as_str());
                    ctx.write(WAYLAND_UDEV_PATH, &wayland_udev(&addr, igpu_addr), false);
                    ctx.write(WAYLAND_ENV_PATH, &wayland_env(igpu_addr.is_some()), false);
                }
                None => warn!(
                    "The NVIDIA GPU address is unknown (old cache); Wayland primary-GPU config skipped. \
                     Switch to hybrid first, then to nvidia."
                ),
            }

            // --- display manager (X11 only) ---
            let dm = opts
                .display_manager
                .clone()
                .or_else(|| detect_display_manager(ctx));
            match dm.as_deref() {
                Some("sddm") => {
                    if let Some(cur) = ctx.read(SDDM_XSETUP_PATH) {
                        info!("Creating Xsetup backup");
                        ctx.write(&format!("{SDDM_XSETUP_PATH}.bak"), &cur, false);
                    }
                    ctx.write(
                        SDDM_XSETUP_PATH,
                        &xrandr_script(&xrandr_provider(igpu_driver)),
                        true,
                    );
                }
                Some("lightdm") => {
                    ctx.write(
                        LIGHTDM_SCRIPT_PATH,
                        &xrandr_script(&xrandr_provider(igpu_driver)),
                        true,
                    );
                    ctx.write(LIGHTDM_CONFIG_PATH, LIGHTDM_CONFIG, false);
                }
                _ => {}
            }
        }
    }

    rebuild_initramfs(ctx);
    println!("Operation completed successfully");
    println!("Please reboot your computer for changes to take effect!");
}

/// Refresh the cache whenever the dGPU is visible and return
/// `(xorg_bus_id, Option<pci_address>)` from live detection or the cache.
fn refresh_cache(ctx: &Ctx, st: &SystemState) -> Option<(String, Option<String>)> {
    if let Some(nv) = st.nvidia() {
        let bus = nv.xorg_bus_id()?;
        info!("Found NVIDIA GPU at {}", nv.address);
        let c = Cache {
            nvidia_gpu_pci_bus: bus.clone(),
            nvidia_gpu_pci_address: Some(nv.address.clone()),
        };
        if cache::read(ctx).as_ref() != Some(&c) {
            cache::write(ctx, &c);
        }
        return Some((bus, Some(nv.address.clone())));
    }
    cache::read(ctx).map(|c| {
        info!("Using cached NVIDIA bus ID {}", c.nvidia_gpu_pci_bus);
        (c.nvidia_gpu_pci_bus, c.nvidia_gpu_pci_address)
    })
}

pub fn create_cache(ctx: &Ctx, st: &SystemState) -> Result<(), String> {
    let nv = st
        .nvidia()
        .ok_or("--cache-create requires the NVIDIA GPU to be visible (hybrid or nvidia mode)")?;
    cache::write(
        ctx,
        &Cache {
            nvidia_gpu_pci_bus: nv.xorg_bus_id().ok_or("invalid PCI address")?,
            nvidia_gpu_pci_address: Some(nv.address.clone()),
        },
    );
    Ok(())
}

pub fn cleanup(ctx: &Ctx) {
    for f in MANAGED_FILES {
        match ctx.read(f) {
            Some(c) if !c.contains(GENERATED_MARKER) => {
                info!("Keeping {f}: not generated by EnvyControl");
            }
            _ => {
                ctx.remove(f);
            }
        }
    }
    let backup = format!("{SDDM_XSETUP_PATH}.bak");
    if let Some(content) = ctx.read(&backup) {
        info!("Restoring Xsetup backup");
        ctx.write(SDDM_XSETUP_PATH, &content, true);
        ctx.remove(&backup);
    }
}

pub fn reset_sddm(ctx: &Ctx) {
    ctx.write(SDDM_XSETUP_PATH, SDDM_XSETUP_DEFAULT, true);
}

fn detect_display_manager(ctx: &Ctx) -> Option<String> {
    let Some(unit) = ctx.read("/etc/systemd/system/display-manager.service") else {
        warn!("Display Manager detection is not available");
        return None;
    };
    let exec = unit
        .lines()
        .find_map(|l| l.trim().strip_prefix("ExecStart="))?;
    let bin = exec.split_whitespace().next()?;
    let dm = bin.rsplit('/').next()?.to_string();
    info!("Found {dm} Display Manager");
    Some(dm)
}

fn xrandr_provider(igpu_driver: Option<&str>) -> String {
    if igpu_driver != Some("amdgpu") {
        return "modesetting".into();
    }
    // Only resolvable from inside an X session.
    capture("xrandr", &["--listproviders"])
        .and_then(|out| {
            out.lines().find_map(|l| {
                let name = l.split("name:").nth(1)?.trim();
                (name.contains("AMD") || name.contains("ATI")).then(|| name.to_string())
            })
        })
        .unwrap_or_else(|| {
            warn!("Could not find the AMD iGPU in 'xrandr' output, using 'modesetting'");
            "modesetting".into()
        })
}

fn initramfs_command(ctx: &Ctx) -> Option<Vec<&'static str>> {
    let e = |p: &str| ctx.exists(p);
    if e("/ostree") || e("/sysroot/ostree") {
        Some(vec!["rpm-ostree", "initramfs", "--enable", "--arg=--force"])
    } else if e("/etc/debian_version") {
        Some(vec!["update-initramfs", "-u", "-k", "all"])
    } else if e("/etc/redhat-release") || e("/usr/bin/zypper") {
        Some(vec!["dracut", "--force", "--regenerate-all"])
    } else if e("/usr/lib/endeavouros-release") && e("/usr/bin/dracut") {
        Some(vec!["dracut-rebuild"])
    } else if e("/etc/altlinux-release") {
        Some(vec!["make-initrd"])
    } else if e("/etc/arch-release") {
        Some(vec!["mkinitcpio", "-P"])
    } else {
        None
    }
}

pub fn rebuild_initramfs(ctx: &Ctx) {
    let Some(cmd) = initramfs_command(ctx) else {
        warn!("Unknown distribution: rebuild your initramfs manually");
        return;
    };
    let mut full: Vec<&str> = Vec::new();
    if which("systemd-inhibit").is_some() {
        full.extend([
            "systemd-inhibit",
            "--who=envycontrol",
            "--why=Rebuilding initramfs",
            "--",
        ]);
    }
    full.extend(cmd);
    println!("Rebuilding the initramfs...");
    if ctx.run(full[0], &full[1..]) {
        println!("Successfully rebuilt the initramfs!");
    } else {
        error!("An error occurred while rebuilding the initramfs");
    }
}
