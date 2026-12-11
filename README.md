> **Vibecoded:** This project was built with AI-assisted coding.

# Office363

An experimental Linux desktop installer for the original **64-bit Microsoft 365** applications, using **umu-launcher**, **GE-Proton** and Microsoft's **Office Deployment Tool (ODT)**.

Office363 provides a lightweight native Rust (`iced`) desktop installer and a command-line interface for installation, compatibility repairs and desktop launchers. Microsoft Office runs through Wine/Proton without a virtual machine.

## Status

This is a work in progress. Installation and application startup have been tested on Fedora KDE, including Word, Excel, PowerPoint and OneNote. Outlook is included in the installer and launcher detection, but its full workflow has not been validated.

OneNote SharePoint notebook loading has required several compatibility fixes. Notebook contents have loaded successfully, but repeated crashes were subsequently reported. Additional text segmentation and LDAP fixes passed targeted regression tests and a short startup observation. Extended page switching, editing and synchronization still need validation. Do not treat a successful installation as proof that every Office feature works.

Known areas requiring further testing include minimize/restore rendering, keyboard layouts under KDE Wayland/XWayland and school or organization account workflows.

Also tested on CachyOS with Hyprland (XWayland, Swiss German keyboard layout, school account with SharePoint class notebooks): Word, Excel, PowerPoint and OneNote start and idle at well under 1% CPU, OneNote notebooks sync, spell checking works for the installed proofing languages, and AltGr characters and dead keys work.

Known limitations:

- OneNote file printouts (inserted PDFs/documents) are stored as XPS and stay blank: Wine has no XPS rasterization service. Text, ink, images and tables display normally; open printouts in OneNote for the web.
- OneNote's single-line ("simplified") ribbon is built with React Native/WinUI and stays empty under Wine. The installer switches OneNote to the classic ribbon; pin it open once with Ctrl+F1.
- Re-running the installer with an installed app unticked uninstalls that app (Click-to-Run removes every excluded app). The GUI asks before doing that; the CLI refuses unless `--allow-uninstall` is given.

## Features

- Simple end-user native GUI (`iced` with `tiny-skia` software rendering, no WebKitGTK or GPU driver required):
  - **Quick Install:** One-click installation of Microsoft 365 (defaults to Personal / Family with Word, Excel, PowerPoint, Outlook and OneNote) with automatic desktop shortcut creation.
  - **Automatic Update Detection:** When Microsoft 365 is already installed, the start screen automatically switches to **Update** (updating Office in-place and refreshing shims, fonts, registry fixes and shortcuts while preserving your edition, language, apps and account) plus **Open Apps**.
  - **Advanced:** Optional customization for edition (Personal / Family, Business, Enterprise), language, update channel, app selection, install folder, local setup file and maintenance tools.
- CLI installation, update, repair and launcher commands.
- Automatic downloads of umu-launcher, GE-Proton and ODT.
- Embedded x64 compatibility shims, registry fixes, Selawik fonts and WebView2 setup.
- OneNote/SharePoint compatibility dependencies downloaded from Microsoft and verified with pinned SHA-256 hashes.
- Desktop launchers for installed Word, Excel, PowerPoint, Outlook and OneNote applications.
- Direct single-file Linux packages: AppImage, DEB, RPM and Arch/CachyOS (`.pkg.tar.zst`) with `SHA256SUMS`.

The interface and project documentation are in English. New installations default to Microsoft 365 Personal / Family (`O365HomePremRetail`) and `en-US`; German (`de-DE`), French (`fr-FR`), Italian (`it-IT`) and Spanish (`es-ES`) remain selectable.

## Requirements

- An x86-64 Linux desktop with X11 or Wayland/XWayland support.
- `python3`, `cabextract` and `tar`; `curl` and host `winetricks` are also checked.
- Internet access and sufficient disk space for the runner, Office download and Wine prefix. The Office payload is several gigabytes.
- Your own valid Microsoft 365 license and any account permissions required to access your documents.

A system Wine installation is not required for the runner. The optional Direct2D fix currently uses a compatible system Wine `d2d1.dll` when one is available.

Microsoft Office and Microsoft runtime DLLs are not bundled with this repository. Required downloads remain subject to their respective licenses. Office363 is an independent project and is not affiliated with Microsoft.

## Build and run

Install Rust/Cargo (`rustup`) and standard build tools (`build-essential` / `base-devel`). No Node.js, npm, WebKitGTK or GTK development packages are required.

```bash
gh repo clone amarenyo/office363
cd office363
cargo run
```

Build the optimized release binary:

```bash
cargo build --release --locked
```

The compiled executable is `target/release/office363`:

```bash
./target/release/office363 --help
./target/release/office363 --check
./target/release/office363 --install --lang en-US
./target/release/office363 --update
./target/release/office363 --repair
./target/release/office363 --create-launchers
```

Supported configuration flags include `--prefix`, `--odt`, `--lang`, `--product`, `--channel`, `--exclude` and `--allow-uninstall`. Run `--help` for the available values. Only 64-bit installations are supported.

Repair updates compatibility components in the selected prefix. Close Office before repairing; repair stops that prefix's Wine server. Back up important notebooks and documents before experimenting with compatibility changes.

## Data locations

Default locations use the current user's XDG local data directory, normally:

| Location | Contents |
| --- | --- |
| `~/.local/share/office363/proton_prefix/` | Proton compatibility directory |
| `~/.local/share/office363/proton_prefix/pfx/` | Wine prefix, Office installation and account state |
| `~/.local/share/office363/runner/` | Managed umu-launcher and GE-Proton downloads |
| `~/.local/share/office363/install.log` | Persistent installation log |
| `~/.local/share/applications/office363-*.desktop` | Application launchers |

Prefixes and diagnostic traces may contain account information or document data. Keep them out of Git and redact logs before sharing them.

## Hyprland and other tiling compositors

Office runs through XWayland. The generated launchers give every app its own window class, `steam_app_office363_<app>` (`word`, `excel`, `powerpoint`, `outlook`, `onenote`), also set as `StartupWMClass`. Before, every window was `steam_app_default`, which many Hyprland configurations (caelestia, for example) tag as a game: idle inhibit while Office is open, tearing, forced fullscreen or a separate gaming workspace.

Office draws its drop shadow as separate thin, untitled XWayland windows. Rules that keep them from taking focus and keep documents opaque (Hyprland Lua config):

```lua
local office = "steam_app_office363_.*"
hl.window_rule({ match = { class = office, title = "^$", float = true },
                 no_focus = true, no_shadow = true, no_blur = true, no_dim = true, rounding = 0, opaque = true })
hl.window_rule({ match = { class = office }, opaque = true })
```

On scaled monitors XWayland scales Office up and it looks blurry. For sharp text set `xwayland:force_zero_scaling = true` and give Office the matching DPI (96 x monitor scale, e.g. 144 at 1.5) through `HKCU\Control Panel\Desktop\LogPixels`; Wine reads it when an app starts.

## Versioning and releases

`Cargo.toml` is the single version source. Use stable `MAJOR.MINOR.PATCH` versions (no `v` prefix or prerelease suffix). Both the binary (`office363 --version`) and all package filenames/release tags use the same value.

To change the version, run:

```bash
python3 scripts/version.py 0.3.0
python3 scripts/version.py --check
```

The first command updates `Cargo.toml` and `Cargo.lock` together. Commit both files together. `python3 scripts/version.py --sync` syncs `Cargo.lock` after a manual edit to `Cargo.toml`. CI rejects mismatches.

## Automated packages

[Linux package workflow](https://github.com/amarenyo/office363/actions/workflows/packages.yml)

Full x86-64 package builds run **only on manual dispatch or version tags**. Branch pushes and pull requests run cached Rust and Python checks; documentation-only changes skip the workflow.

After committing and pushing a version change, start a package build and release with:

```bash
gh workflow run packages.yml --repo amarenyo/office363 --ref main
```

The workflow creates `v<version>` on its exact tested commit and publishes a GitHub release **only after all package installation and GUI startup checks pass**. An existing matching version tag can also trigger the workflow; CI rejects tags that disagree with `Cargo.toml`. Existing releases are never overwritten; bump the version before starting the next release.

Release assets (ready-to-use single files, no unpacking required):

| Asset | Build and installation checks |
| --- | --- |
| `Office363_<version>_amd64.AppImage` | Built on Ubuntu 22.04, extracted without FUSE, CLI and visible GUI startup tested |
| `Office363_<version>_amd64.deb` | Installed with APT on Ubuntu 22.04, metadata, CLI and visible GUI startup tested |
| `Office363-<version>-1.x86_64.rpm` | Built on Ubuntu 22.04, installed with DNF in Fedora 45, CLI and visible GUI startup tested |
| `office363-<version>-1-x86_64.pkg.tar.zst` | Repackaged with `makepkg` from the tested DEB executable, installed on Arch with `pacman`, CLI and visible GUI startup tested |
| `SHA256SUMS` | Combined SHA-256 checksums for all four release packages |

Download all four packages and `SHA256SUMS` from [GitHub Releases](https://github.com/amarenyo/office363/releases). The application is compiled once for all formats. On Arch/CachyOS:

```bash
sudo pacman -U ./office363-*.pkg.tar.zst
```

A native Arch source-build recipe is also available in `packaging/arch/PKGBUILD.in`. To build the Arch package natively from a committed checkout, run `bash scripts/ci/prepare-arch.sh /tmp/office363-arch`, then run `makepkg -si` from that directory as a regular user.

CI also verifies that the binary does not link against a distribution-specific OpenSSL ABI, and downloads the pinned OneNote dependencies over HTTPS into a temporary test prefix to verify certificate handling, hashes and safe replacement of runner symlinks.

CI checks package installation and installer startup. It does not install Microsoft 365, sign in to a Microsoft account or validate Office document editing and synchronization. Passing these checks is not a promise of universal distribution or Office compatibility.

## Development

| Path | Purpose |
| --- | --- |
| `src/ui.rs` | Native `iced` end-user desktop interface |
| `src/` | Rust installer, CLI, runner, ODT and desktop integration |
| `resources/` | Embedded, project-built compatibility DLLs and MSI manifest helper |
| `assets/icons/` | Application icons |
| `packaging/` | Shared `.desktop` entry and Arch `PKGBUILD` templates |
| `scripts/ci/` | Build, packaging, smoke-test and release scripts |
| `shims/ole32/` | COM/WinRT, rendering, HTTP and LDAP compatibility |
| `shims/inkobj/` | OneNote ink COM compatibility |
| `shims/sppc/` | Licensing API compatibility shim |
| `shims/tests/` | Targeted x64 Windows regression probes |
| [HANDOFF.md](HANDOFF.md) | Maintainer notes, validation scope and known pitfalls |

Rebuilding the shims requires an x64 MinGW compiler (`x86_64-w64-mingw32-gcc`). The existing Makefiles build `ole32.dll` and `sppc.dll` directly into `resources/`; copy `shims/inkobj/ms365ink.dll` into `resources/ms365ink.dll` after rebuilding it.

Useful checks:

```bash
cargo test --locked
python3 scripts/version.py --check
python3 -m unittest discover -s scripts/tests -p 'test_*.py'
git diff --check
```

## License and acknowledgments

The project uses [LGPL-2.1](LICENSE). The `sppc` and `ole32` compatibility work is based in part on [Tombert/office365_flake](https://github.com/Tombert/office365_flake). See the shim sources and [shim license](shims/LICENSE.LGPL-2.1).

Office363 also relies on the work of Wine, GE-Proton, umu-launcher, Winetricks and iced. Their components retain their own licenses. Microsoft 365, ODT, WebView2, fonts and Microsoft runtime downloads retain Microsoft's applicable license terms.
