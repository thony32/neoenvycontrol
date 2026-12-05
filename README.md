<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="logos/dark.png">
  <img alt="EnvyControl Logo" src="logos/light.png" height="100px">
</picture>
<br>
Optimus made easy, on X11 and Wayland
</div>
<br>

# 👁‍🗨 EnvyControl

EnvyControl is a command-line tool to switch GPU modes on Nvidia Optimus laptops
(Intel + Nvidia or AMD + Nvidia) under Linux, and to check which GPU your system is
really using.

- 🦀 **Single Rust binary**: no Python or other runtime needed
- 🌊 **Works on Wayland**: GNOME (mutter), KDE (KWin), wlroots compositors (Sway, river…),
  Hyprland, and also X11
- 🔎 **Honest `--query`**: reads the hardware state from sysfs instead of guessing from config files
- 🚀 **`--boost`**: unlock GPU/CPU performance right now, no reboot
- 🛡️ **Safe by default**: `--dry-run` preview, refuses switches that would leave you with a
  black screen, never deletes config files it did not create
- 🐧 Works on Debian/Ubuntu, Fedora, openSUSE, Arch, EndeavourOS, ALT Linux, OSTree
  distros and NixOS
- 🔋 Integrated mode to save battery, RTD3 power management for Turing and later
- 🎮 Coolbits and ForceCompositionPipeline on X11

## 🚀 Quick start

```sh
# 1. Build and install (see "Installation" for other options)
cargo build --release
sudo install -Dm755 target/release/envycontrol /usr/local/bin/envycontrol

# 2. Which mode am I in, and why?
envycontrol --status

# 3. Switch mode, then reboot
sudo envycontrol -s nvidia      # or: integrated, hybrid
```

## 📖 Graphics modes

| Mode | GPU in use | Best for | Battery |
|---|---|---|---|
| `integrated` | Intel/AMD iGPU only, Nvidia GPU powered off | Battery life, office work | Best |
| `hybrid` | iGPU for the desktop, Nvidia on demand (PRIME render offload) | Everyday use + occasional games | Good |
| `nvidia` | Nvidia GPU for everything | Gaming, external monitors, maximum performance | Worst |

Every mode switch needs a **reboot**.

## 📚 Documentation

The **[User Guide](docs/USER_GUIDE.md)** covers:

- [Installation](docs/USER_GUIDE.md#installation)
- [Checking which GPU is in use](docs/USER_GUIDE.md#checking-which-gpu-is-in-use)
- [Switching modes](docs/USER_GUIDE.md#switching-modes)
- [Wayland](docs/USER_GUIDE.md#wayland)
- [Getting full performance](docs/USER_GUIDE.md#getting-full-performance)
- [All command-line options](docs/USER_GUIDE.md#command-line-reference)
- [Troubleshooting](docs/USER_GUIDE.md#troubleshooting)
- [Uninstalling](docs/USER_GUIDE.md#uninstalling)

## 👕 Graphical front-ends

- **GNOME**: [GPU profile selector](https://extensions.gnome.org/extension/5009/gpu-profile-selector/)
- **KDE**: [Optimus GPU Switcher](https://github.com/enielrodriguez/optimus-gpu-switcher)

Both call the `envycontrol` command, so it must be installed system-wide (in your `PATH`).

## 🛠️ Development

```sh
cargo build            # debug build
cargo test             # unit tests (they use a fake sysfs, no root needed)
cargo clippy --all-targets
nix develop            # dev shell with the Rust toolchain
```

Every system change goes through `src/ctx.rs`, which is what makes `--dry-run` and the
tests possible.

## ⚠️ Disclaimer

This software is provided **as-is**, without any express or implied warranty. Switching
modes rewrites boot-time configuration (kernel modules, udev rules, initramfs). Use
`--dry-run` first if in doubt.

## 🙏 Credits

This project continues **[bayasdev/envycontrol](https://github.com/bayasdev/envycontrol)**,
the original Python implementation, now archived. Version 4 is a rewrite in Rust with
Wayland support. It would not exist without the people below.

### Original author and maintainer

- **[Victor Bayas](https://github.com/bayasdev)** created EnvyControl in 2021 and maintained
  it for five years

### Contributors to the original project

Thank you to everyone who sent code, fixes and distro support:

- [DaVikingMan](https://github.com/DaVikingMan): documentation and GDM notes
- [Nelson Aloysio](https://github.com/nelsonaloysio): the `--reset` option
- [Boris Yumankulov (Boria138)](https://github.com/Boria138): suspend fixes, ALT Linux support, nova and i2c blacklisting
- klmcwhirter: the cache that allows integrated → nvidia switches
- [Владимир Никитин (ITesserakt)](https://github.com/ITesserakt): initial NixOS support
- [thonkdifferent](https://github.com/thonkdifferent)
- [Bahar KURT](https://github.com/kurtbahartr)
- [Christian Mancini](https://github.com/cMancio00)
- [CronyAkatsuki](https://github.com/cronyakatsuki)
- [dalto8](https://github.com/dalto8)
- [Eniel Rodriguez](https://github.com/enielrodriguez)
- [Laeth English](https://github.com/PilotGuy772)
- [Luciogi](https://github.com/Luciogi)
- [nullst8](https://github.com/nullst8)
- [Ramprakash](https://github.com/CodePurble)
- [Sevo9128](https://github.com/Sevo9128)
- [Tessai](https://github.com/TessaiMusa)
- [tur1ngb0x](https://github.com/tur1ngb0x)
- Antonio, David, Giulio Segalini, Marvin Ewald and flyxyz123

### Packagers and ecosystem

- [sunwire](https://github.com/sunwire): Fedora and OSTree COPR packages
- [thonkdifferent](https://github.com/thonkdifferent): Enterprise Linux / EPEL COPR packages
- [Lorenzo Morelli](https://github.com/LorenzoMorelli): the
  [GPU profile selector](https://github.com/LorenzoMorelli/GPU_profile_selector) GNOME extension
- [Eniel Rodriguez](https://github.com/enielrodriguez): the
  [Optimus GPU Switcher](https://github.com/enielrodriguez/optimus-gpu-switcher) KDE widget

…and everyone who reported bugs, tested on their hardware and answered questions in the
original issue tracker.

### Rust rewrite

- [Anthony](https://github.com/<your-github-username>): Rust rewrite, Wayland support,
  hardware-based mode detection

The contributor list comes from the original repository's git history. If you contributed
and are missing, or want your entry changed, please open an issue.

## 📜 License

MIT, see [LICENSE](LICENSE). The original copyright of Victor Bayas is kept in the license
file, as the MIT license requires.
