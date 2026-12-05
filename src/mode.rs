//! Graphics mode detection.
//!
//! EnvyControl 3.x only looked at which of its own files existed, so on
//! Wayland (where `xorg.conf` is ignored) or on machines configured by
//! something else it always answered `hybrid`. Detection now looks at the
//! hardware state in sysfs first and the config files second.

use crate::ctx::Ctx;
use crate::gpu::{self, DrmCard, Gpu};
use crate::session::{Compositor, Session, SessionType};
use crate::templates::*;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    Integrated,
    Hybrid,
    Nvidia,
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Integrated => "integrated",
            Self::Hybrid => "hybrid",
            Self::Nvidia => "nvidia",
        })
    }
}

impl FromStr for Mode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "integrated" => Ok(Self::Integrated),
            "hybrid" => Ok(Self::Hybrid),
            "nvidia" => Ok(Self::Nvidia),
            _ => Err(format!("unknown mode '{s}'")),
        }
    }
}

/// Mode the EnvyControl config files ask for (takes effect after reboot).
pub fn configured_mode(ctx: &Ctx) -> Mode {
    if ctx.exists(BLACKLIST_PATH)
        && (ctx.exists(UDEV_INTEGRATED_PATH) || ctx.exists(LEGACY_UDEV_INTEGRATED_PATH))
    {
        Mode::Integrated
    } else if (ctx.exists(MODESET_PATH) || generated(ctx, LEGACY_MODESET_PATH))
        && (generated(ctx, XORG_PATH) || ctx.exists(WAYLAND_UDEV_PATH))
    {
        Mode::Nvidia
    } else {
        Mode::Hybrid
    }
}

pub fn has_envycontrol_config(ctx: &Ctx) -> bool {
    MANAGED_FILES.iter().any(|f| generated(ctx, f))
}

fn generated(ctx: &Ctx, path: &str) -> bool {
    ctx.read(path).is_some_and(|c| c.contains(GENERATED_MARKER))
}

#[derive(Debug, Clone)]
pub struct Detection {
    pub mode: Mode,
    pub reason: String,
}

pub struct SystemState {
    pub gpus: Vec<Gpu>,
    pub cards: Vec<DrmCard>,
    pub session: Session,
}

impl SystemState {
    pub fn probe(ctx: &Ctx) -> Self {
        Self {
            gpus: gpu::list_gpus(ctx),
            cards: gpu::list_drm_cards(ctx),
            session: crate::session::detect(),
        }
    }
    pub fn nvidia(&self) -> Option<&Gpu> {
        gpu::nvidia_gpu(&self.gpus)
    }
    pub fn igpu(&self) -> Option<&Gpu> {
        gpu::integrated_gpu(&self.gpus)
    }
}

/// Mode the machine is actually running in right now.
pub fn effective_mode(ctx: &Ctx, st: &SystemState) -> Detection {
    let det = |mode, reason: &str| Detection {
        mode,
        reason: reason.to_string(),
    };
    let configured = configured_mode(ctx);

    let Some(nv) = st.nvidia() else {
        return det(
            Mode::Integrated,
            "no NVIDIA GPU on the PCI bus (removed or powered off)",
        );
    };
    let nv_driver = nv.driver.as_deref();
    let nv_bound = matches!(nv_driver, Some("nvidia") | Some("nvidia-current"));

    if !nv_bound && configured == Mode::Integrated {
        return det(
            Mode::Integrated,
            "NVIDIA GPU present but its driver is blacklisted",
        );
    }

    // An iGPU that is absent or has no driver cannot drive anything.
    let igpu_active = st.igpu().is_some_and(|g| g.driver.is_some());
    if !igpu_active {
        return det(
            Mode::Nvidia,
            "the NVIDIA GPU is the only active GPU (hardware MUX in discrete mode, or panel wired to the dGPU)",
        );
    }

    let nv_card = gpu::card_for(&st.cards, nv);
    if nv_card.is_some_and(|c| c.drives_internal_panel()) {
        return det(
            Mode::Nvidia,
            "the internal panel is connected to the NVIDIA GPU (MUX in discrete mode)",
        );
    }

    if !nv_bound {
        return det(
            Mode::Hybrid,
            "NVIDIA GPU present without the proprietary driver",
        );
    }

    match st.session.kind {
        SessionType::Wayland => {
            if let Some(card) = nv_card {
                if gpu::card_has_udev_tag(ctx, card, "mutter-device-preferred-primary")
                    && st.session.compositor() == Compositor::Mutter
                {
                    return det(
                        Mode::Nvidia,
                        "Wayland: mutter uses the NVIDIA GPU as primary GPU",
                    );
                }
            }
            if ctx.exists(WAYLAND_ENV_PATH)
                && ctx.path(DGPU_SYMLINK).exists()
                && matches!(
                    st.session.compositor(),
                    Compositor::KWin | Compositor::Wlroots | Compositor::Hyprland
                )
            {
                return det(
                    Mode::Nvidia,
                    "Wayland: compositor is pointed at the NVIDIA GPU first",
                );
            }
            det(
                Mode::Hybrid,
                "Wayland: the compositor renders on the iGPU, NVIDIA available for offload",
            )
        }
        SessionType::X11 if generated(ctx, XORG_PATH) && configured == Mode::Nvidia => det(
            Mode::Nvidia,
            "X11: xorg.conf makes the NVIDIA GPU the primary screen",
        ),
        SessionType::X11 => det(Mode::Hybrid, "X11: PRIME render offload"),
        _ => {
            // No graphical session to inspect: trust the config files.
            if configured == Mode::Nvidia {
                det(Mode::Nvidia, "no graphical session; Nvidia mode configured")
            } else {
                det(Mode::Hybrid, "no graphical session; both GPUs active")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    struct Fake {
        _dir: tempfile::TempDir,
        ctx: Ctx,
    }

    fn fake() -> Fake {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Ctx {
            root: dir.path().join("root"),
            sys: dir.path().join("sys"),
            run: dir.path().join("run"),
            dry_run: false,
        };
        fs::create_dir_all(ctx.sys.join("bus/pci/devices")).unwrap();
        fs::create_dir_all(ctx.sys.join("class/drm")).unwrap();
        fs::create_dir_all(ctx.sys.join("bus/pci/drivers")).unwrap();
        Fake { _dir: dir, ctx }
    }

    fn w(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    impl Fake {
        fn gpu(
            &self,
            addr: &str,
            vendor: &str,
            driver: Option<&str>,
            card: u32,
            outputs: &[(&str, bool)],
        ) {
            let d = self.ctx.sys.join("bus/pci/devices").join(addr);
            w(&d.join("class"), "0x030000\n");
            w(&d.join("vendor"), &format!("{vendor}\n"));
            w(&d.join("device"), "0x1234\n");
            if let Some(drv) = driver {
                let dd = self.ctx.sys.join("bus/pci/drivers").join(drv);
                fs::create_dir_all(&dd).unwrap();
                symlink(&dd, d.join("driver")).unwrap();
            }
            let drm = self.ctx.sys.join("class/drm");
            let c = drm.join(format!("card{card}"));
            fs::create_dir_all(&c).unwrap();
            symlink(&d, c.join("device")).unwrap();
            for (name, connected) in outputs {
                let st = if *connected {
                    "connected"
                } else {
                    "disconnected"
                };
                w(&drm.join(format!("card{card}-{name}")).join("status"), st);
            }
        }
        fn state(&self, kind: SessionType, desktop: &str) -> SystemState {
            SystemState {
                gpus: gpu::list_gpus(&self.ctx),
                cards: gpu::list_drm_cards(&self.ctx),
                session: Session {
                    kind,
                    desktop: Some(desktop.into()),
                },
            }
        }
        fn mode(&self, kind: SessionType, desktop: &str) -> Mode {
            effective_mode(&self.ctx, &self.state(kind, desktop)).mode
        }
    }

    fn optimus() -> Fake {
        let f = fake();
        f.gpu(
            "0000:00:02.0",
            "0x8086",
            Some("i915"),
            0,
            &[("eDP-1", true)],
        );
        f.gpu(
            "0000:01:00.0",
            "0x10de",
            Some("nvidia"),
            1,
            &[("HDMI-A-1", false)],
        );
        f
    }

    #[test]
    fn hybrid_on_wayland_by_default() {
        let f = optimus();
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Hybrid);
    }

    #[test]
    fn nvidia_on_wayland_with_mutter_tag() {
        let f = optimus();
        w(
            &f.ctx.run.join("udev/data/c226:1"),
            "E:ID_PATH=pci-0000:01:00.0\nG:mutter-device-preferred-primary\n",
        );
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Nvidia);
        // the tag means nothing to KWin
        assert_eq!(f.mode(SessionType::Wayland, "KDE"), Mode::Hybrid);
    }

    #[test]
    fn nvidia_on_kwin_with_env_and_symlink() {
        let f = optimus();
        w(&f.ctx.path(WAYLAND_ENV_PATH), "x");
        w(&f.ctx.path(DGPU_SYMLINK), "");
        assert_eq!(f.mode(SessionType::Wayland, "KDE"), Mode::Nvidia);
    }

    #[test]
    fn dgpu_only_machine_is_nvidia() {
        let f = fake();
        f.gpu(
            "0000:01:00.0",
            "0x10de",
            Some("nvidia"),
            1,
            &[("eDP-1", true)],
        );
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Nvidia);
    }

    #[test]
    fn mux_discrete_panel_on_dgpu_is_nvidia() {
        let f = fake();
        f.gpu(
            "0000:00:02.0",
            "0x8086",
            Some("i915"),
            0,
            &[("eDP-1", false)],
        );
        f.gpu(
            "0000:01:00.0",
            "0x10de",
            Some("nvidia"),
            1,
            &[("eDP-1", true)],
        );
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Nvidia);
    }

    #[test]
    fn integrated_when_dgpu_removed() {
        let f = fake();
        f.gpu(
            "0000:00:02.0",
            "0x8086",
            Some("i915"),
            0,
            &[("eDP-1", true)],
        );
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Integrated);
    }

    #[test]
    fn integrated_when_driver_blacklisted() {
        let f = fake();
        f.gpu(
            "0000:00:02.0",
            "0x8086",
            Some("i915"),
            0,
            &[("eDP-1", true)],
        );
        f.gpu("0000:01:00.0", "0x10de", None, 1, &[]);
        w(&f.ctx.path(BLACKLIST_PATH), &blacklist());
        w(&f.ctx.path(UDEV_INTEGRATED_PATH), UDEV_INTEGRATED);
        assert_eq!(f.mode(SessionType::Wayland, "GNOME"), Mode::Integrated);
    }

    #[test]
    fn x11_nvidia_via_xorg_conf() {
        let f = optimus();
        assert_eq!(f.mode(SessionType::X11, "KDE"), Mode::Hybrid);
        w(&f.ctx.path(XORG_PATH), &xorg("PCI:1:0:0", "modesetting"));
        w(&f.ctx.path(MODESET_PATH), &modeset(false, None));
        assert_eq!(configured_mode(&f.ctx), Mode::Nvidia);
        assert_eq!(f.mode(SessionType::X11, "KDE"), Mode::Nvidia);
    }

    #[test]
    fn distro_modprobe_file_is_not_ours() {
        let f = optimus();
        w(
            &f.ctx.path(LEGACY_MODESET_PATH),
            "options nvidia-drm modeset=1\n",
        );
        w(
            &f.ctx.path("/etc/X11/xorg.conf"),
            "Section \"Device\"\nEndSection\n",
        );
        assert_eq!(configured_mode(&f.ctx), Mode::Hybrid);
        assert!(!has_envycontrol_config(&f.ctx));
    }

    #[test]
    fn integrated_refused_without_igpu() {
        let f = fake();
        f.gpu(
            "0000:01:00.0",
            "0x10de",
            Some("nvidia"),
            1,
            &[("eDP-1", true)],
        );
        let st = f.state(SessionType::Wayland, "GNOME");
        assert!(crate::switch::check_integrated_possible(&st).is_err());
        let st = optimus().state(SessionType::Wayland, "GNOME");
        assert!(crate::switch::check_integrated_possible(&st).is_ok());
    }

    #[test]
    fn cleanup_keeps_foreign_files() {
        let f = optimus();
        w(
            &f.ctx.path(LEGACY_MODESET_PATH),
            "install nvidia modprobe -i nvidia\n",
        );
        w(&f.ctx.path(BLACKLIST_PATH), &blacklist());
        crate::switch::cleanup(&f.ctx);
        assert!(f.ctx.exists(LEGACY_MODESET_PATH));
        assert!(!f.ctx.exists(BLACKLIST_PATH));
    }
}
