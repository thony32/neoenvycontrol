//! Graphical session detection (Wayland / X11, desktop environment).
//!
//! Environment variables are lost under `sudo`, so the active graphical
//! session is looked up through logind first.

use crate::ctx::capture;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionType {
    Wayland,
    X11,
    Tty,
    Unknown,
}

impl fmt::Display for SessionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Wayland => "wayland",
            Self::X11 => "x11",
            Self::Tty => "tty",
            Self::Unknown => "unknown",
        })
    }
}

impl SessionType {
    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "wayland" => Self::Wayland,
            "x11" => Self::X11,
            "tty" => Self::Tty,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub kind: SessionType,
    /// e.g. `GNOME`, `KDE`, `sway`, `Hyprland`
    pub desktop: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    Mutter,
    KWin,
    Wlroots,
    Hyprland,
    Other,
}

impl Session {
    pub fn compositor(&self) -> Compositor {
        let d = self.desktop.as_deref().unwrap_or("").to_ascii_lowercase();
        if d.contains("gnome") || d.contains("budgie") || d.contains("pantheon") {
            Compositor::Mutter
        } else if d.contains("kde") || d.contains("plasma") {
            Compositor::KWin
        } else if d.contains("hyprland") {
            Compositor::Hyprland
        } else if ["sway", "river", "labwc", "wayfire", "niri"]
            .iter()
            .any(|w| d.contains(w))
        {
            Compositor::Wlroots
        } else {
            Compositor::Other
        }
    }
}

pub fn detect() -> Session {
    let mut s = from_logind().unwrap_or_else(from_env);
    if s.desktop.is_none() {
        s.desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .or_else(running_compositor);
    }
    s
}

/// Last resort: look for a known compositor process.
fn running_compositor() -> Option<String> {
    const KNOWN: &[(&str, &str)] = &[
        ("gnome-shell", "GNOME"),
        ("kwin_wayland", "KDE"),
        ("kwin_x11", "KDE"),
        ("Hyprland", "Hyprland"),
        ("sway", "sway"),
        ("river", "river"),
        ("labwc", "labwc"),
        ("wayfire", "wayfire"),
        ("niri", "niri"),
    ];
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let comm = std::fs::read_to_string(e.path().join("comm")).ok()?;
        KNOWN
            .iter()
            .find(|(c, _)| *c == comm.trim())
            .map(|(_, d)| d.to_string())
    })
}

fn from_env() -> Session {
    let kind = match std::env::var("XDG_SESSION_TYPE") {
        Ok(t) => SessionType::parse(&t),
        Err(_) if std::env::var_os("WAYLAND_DISPLAY").is_some() => SessionType::Wayland,
        Err(_) if std::env::var_os("DISPLAY").is_some() => SessionType::X11,
        Err(_) => SessionType::Unknown,
    };
    Session {
        kind,
        desktop: std::env::var("XDG_CURRENT_DESKTOP").ok(),
    }
}

/// Pick the active graphical (wayland/x11) user session from logind.
fn from_logind() -> Option<Session> {
    // Prefer the caller's own session when not running under sudo.
    if let Ok(id) = std::env::var("XDG_SESSION_ID") {
        if let Some(s) = show_session(&id).filter(|s| graphical(s.kind)) {
            return Some(s);
        }
    }
    let list = capture("loginctl", &["list-sessions", "--no-legend"])?;
    let mut fallback = None;
    for line in list.lines() {
        let Some(id) = line.split_whitespace().next() else {
            continue;
        };
        let Some(props) = capture(
            "loginctl",
            &[
                "show-session",
                id,
                "-p",
                "Type",
                "-p",
                "Active",
                "-p",
                "Desktop",
                "-p",
                "Class",
            ],
        ) else {
            continue;
        };
        let get = |k: &str| {
            props
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{k}=")))
                .map(str::to_string)
        };
        if get("Class").as_deref() != Some("user") {
            continue;
        }
        let kind = SessionType::parse(&get("Type").unwrap_or_default());
        if !graphical(kind) {
            continue;
        }
        let s = Session {
            kind,
            desktop: get("Desktop").filter(|d| !d.is_empty()),
        };
        if get("Active").as_deref() == Some("yes") {
            return Some(s);
        }
        fallback.get_or_insert(s);
    }
    fallback
}

fn show_session(id: &str) -> Option<Session> {
    let props = capture(
        "loginctl",
        &["show-session", id, "-p", "Type", "-p", "Desktop"],
    )?;
    let get = |k: &str| {
        props
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .map(str::to_string)
    };
    Some(Session {
        kind: SessionType::parse(&get("Type").unwrap_or_default()),
        desktop: get("Desktop")
            .filter(|d| !d.is_empty())
            .or_else(|| std::env::var("XDG_CURRENT_DESKTOP").ok()),
    })
}

fn graphical(k: SessionType) -> bool {
    matches!(k, SessionType::Wayland | SessionType::X11)
}
