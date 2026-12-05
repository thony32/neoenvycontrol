//! Runtime performance tweaks (no reboot needed, not persistent).

use crate::ctx::{capture, systemd_unit_active, systemd_unit_exists, which, Ctx};
use crate::mode::SystemState;
use crate::{error, warn};

/// Unlock performance: keep the dGPU awake, performance power profile,
/// start nvidia-powerd (Dynamic Boost) when available.
pub fn boost(ctx: &Ctx, st: &SystemState, on: bool) {
    let label = if on { "performance" } else { "balanced" };
    println!("Applying {label} profile");

    match st.nvidia() {
        Some(nv) => {
            let v = if on { "on" } else { "auto" };
            if ctx.write_sysfs(&nv.sysfs.join("power/control"), v) {
                println!("NVIDIA runtime power management: {v}");
            }
        }
        None => warn!("No NVIDIA GPU visible (integrated mode?)"),
    }

    if which("powerprofilesctl").is_some() {
        if ctx.run("powerprofilesctl", &["set", label]) {
            println!("Power profile: {label}");
        } else {
            error!("powerprofilesctl failed (is power-profiles-daemon or tuned-ppd running?)");
        }
    } else if which("tuned-adm").is_some() {
        let profile = if on {
            "throughput-performance"
        } else {
            "balanced"
        };
        if ctx.run("tuned-adm", &["profile", profile]) {
            println!("tuned profile: {profile}");
        }
    } else {
        warn!("Neither powerprofilesctl nor tuned-adm found; CPU power profile unchanged");
    }

    if on
        && systemd_unit_exists("nvidia-powerd.service")
        && !systemd_unit_active("nvidia-powerd.service")
        && ctx.run("systemctl", &["start", "nvidia-powerd.service"])
    {
        println!("Started nvidia-powerd (Dynamic Boost)");
    }
    println!("Done (runtime only: re-run after reboot or use your power-profile tool to persist)");
}

pub struct GpuStats {
    pub name: String,
    pub pstate: String,
    pub power_draw: String,
    pub power_limit: String,
    pub clock: String,
    pub clock_max: String,
}

pub fn nvidia_smi() -> Option<GpuStats> {
    let out = capture(
        "nvidia-smi",
        &[
            "--query-gpu=name,pstate,power.draw,power.limit,clocks.gr,clocks.max.gr",
            "--format=csv,noheader",
        ],
    )?;
    let f: Vec<String> = out
        .lines()
        .next()?
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    (f.len() == 6).then(|| GpuStats {
        name: f[0].clone(),
        pstate: f[1].clone(),
        power_draw: f[2].clone(),
        power_limit: f[3].clone(),
        clock: f[4].clone(),
        clock_max: f[5].clone(),
    })
}

pub fn power_profile() -> Option<String> {
    capture("powerprofilesctl", &["get"]).map(|s| s.trim().to_string())
}
