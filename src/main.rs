mod cache;
mod ctx;
mod gpu;
mod mode;
mod perf;
mod session;
mod switch;
mod templates;

use clap::{ArgGroup, CommandFactory, Parser};
use ctx::Ctx;
use mode::{Mode, SystemState};

#[derive(Parser, Debug)]
#[command(
    name = "envycontrol",
    version,
    about = "Easy GPU switching for Nvidia Optimus laptops (X11 and Wayland)",
    group(ArgGroup::new("action").args([
        "query", "status", "switch", "reset", "reset_sddm",
        "cache_create", "cache_delete", "cache_query", "boost", "boost_off",
    ]))
)]
struct Cli {
    /// Query the current graphics mode
    #[arg(short, long)]
    query: bool,

    /// Show a detailed report: GPUs, session, configured vs effective mode
    #[arg(long)]
    status: bool,

    /// Switch the graphics mode
    #[arg(short, long, value_name = "MODE")]
    switch: Option<Mode>,

    /// Manually specify your Display Manager for Nvidia mode
    #[arg(long, value_name = "DISPLAY_MANAGER", value_parser = ["gdm", "gdm3", "sddm", "lightdm"])]
    dm: Option<String>,

    /// Enable ForceCompositionPipeline on Nvidia mode (X11)
    #[arg(long)]
    force_comp: bool,

    /// Enable Coolbits on Nvidia mode (X11). Default if specified: 28
    #[arg(long, value_name = "VALUE", num_args = 0..=1, default_missing_value = "28")]
    coolbits: Option<u32>,

    /// Setup PCI-Express Runtime D3 (RTD3) Power Management on Hybrid mode. Default if specified: 2
    #[arg(long, value_name = "VALUE", num_args = 0..=1, default_missing_value = "2",
          value_parser = clap::value_parser!(u8).range(0..=3))]
    rtd3: Option<u8>,

    /// Use nvidia-current instead of nvidia for kernel modules
    #[arg(long)]
    use_nvidia_current: bool,

    /// Restore default Xsetup file
    #[arg(long)]
    reset_sddm: bool,

    /// Revert changes made by EnvyControl
    #[arg(long)]
    reset: bool,

    /// Create the cache used by EnvyControl (needs the NVIDIA GPU visible)
    #[arg(long)]
    cache_create: bool,

    /// Delete the cache created by EnvyControl
    #[arg(long)]
    cache_delete: bool,

    /// Show the cache created by EnvyControl
    #[arg(long)]
    cache_query: bool,

    /// Unlock performance now: keep the dGPU awake, performance power profile, nvidia-powerd
    #[arg(long)]
    boost: bool,

    /// Undo --boost: dGPU runtime PM back to auto, balanced power profile
    #[arg(long)]
    boost_off: bool,

    /// Print what would be done without changing anything
    #[arg(long)]
    dry_run: bool,

    /// Enable verbose mode
    #[arg(long)]
    verbose: bool,
}

fn require_root(ctx: &Ctx) {
    if !ctx.dry_run && !ctx::is_root() {
        error!("This operation requires root privileges");
        std::process::exit(1);
    }
}

fn print_status(ctx: &Ctx, st: &SystemState) {
    let det = mode::effective_mode(ctx, st);
    let configured = mode::configured_mode(ctx);
    println!("Effective mode : {}", det.mode);
    println!("  reason       : {}", det.reason);
    if mode::has_envycontrol_config(ctx) {
        println!("Configured mode: {configured}");
    } else {
        println!("Configured mode: none (no EnvyControl config files)");
    }
    if mode::has_envycontrol_config(ctx) && configured != det.mode {
        println!("  note         : differs from the effective mode (reboot pending, or configured by another tool)");
    }
    println!(
        "Session        : {} ({})",
        st.session.kind,
        st.session.desktop.as_deref().unwrap_or("unknown desktop")
    );
    println!("GPUs:");
    if st.gpus.is_empty() {
        println!("  (none found in sysfs)");
    }
    for g in &st.gpus {
        let card = gpu::card_for(&st.cards, g);
        let outputs: Vec<String> = card
            .map(|c| {
                c.connectors
                    .iter()
                    .filter(|o| o.connected)
                    .map(|o| o.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        println!(
            "  {} {:<6} [{:04x}:{:04x}] driver={} boot_vga={} pm={}/{} card={} outputs=[{}]",
            g.address,
            g.vendor_name(),
            g.vendor,
            g.device,
            g.driver.as_deref().unwrap_or("none"),
            g.boot_vga,
            g.runtime_status.as_deref().unwrap_or("?"),
            g.power_control.as_deref().unwrap_or("?"),
            card.map_or("-", |c| c.name.as_str()),
            outputs.join(", "),
        );
    }
    if let Some(s) = perf::nvidia_smi() {
        println!(
            "NVIDIA         : {} {} {} / {} limit, {} / {} max",
            s.name, s.pstate, s.power_draw, s.power_limit, s.clock, s.clock_max
        );
    }
    if let Some(p) = perf::power_profile() {
        println!("Power profile  : {p}");
    }
    if ctx::systemd_unit_active("supergfxd.service") {
        println!("Conflict       : supergfxd is active and also manages GPU modes");
    }
}

extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
}

fn main() {
    // Behave like a normal CLI when piped into `head` (no broken-pipe panic).
    // SAFETY: restoring SIGPIPE (13) to SIG_DFL (0) before any other thread exists.
    unsafe {
        signal(13, 0);
    }
    if std::env::args().len() == 1 {
        let _ = Cli::command().print_help();
        std::process::exit(1);
    }
    let cli = Cli::parse();
    ctx::set_verbose(cli.verbose);
    let ctx = Ctx::from_env(cli.dry_run);

    if cli.cache_query {
        println!("{}", cache::show(&ctx));
        return;
    }
    if cli.cache_delete {
        require_root(&ctx);
        cache::delete(&ctx);
        return;
    }

    let st = SystemState::probe(&ctx);

    if cli.query {
        println!("{}", mode::effective_mode(&ctx, &st).mode);
    } else if cli.status {
        print_status(&ctx, &st);
    } else if cli.cache_create {
        require_root(&ctx);
        if let Err(e) = switch::create_cache(&ctx, &st) {
            error!("{e}");
            std::process::exit(1);
        }
    } else if let Some(m) = cli.switch {
        require_root(&ctx);
        switch::warn_conflicts();
        let opts = switch::SwitchOptions {
            display_manager: cli.dm,
            force_comp: cli.force_comp,
            coolbits: cli.coolbits,
            rtd3: cli.rtd3,
            use_nvidia_current: cli.use_nvidia_current,
        };
        switch::switch(&ctx, &st, m, &opts);
    } else if cli.reset_sddm {
        require_root(&ctx);
        switch::reset_sddm(&ctx);
        println!("Operation completed successfully");
    } else if cli.reset {
        require_root(&ctx);
        switch::cleanup(&ctx);
        cache::delete(&ctx);
        switch::rebuild_initramfs(&ctx);
        println!("Operation completed successfully");
    } else if cli.boost || cli.boost_off {
        require_root(&ctx);
        perf::boost(&ctx, &st, cli.boost);
    } else {
        let _ = Cli::command().print_help();
        std::process::exit(1);
    }
}
