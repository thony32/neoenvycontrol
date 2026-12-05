//! Execution context: filesystem root, dry-run, verbosity, logging and command
//! execution. Every side effect goes through here so that `--dry-run` and the
//! test-suite never touch the real system.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn set_verbose(v: bool) {
    VERBOSE.store(v, Ordering::Relaxed);
}
pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

#[macro_export]
macro_rules! info {
    ($($a:tt)*) => { if $crate::ctx::verbose() { eprintln!("INFO: {}", format!($($a)*)); } };
}
#[macro_export]
macro_rules! warn {
    ($($a:tt)*) => { eprintln!("WARNING: {}", format!($($a)*)) };
}
#[macro_export]
macro_rules! error {
    ($($a:tt)*) => { eprintln!("ERROR: {}", format!($($a)*)) };
}

#[derive(Debug, Clone)]
pub struct Ctx {
    /// Prefix for configuration files (`/` in production).
    pub root: PathBuf,
    /// sysfs mount point (`/sys` in production).
    pub sys: PathBuf,
    /// /run mount point, used for the udev database.
    pub run: PathBuf,
    pub dry_run: bool,
}

impl Ctx {
    pub fn from_env(dry_run: bool) -> Self {
        let var = |k: &str, d: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| d.into()));
        Self {
            root: var("ENVYCONTROL_ROOT", "/"),
            sys: var("ENVYCONTROL_SYSFS", "/sys"),
            run: var("ENVYCONTROL_RUN", "/run"),
            dry_run,
        }
    }

    /// Map an absolute system path to the configured root.
    pub fn path(&self, abs: &str) -> PathBuf {
        self.root.join(abs.trim_start_matches('/'))
    }

    pub fn exists(&self, abs: &str) -> bool {
        self.path(abs).exists()
    }

    pub fn read(&self, abs: &str) -> Option<String> {
        fs::read_to_string(self.path(abs)).ok()
    }

    pub fn write(&self, abs: &str, content: &str, executable: bool) {
        let p = self.path(abs);
        if self.dry_run {
            println!("[dry-run] would write {abs}");
            if verbose() {
                println!("{content}");
            }
            return;
        }
        let res = (|| -> std::io::Result<()> {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&p, content)?;
            if executable {
                let mut perm = fs::metadata(&p)?.permissions();
                perm.set_mode(perm.mode() | 0o111);
                fs::set_permissions(&p, perm)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                info!("Created file {abs}");
                if verbose() {
                    println!("{content}");
                }
            }
            Err(e) => error!("Failed to create file '{abs}': {e}"),
        }
    }

    /// Remove a file if it exists. Returns true if something was removed.
    pub fn remove(&self, abs: &str) -> bool {
        let p = self.path(abs);
        if !p.exists() {
            return false;
        }
        if self.dry_run {
            println!("[dry-run] would remove {abs}");
            return true;
        }
        match fs::remove_file(&p) {
            Ok(()) => {
                info!("Removed file {abs}");
                true
            }
            Err(e) => {
                error!("Failed to remove file '{abs}': {e}");
                false
            }
        }
    }

    /// Write a sysfs attribute (runtime tweak, not a config file).
    pub fn write_sysfs(&self, path: &Path, value: &str) -> bool {
        if self.dry_run {
            println!("[dry-run] would write '{value}' to {}", path.display());
            return true;
        }
        match fs::write(path, value) {
            Ok(()) => true,
            Err(e) => {
                error!("Failed to write '{value}' to {}: {e}", path.display());
                false
            }
        }
    }

    /// Run a command that changes system state. Output is shown only in verbose mode.
    pub fn run(&self, prog: &str, args: &[&str]) -> bool {
        if self.dry_run {
            println!("[dry-run] would run: {prog} {}", args.join(" "));
            return true;
        }
        info!("Running: {prog} {}", args.join(" "));
        let (out, err) = if verbose() {
            (Stdio::inherit(), Stdio::inherit())
        } else {
            (Stdio::null(), Stdio::null())
        };
        match Command::new(prog)
            .args(args)
            .stdout(out)
            .stderr(err)
            .status()
        {
            Ok(s) => s.success(),
            Err(e) => {
                info!("Could not run {prog}: {e}");
                false
            }
        }
    }
}

/// Run a read-only command and capture stdout (always executed, even in dry-run).
pub fn capture(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn which(prog: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/sbin:/usr/bin:/sbin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join(prog))
        .find(|p| p.is_file())
}

pub fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { geteuid() == 0 }
}

extern "C" {
    fn geteuid() -> u32;
}

pub fn systemd_unit_exists(unit: &str) -> bool {
    [
        "/etc/systemd/system",
        "/usr/lib/systemd/system",
        "/lib/systemd/system",
    ]
    .iter()
    .any(|d| Path::new(d).join(unit).exists())
}

pub fn systemd_unit_active(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", unit])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
