# Contributing to OmaCal

Thanks for considering it. Here is everything you need to be productive in the
first hour.

## You do not need a Google Cloud project

**Demo mode is the development environment.**

    OMACAL_SEED_DEMO=1 cargo run -p omacal

That seeds a year of synthetic events into a separate database
(`omacal-demo.db`), blocks every network call, and gives you the full app
(every view, create/edit/delete, drag, search, and reminder scheduling) with
nothing real at stake and no credentials of any kind. Most UI and logic work
never needs more.

If you do need real Google data, see `docs/running-on-macos.md` or
`docs/running-on-omarchy.md`.

## Toolchain

Rust stable (via [rustup](https://rustup.rs)) and the GPUI system libraries on
Linux:

- Arch: `libxkbcommon libxkbcommon-x11 fontconfig freetype2 openssl pkgconf`
- Debian/Ubuntu: `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libfreetype-dev libwayland-dev libxcb1-dev libssl-dev pkg-config build-essential`
- macOS: Xcode Command Line Tools (`xcode-select --install`)

## The suites

    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace --no-fail-fast
    cargo test -p omacal --features test-support --no-fail-fast

CI runs all three on every pull request across Ubuntu and macOS.

## The testing standard

[`docs/testing-standard.md`](docs/testing-standard.md) is the house rule that
matters most: **a test is not trusted until it has been shown to fail against
deliberately broken code.** Delete the rule you are pinning, watch the test go
red, restore from a copy, watch it go green, and note that in the commit body.

## Two rules that fail quietly

Neither of these fails compilation when you get it wrong, which is why they
deserve attention up front.

**A new message shown to the user has to be allow-listed.**
`crates/omacal-app/src/backend/errors.rs` holds `SAFE_EXACT` and
`SAFE_PREFIXES`; anything that does not match one is replaced by "Sync failed.
See the application log for details." That default prevents leaking URLs, email
addresses, or tokens. When you add a user-facing refusal:

- make it a `pub(crate) const` interpolating nothing (or use `SAFE_PREFIXES` for
  a benign variable tail);
- add it to the allow-list with a comment naming the call site that raises it;
- include it in `every_message_the_app_relies_on_showing_is_still_allowlisted`
  (or its prefix twin);
- test that it is not replaced by the opaque fallback.

**A change to the CLI updates `skills/omacal/SKILL.md` in the same commit.**
The skill is embedded in the binary with `include_str!` and refreshed on users'
machines by `omacal skill install`, so a stale doc leaves agents using outdated
flags.

## Where to start

The codebase keeps domain decisions in pure, test-reachable modules:

- `crates/omacal-core` holds lane packing, layout, search, and recurrence.
- `crates/omacal-app/src/ui/logic/` holds pure UI state and formatting logic.
- `crates/omacal-app/src/ui/views/` and `crates/omacal-app/src/ui/overlays/`
  contain the GPUI views and overlays.
- `crates/omacal-app/src/backend/` and `crates/omacal-app/src/desktop/` handle
  sync, CLI, IPC, tray, updater, and OS integration.

## Style

- Do not run `rustfmt` across unrelated files; match the surrounding code.
- Comments explain *why* and record the constraint or incident behind a rule.
- Commit subjects use conventional-commit format (`fix(sync): ...`), and the
  body explains the change.

## Releases

Maintainers cut releases; the CI workflow embeds OAuth credentials that
contributors do not need. You never need release credentials to develop or
test changes locally.
