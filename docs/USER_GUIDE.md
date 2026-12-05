# EnvyControl User Guide

- [Installation](#installation)
- [Checking which GPU is in use](#checking-which-gpu-is-in-use)
- [Switching modes](#switching-modes)
- [Wayland](#wayland)
- [Getting full performance](#getting-full-performance)
- [Command-line reference](#command-line-reference)
- [The cache](#the-cache)
- [Troubleshooting](#troubleshooting)
- [Uninstalling](#uninstalling)

---

## Installation

### Requirements

- A laptop with an Nvidia GPU, usually alongside an Intel or AMD integrated GPU
- The proprietary Nvidia driver, for `hybrid` and `nvidia` modes
- systemd. The commands below that change the system need `sudo`

### From source (all distributions)

You need a Rust toolchain (1.74 or newer). Get one from your distribution or from
[rustup.rs](https://rustup.rs).

```sh
git clone <repository-url> envycontrol
cd envycontrol
cargo build --release
sudo install -Dm755 target/release/envycontrol /usr/local/bin/envycontrol
envycontrol --version
```

### NixOS / Nix

Run it without installing:

```sh
nix run <flake-url> -- --status
```

To install it system-wide, add the flake to your inputs and put
`envycontrol.packages.x86_64-linux.default` in `environment.systemPackages`.

### Distribution packages

The AUR, COPR and `.deb` packages that exist under the name `envycontrol` /
`python3-envycontrol` ship the old **Python 3.x** version. They do not include the Wayland
support described here. Remove them before installing version 4 so that the two
`envycontrol` commands do not conflict.

---

## Checking which GPU is in use

### Quick answer

```sh
envycontrol --query
```

This prints `integrated`, `hybrid` or `nvidia`: the mode the machine is **actually running in
right now**. No root is needed.

### Detailed report

```sh
envycontrol --status
```

Example on a laptop whose screen is wired directly to the Nvidia GPU:

```
Effective mode : nvidia
  reason       : the NVIDIA GPU is the only active GPU (hardware MUX in discrete mode, or panel wired to the dGPU)
Configured mode: none (no EnvyControl config files)
Session        : wayland (GNOME)
GPUs:
  0000:01:00.0 NVIDIA [10de:2191] driver=nvidia boot_vga=true pm=active/auto card=card1 outputs=[HDMI-A-1, eDP-1]
NVIDIA         : NVIDIA GeForce GTX 1660 Ti P8 8.20 W / [N/A] limit, 300 MHz / 2100 MHz max
```

How to read it:

| Line | Meaning |
|---|---|
| **Effective mode** | What is running now, and the **reason** EnvyControl concluded this |
| **Configured mode** | What EnvyControl's files ask for. If it differs from the effective mode, a reboot is pending or another tool configured the GPUs |
| **Session** | `wayland` or `x11`, and the desktop. The answer depends on it |
| **GPUs** | Each GPU: PCI address, driver, whether it is the boot GPU, power state (`active`/`suspended`), and which screens are connected to it (`eDP` = laptop panel) |
| **NVIDIA** | Live data from `nvidia-smi`: performance state (P0 = full speed, P8 = idle), power draw, current and maximum clock |

### How the mode is detected

EnvyControl 3.x only checked whether its own config files existed, so on Wayland it always
answered `hybrid`. Version 4 inspects the hardware, in this order:

1. No Nvidia GPU on the PCI bus → `integrated`
2. Nvidia GPU present but its driver blacklisted by EnvyControl → `integrated`
3. No working integrated GPU (disabled in firmware, or the screen is wired to the Nvidia GPU) → `nvidia`
4. The laptop panel is connected to the Nvidia GPU (hardware MUX set to discrete) → `nvidia`
5. Wayland: the compositor is told to use the Nvidia GPU first → `nvidia`
6. X11: EnvyControl's `xorg.conf` makes Nvidia the main screen → `nvidia`
7. Otherwise → `hybrid`

### Double-checking by hand

These standard tools confirm what EnvyControl reports:

```sh
nvidia-smi                      # "Processes": gnome-shell / kwin / Xwayland listed = desktop runs on Nvidia
glxinfo -B | grep renderer      # "OpenGL renderer string: NVIDIA ..."
ls /sys/class/drm/              # which card owns eDP-1 (the laptop screen)
```

The Nvidia GPU stays at P8 / around 300 MHz when idle. That is normal: it jumps to P0 and its
full clock as soon as something needs it.

---

## Switching modes

Always **reboot** after a switch. You can preview any switch first:

```sh
envycontrol -s nvidia --dry-run --verbose
```

### Integrated

```sh
sudo envycontrol -s integrated
```

- Blacklists the Nvidia and nouveau/nova kernel modules and removes the Nvidia GPU from the
  PCI bus with a udev rule, so it draws no power.
- External monitors wired to the Nvidia GPU (often HDMI on gaming laptops) stop working.
- **Refused** if no working integrated GPU exists, because you would boot to a black screen.
  Enable the iGPU or "hybrid graphics" in the firmware setup first.

### Hybrid

```sh
sudo envycontrol -s hybrid            # basic
sudo envycontrol -s hybrid --rtd3     # + dynamic power management (default level 2)
sudo envycontrol -s hybrid --rtd3 3   # level 3, Ampere and later
```

- The desktop runs on the integrated GPU. Applications use the Nvidia GPU on demand. Launch
  them with `prime-run <app>` or `switcherooctl launch <app>`, or pick "Launch using Discrete
  Graphics Card" in GNOME.
- RTD3 (Turing and later) turns the Nvidia GPU fully off when nothing uses it:

  | `--rtd3` value | Meaning |
  |---|---|
  | `0` | disabled |
  | `1` | coarse-grained |
  | `2` | fine-grained (default) |
  | `3` | fine-grained, Ampere and later |

### Nvidia

```sh
sudo envycontrol -s nvidia
sudo envycontrol -s nvidia --force-comp --coolbits 24   # X11 extras
sudo envycontrol -s nvidia --dm lightdm                 # force the display manager setup
```

- The Nvidia GPU drives the desktop and every application. This gives the best performance,
  and external monitors on Nvidia-wired ports work.
- Works on **X11 and Wayland**: see [Wayland](#wayland).
- `--force-comp` fixes screen tearing on X11. `--coolbits` enables overclocking controls in
  `nvidia-settings` on X11 (default value 28,
  [details](https://wiki.archlinux.org/title/NVIDIA/Tips_and_tricks#Overclocking_and_cooling)).
- SDDM and LightDM get an extra display setup script. GDM needs none. The display manager is
  detected automatically; use `--dm` if detection fails.

### Undo everything

```sh
sudo envycontrol --reset
```

This removes every file EnvyControl created, deletes the cache and rebuilds the initramfs.

---

## Wayland

In `nvidia` mode, EnvyControl tells the Wayland compositor to use the Nvidia GPU as its
primary GPU:

| Desktop | How |
|---|---|
| GNOME (mutter) | udev tag `mutter-device-preferred-primary` on the Nvidia card |
| KDE (KWin) | `KWIN_DRM_DEVICES` in `/etc/environment.d/90-envycontrol.conf` |
| Sway, river, labwc… (wlroots) | `WLR_DRM_DEVICES` |
| Hyprland | `AQ_DRM_DEVICES` |

The variables point to stable symlinks, `/dev/dri/envycontrol-dgpu` and
`/dev/dri/envycontrol-igpu`, created by `/etc/udev/rules.d/61-envycontrol-primary-gpu.rules`.

In `hybrid` and `nvidia` modes it also sets the kernel options and services that Nvidia on
Wayland needs: `nvidia-drm modeset=1 fbdev=1` and `NVreg_PreserveVideoMemoryAllocations=1`,
and it enables `nvidia-suspend`, `nvidia-resume` and `nvidia-hibernate`. Without them GDM
hides the Wayland session and suspend breaks.

---

## Getting full performance

### 1. Check where you stand

```sh
envycontrol --status
```

If the effective mode is already `nvidia`, switching modes gains nothing more.

### 2. Runtime boost (no reboot)

```sh
sudo envycontrol --boost       # performance
sudo envycontrol --boost-off   # back to balanced
```

`--boost`:

- keeps the Nvidia GPU awake (`power/control=on`), so it does not take time to wake up
- sets the power profile to **performance**, with `powerprofilesctl`, or `tuned-adm profile
  throughput-performance` if only tuned is installed
- starts `nvidia-powerd` (Dynamic Boost) if it is installed

It does not survive a reboot. If you use a custom tuned profile, note that `--boost` replaces
it with `throughput-performance`.

### 3. Mind the temperature

On laptops, heat is usually the real limit. When the CPU or GPU reaches its temperature
limit it slows itself down, whatever the settings say. Check:

```sh
cat /sys/devices/system/cpu/cpu0/thermal_throttle/package_throttle_count   # grows = CPU throttling
nvidia-smi -q -d PERFORMANCE                                               # GPU slowdown reasons
```

A "maximum performance" profile that pins the CPU at full clock even when idle (such as tuned
`throughput-performance`, which sets `min_perf_pct=100`) keeps the CPU hot. It then has
**less** headroom when you actually need it. A better setup keeps full turbo but lets the
CPU slow down when idle. Example tuned profile, in
`/etc/tuned/profiles/throughput-performance-cool/tuned.conf`:

```ini
[main]
summary=throughput-performance with dynamic CPU frequency
include=throughput-performance

[cpu]
governor=powersave
energy_performance_preference=balance_performance
energy_perf_bias=balance_performance
min_perf_pct=0
boost=1
```

```sh
sudo tuned-adm profile throughput-performance-cool
```

On Intel CPUs, the `powersave` governor of `intel_pstate` scales the frequency dynamically. It
does not make the CPU slow.

Beyond software: set the laptop's fan mode to maximum (Fn+Q on Lenovo Legion/IdeaPad), clean
the fans, renew the thermal paste and use a cooling pad.

---

## Command-line reference

| Option | Root | Description |
|---|---|---|
| `-q`, `--query` | no | Print the effective mode: `integrated`, `hybrid` or `nvidia` |
| `--status` | no | Detailed report: GPUs, outputs, session, effective vs configured mode, clocks |
| `-s`, `--switch <MODE>` | yes | Switch to `integrated`, `hybrid` or `nvidia` (reboot needed) |
| `--dm <DM>` | – | Nvidia mode: display manager to set up (`gdm`, `gdm3`, `sddm`, `lightdm`) |
| `--force-comp` | – | Nvidia mode, X11: enable ForceCompositionPipeline |
| `--coolbits [VALUE]` | – | Nvidia mode, X11: enable Coolbits (default 28) |
| `--rtd3 [VALUE]` | – | Hybrid mode: RTD3 power management, 0–3 (default 2) |
| `--use-nvidia-current` | – | Use `nvidia-current` module names (some Debian setups) |
| `--reset` | yes | Remove everything EnvyControl created and rebuild the initramfs |
| `--reset-sddm` | yes | Restore a default SDDM `Xsetup` file |
| `--cache-create` | yes | Save the Nvidia GPU's PCI address (the GPU must be visible) |
| `--cache-delete` | yes | Delete the cache |
| `--cache-query` | no | Show the cache |
| `--boost` | yes | Runtime performance boost (see above) |
| `--boost-off` | yes | Undo `--boost` |
| `--dry-run` | no | Show what would be done, change nothing |
| `--verbose` | – | Show details, generated file contents and command output |
| `-V`, `--version` | no | Print the version (`-v` no longer works, unlike 3.x) |
| `-h`, `--help` | no | Print help |

Options marked "–" modify `-s`. Exit code: `0` on success, `1` on error (missing root,
refused switch, Nvidia GPU not found…), `2` on an invalid option.

---

## The cache

In `integrated` mode the Nvidia GPU disappears from the PCI bus, so its address cannot be
detected anymore. EnvyControl saves it in `/var/cache/envycontrol/cache.json` every time the
GPU is visible, so you can go from `integrated` straight to `nvidia`:

```json
{
  "nvidia_gpu_pci_bus": "PCI:1:0:0",
  "nvidia_gpu_pci_address": "0000:01:00.0"
}
```

`nvidia_gpu_pci_address` is new in version 4 and needed for the Wayland setup. With a cache
written by 3.x, switch to `hybrid` first, reboot, then switch to `nvidia`.

---

## Troubleshooting

**`--query` says `hybrid` but I expected `nvidia`.**
Run `envycontrol --status` and read the `reason` line. On Wayland in hybrid mode the
compositor runs on the iGPU; this is expected until you `-s nvidia` and reboot.

**"supergfxd is running" warning.**
supergfxd (asusctl) manages the same settings and may undo EnvyControl's changes. Use one
tool, not both: `sudo systemctl disable --now supergfxd`.

**"no active integrated GPU found" when switching to integrated.**
Your iGPU is disabled, or the laptop screen is wired only to the Nvidia GPU. Enable hybrid
graphics or the iGPU in the firmware setup (BIOS/UEFI) if your laptop offers it. Otherwise
integrated mode is impossible on this machine.

**Black screen after switching to nvidia (X11, Debian).**
Add `xrandr --auto` to `~/.xsessionrc`.

**No Wayland session in GDM.**
Switch to `hybrid` or `nvidia` with version 4 and reboot; it sets the required kernel option
and services. Check them with
`cat /proc/driver/nvidia/params | grep PreserveVideoMemoryAllocations` (should be `1`).

**`nvidia` module is called `nvidia-current` (Debian).**
Add `--use-nvidia-current` when switching.

**The SDDM `Xsetup` file is missing.**
`sudo envycontrol --reset-sddm`

**Unknown distribution, initramfs not rebuilt.**
EnvyControl prints a warning. Rebuild the initramfs with your distribution's tool before
rebooting.

To report a bug, attach the output of `envycontrol --status` and of the failing command run
with `--verbose`.

---

## Uninstalling

```sh
sudo envycontrol --reset
sudo rm /usr/local/bin/envycontrol
```

Files EnvyControl may create, removed by `--reset`:

- `/etc/modprobe.d/blacklist-nvidia.conf`
- `/etc/modprobe.d/nvidia-envycontrol.conf`
- `/etc/udev/rules.d/50-remove-nvidia.rules`
- `/etc/udev/rules.d/80-nvidia-pm.rules`
- `/etc/udev/rules.d/61-envycontrol-primary-gpu.rules`
- `/etc/environment.d/90-envycontrol.conf`
- `/etc/X11/xorg.conf` and `/etc/X11/xorg.conf.d/10-nvidia.conf`
- `/etc/lightdm/nvidia.sh` and `/etc/lightdm/lightdm.conf.d/20-nvidia.conf`
- `/var/cache/envycontrol/`

EnvyControl only removes files that carry its "Automatically generated by EnvyControl" header.
Files installed by your distribution, such as the Nvidia package's
`/etc/modprobe.d/nvidia.conf` on Debian, are left untouched.
