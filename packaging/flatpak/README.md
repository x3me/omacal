# The Flatpak build

Every other install path OmaCal has is distro-shaped: the AppImage, the `.deb`,
the `.rpm`, and the AUR recipe. This one is sandboxed and is the channel that
publishes per-app install counts through Flathub:

    curl -s https://flathub.org/api/v2/stats/io.extremelabs.omacal

## What it builds

`io.extremelabs.omacal.yml` builds the native GPUI Rust binary (`omacal`) from
source using `org.gnome.Sdk//50` and `org.freedesktop.Sdk.Extension.rust-stable`.
The tray icon uses pure-Rust `StatusNotifierItem` (`ksni` via `tray-icon`) over
D-Bus, and single-instance forwarding uses a Unix domain socket
(`crates/omacal-app/src/desktop/single_instance.rs`), so no GTK3, WebKitGTK,
Node, or `libayatana-appindicator` stack is needed.

Five files ride along with the manifest:

| File | Why it exists |
| --- | --- |
| `cargo-sources.json` | Offline Cargo crate sources generated from `Cargo.lock` via `flatpak-cargo-generator` |
| `io.extremelabs.omacal.desktop` | Flatpak desktop entries must carry the Flatpak app id |
| `io.extremelabs.omacal.metainfo.xml` | AppStream metadata required by Flathub |
| `bump.sh` | Points the manifest at a release tag: URL, checksum, `cargo-sources.json`, `<release>` entry |
| `flathub.json` | Restricts initial Flathub architecture builds if needed |

The Flatpak app id is `io.extremelabs.omacal` (verified under `extremelabs.io`).
The application data directory remains `com.omacal.app` inside
`~/.var/app/io.extremelabs.omacal/data/` so database layouts stay consistent.

## Build it

Install `flatpak`, `flatpak-builder`, and the GNOME + Rust SDK extensions:

    sudo pacman -S flatpak flatpak-builder
    flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install -y flathub org.gnome.Platform//50 org.gnome.Sdk//50 org.freedesktop.Sdk.Extension.rust-stable//25.08

Offline Flathub builds vendor every crate listed in `cargo-sources.json` into
`/run/build/omacal/cargo`. Whenever `Cargo.lock` changes, regenerate
`cargo-sources.json` with `flatpak-cargo-generator`:

    flatpak-cargo-generator Cargo.lock -o packaging/flatpak/cargo-sources.json

`packaging/flatpak/bump.sh` runs that step automatically when
`flatpak-cargo-generator` is on `PATH`.

Then, from the repo root:

    flatpak-builder --force-clean --user --install \
        build packaging/flatpak/io.extremelabs.omacal.yml
    flatpak run io.extremelabs.omacal

To produce a single-file `.flatpak` bundle:

    flatpak-builder --force-clean --repo=repo \
        build packaging/flatpak/io.extremelabs.omacal.yml
    flatpak build-bundle repo omacal.flatpak io.extremelabs.omacal

## Bump it

    packaging/flatpak/bump.sh            # follow whatever GitHub calls latest
    packaging/flatpak/bump.sh 6.22.0     # or name the version

## What the sandbox changes

- **Omarchy theme following** reads `$HOME/.local/state/omarchy/current/theme`.
  Inside the sandbox that path does not exist unless exposed, so
  `omarchy_theme_dir()` returns `None` and the built-in palette is used.
- **The bar widget** installs only where `~/.config/omarchy` already exists.
  Inside the sandbox `plugin_dir()` returns `None` and leaves no trace.
- **Autostart** writes `$XDG_CONFIG_HOME/autostart/*.desktop`, which the
  sandbox redirects into `~/.var/app/...` rather than the host session.
- **Sync on resume** works because `--system-talk-name=org.freedesktop.login1`
  allows `crates/omacal-app/src/backend/resume.rs` to subscribe to `PrepareForSleep`.

The database lands in `~/.var/app/io.extremelabs.omacal/data/com.omacal.app/`.
`config.toml` persists via `--persist=.config/omacal` at
`~/.var/app/io.extremelabs.omacal/.config/omacal/config.toml`.
