# CAN TRANSLATE — Handoff

**Updated**: 2026-12-23 · Branch `main` · Workspace `~/Developer/GitHub/CAN SERIES/CAN-TRANSLATION` (index: [../AGENTS.md](../AGENTS.md))

Read [AGENTS.md](AGENTS.md) first for security rules, `can-protocol` sharing constraints, and single-model LiteRT-LM architecture.

## Current Installed State

- `/Applications/CAN TRANSLATE.app` is upgraded from `0.1.2` to **`0.1.3`** (`app.can.translate`), signed ad-hoc (`codesign --verify --deep --strict`), and registered with LaunchServices.
- Bundle contains freshly built `can-translate` and `cantranslate` binaries, unified `icon.icns`, `liblitert-lm.dylib`, and `README.txt`.
- Icons in `apps/desktop/src-tauri/icons/` and `can-series-web/can-series-icons/CAN TRANSLATE/` were unified onto the standard macOS `824×824` (`r=185`) rounded-rect template with the `#FCFCFD` → `#E3E7EC` vertical studio gradient, subtle inner rim, and soft drop shadow (existing blue-metal / green-moss sculpture preserved).

## Dependency & Cache Hygiene

- Cross-repo consumer: `../CAN-RELATE/runtime/crates/can-contracts` depends on `crates/can-protocol` by relative path. After changing `can-protocol`, run `cargo check --offline --workspace` in `../CAN-RELATE/runtime` too (never run `cargo fmt --all` from `CAN-RELATE/runtime`).
- Removed duplicate explicit `aarch64-apple-darwin` target folders (`target/aarch64-apple-darwin` + `apps/desktop/src-tauri/target/aarch64-apple-darwin`, ~1.13 GB) and staged `.app` bundles inside `apps/desktop/src-tauri/target/release/bundle/macos/`.
- Active `target/` and `apps/desktop/src-tauri/target/` carry `.metadata_never_index`. Global `~/.cargo/config.toml` enables `sccache 0.20.1` (`~/Library/Caches/Mozilla.sccache`, `20 GiB` LRU cap) and `[profile.dev]` (`debug = "line-tables-only"`, `[profile.dev.package."*"] debug = false`). In sandboxed shells where `sccache` returns `Operation not permitted`, prefix commands with `RUSTC_WRAPPER=""`.
- Remaining `target/debug/` (2.0 GB) and `apps/desktop/src-tauri/target/debug/` (5.3 GB) are pre-change full-debug dev caches (the installed app uses `release`); safe to leave or rebuild under `sccache` when reclaiming space.

## Verification & Open Items

- `cargo build --offline --release` succeeded for both `can-translate` and `can-translate-cli`; `cargo check --offline -p can-protocol` verified live `sccache` writes.
- Known debt (unchanged): `serve.rs` and `ecosystem_bridge.rs` still maintain separate `handle_connection` routing tables.
- Recent local commit: `619da61` (`AGENTS.md`). Nothing pushed to remote.
