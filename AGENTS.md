# AGENTS.md — CAN Translate

> **CAN Ecosystem Member (`can-translate`)** · Local-first, provider-independent AI translation engine, desktop app, CLI, and MCP server designed to interoperate seamlessly with sibling apps (**CAN PDF**, **CAN Word**).
> Machine-readable capability descriptor: [`can-manifest.json`](./can-manifest.json)

---

## 1. 30-Second Agent Quick-Start (Calling CAN Translate)

Other agents and CAN Suite apps should integrate via **MCP stdio** (preferred for tool-using agents) or **CLI `--json` / stdin piping** (preferred for shell pipelines with `canpdf` / `canword`).

### A. MCP Server (`JSON-RPC 2.0`, protocol `2024-11-05`)
```bash
cantranslate --models-dir <path-to-models> mcp
```
Exposed MCP tools (`crates/can-translate-cli/src/mcp.rs`):
| Tool | Required Args | Optional Args | Purpose |
| :--- | :--- | :--- | :--- |
| `translate_health` | — | — | Check LiteRT-LM / Ollama status & host RAM/disk tier |
| `translate_list_models` | — | `providerId` (`litert` \| `ollama`) | List installed local models |
| `translate_detect_language` | `text` | — | Fast offline language detection (distinguishes `zh-CN` vs `zh-TW`) |
| `translate_text` | `text`, `targetLanguage` | `sourceLanguage` (`auto`), `mode`, `context`, `providerId`, `modelId` | Faithful local translation with placeholder protection |

### B. CLI & Inter-App Piping (`canpdf` / `canword` → `cantranslate`)
All CLI commands accept `--json` and emit the unified CAN Suite envelope:
```json
{ "ok": true, "command": "translate", "data": { ... } }
```
Common invocations:
```powershell
# Health & installed models
cantranslate --json --models-dir <dir> detect

# Direct text translation
cantranslate --json --models-dir <dir> translate --to zh-CN --mode technical "Zero-copy IPC pipeline"

# Pipe from CAN PDF or CAN WORD via stdin
canpdf text paper.pdf --pages 1-2 | cantranslate --models-dir <dir> translate --to zh-CN --mode academic
canword text document.docx | cantranslate --models-dir <dir> translate --to en --mode natural
```
Supported `--mode` values: `faithful` (default), `natural`, `academic`, `technical`, `literal`.

---

## 2. Repository & Crate Map

```text
CAN-TRANSLATION/
├── can-manifest.json                  # Machine-readable CAN Ecosystem manifest
├── AGENTS.md                          # This file (fast onboarding for coding & orchestrator agents)
├── README.md                          # User-facing overview & download/build guide
├── ARCHITECTURE.md                    # System architecture & CAN Suite interface contracts
├── WHITEPAPER.md                      # Product design & engineering philosophy
├── config/recommended-models.json     # Curated local .litertlm / Ollama model catalog
├── crates/
│   ├── can-protocol/                  # CAN SERIES shared contract (manifest/lease/envelope/errors/CORS+Host guards). Also used by CAN HUB — see §4.1
│   ├── can-translate-http/            # Shared HTTP parsing/response/token/OpenAI helpers for both local servers — see §4.2
│   ├── can-translate-core/            # Pure Rust domain types, Language detection, Prompt/Protection, TranslationService (zero UI deps)
│   ├── can-translate-providers/       # Provider adapters: LiteRT-LM C ABI (GPU/CPU + audio), Ollama, OpenAI-compatible (DeepSeek/GLM/OpenAI/OpenRouter), Anthropic
│   ├── can-translate-storage/         # Local SQLite (settings & history) + OS Credential Store (keyring v3)
│   ├── can-translate-platform/        # Host RAM/CPU/disk capability detection
│   └── can-translate-cli/             # `cantranslate` CLI + `cantranslate mcp` stdio server
└── apps/desktop/
    ├── src-tauri/                     # Tauri 2 Rust shell (tray, shortcuts, Win32 Screenshot OCR, WASAPI live audio, portable mode)
    └── web/                           # React 19 + Vite + TypeScript UI (MainWindow, QuickWindow, SnipWindow, SubtitleWindow, SettingsModal)
```

---

## 3. Data, Secrets & Runtime Paths

- **Standard Install Data Dir**:
  - Windows: `%APPDATA%\app.can.translate\` (`can-translate.db`, `models/`, `litert-cache/`)
  - macOS: `~/Library/Application Support/app.can.translate/`
- **Windows Portable Mode**: Place an empty `portable` (or `portable.txt`) file next to `can-translate.exe` → all app data (`can-translate.db`, `models/`, `litert-cache/`) automatically relocates to `<exe_dir>\data\`.
- **Models Directory Override**: Set `CAN_TRANSLATE_MODELS_DIR` env var (desktop) or pass `--models-dir` (CLI/MCP).
- **Manual Local Model Placement (Offline / Pre-downloaded `.litertlm`)**:
  - If an agent or user manually downloads `.litertlm` models (e.g. from ModelScope or HuggingFace), place them directly into:
    - **macOS**: `~/Library/Application Support/app.can.translate/models/`
    - **Windows (Standard)**: `%APPDATA%\app.can.translate\models\`
    - **Windows (Portable)**: `<exe_dir>\data\models\`
  - Expected filenames: `gemma-4-E2B-it.litertlm` (default) or `gemma-4-E4B-it.litertlm` (16 GB+ RAM).
  - After placing files manually, click **「设置 → 模型 → 刷新模型」** in the desktop app (or call `translate_list_models` / `cantranslate detect`) to detect them immediately without re-downloading.
- **API Keys**: Stored **exclusively** in OS Credential Manager (`keyring` v3 with `windows-native` / `apple-native`). Never written to plaintext files or the git repo.

---

## 4. Architectural Invariants (Do Not Break)

1. **Single-Model Local Architecture**: Local text translation AND live simultaneous interpretation both run on `Gemma 4 E2B` (`gemma-4-E2B-it.litertlm`) via LiteRT-LM C ABI. **Never add a second local ASR model** (e.g. Whisper/Zipformer/sherpa-onnx).
2. **Tauri 2 Windows Deadlock Guard**: Never call `WebviewWindowBuilder::new(...).build()` synchronously inside a `#[tauri::command]`, `run_on_main_thread`, or tray callback on Windows — always spawn an `async` command or background task.
3. **Keyring Native Features**: Root `Cargo.toml` must keep `keyring = { version = "3", features = ["windows-native", "apple-native"] }`; without native features, keys are silently dropped on exit.
4. **Strict Verify-Before-Save for Cloud APIs**: Never persist or activate a cloud API profile until an ephemeral `/chat/completions` (or Anthropic) probe succeeds.
5. **Icon Rebuild Trigger**: `apps/desktop/src-tauri/build.rs` emits `cargo:rerun-if-changed=icons/...` so icon updates always recompile `resource.lib`.
6. **Clean Git Hygiene**: Never commit local model binaries, `dist/`, `target/`, `runtime/`, or internal scratch/test logs.

### 4.1 `can-protocol` is shared with CAN HUB

`crates/can-protocol` is the **single source of truth** for `AppManifest`, `RuntimeLease`, `DataPolicy`, `CanError` / `ErrorCode`, `CanEnvelope` and `canonical_capability()`. The runtime inside `../CAN-RELATE/runtime` depends on it by relative path (`CAN-RELATE/runtime/crates/can-contracts` re-exports these types).

- Dependencies stay `serde` / `serde_json` only (enforced by test `stays_dependency_light`).
- New fields must be optional (`#[serde(default)]`, and `skip_serializing_if` so older readers see unchanged files).
- After changing it, also run `cargo test --offline --workspace` in `../CAN-RELATE/runtime` if that repo is present.
- Capability names follow `CAN-RELATE/runtime/docs/series/CAPABILITIES.md`; legacy names (`translate`, `detect`, `screenshot_ocr`, …) are mapped by `canonical_capability()`.
- Do not run `cargo fmt --all` from `CAN-RELATE/runtime`; it reformats this whole workspace through the path dependency.

### 4.2 Local HTTP service security model (`serve.rs` and `ecosystem_bridge.rs`)

Both HTTP servers (CLI `cantranslate serve` and the desktop loopback bridge) must keep these rules. Security helpers live in `can-protocol`; request parsing, response writing, token checks (`token_matches`) and the OpenAI-compatible helpers live in `crates/can-translate-http`.

1. **CORS allowlist, never `*`**: `cors_response_headers(origin)` only answers Tauri WebViews (`tauri://localhost`, `http(s)://tauri.localhost`), the official extension (`chrome-extension://hodhmahfbnkcfhiiacbdkpbhoodpjicd`) and loopback pages. Other origins get no CORS headers.
2. **Host header guard (DNS rebinding)**: `is_allowed_host_header()` accepts IP literals, `localhost`, `*.ts.net` and single-label MagicDNS names; anything else gets `403`.
3. **Health without token is minimal**: unauthenticated `/v1/health` returns `HealthApiResponse::minimal()` (only `id`, `protocol`, `ready`). Version/provider/model/capabilities need a token. `/v1/capabilities` requires a token. Clients that have a token (native host uses the lease token, the extension uses its configured key) should send it.
4. **Local API key lives in the OS keychain** (service `app.can.translate`, account `local-api-key`), cached in memory. Older SQLite values (`local_api.key`) are migrated on first read and cleared; SQLite is only a fallback if the keychain is unavailable.
5. **No `0.0.0.0`**: CLI `serve` refuses wildcard binds (`is_wildcard_bind`). Desktop `network` mode listens on `127.0.0.1` **plus** this machine's Tailscale IP (same port); loopback is always served so the extension, native host and CAN HUB keep working.

6. **Empty keys never authenticate**: `token_matches` rejects empty provided or configured keys; CLI `serve --api-key ""` generates a random key instead of disabling auth.

Known debt: the low-level HTTP code is shared (`can-translate-http`), but routing is still written twice (`handle_connection` in both servers) because their state differs (CLI `ServerState` vs desktop `AppHandle`). When adding or changing a route, change both.

---

## 5. Build, Test & Release Commands

```powershell
# Unit tests (all Rust crates)
cargo test --workspace

# Fast frontend build
cd apps/desktop/web; npm run build

# Fast incremental desktop check / Debug build (avoid slow LTO during iteration)
cd apps/desktop/src-tauri; cargo check --features custom-protocol

# Production Release build (Windows/macOS, with embedded frontend)
cd apps/desktop/src-tauri; cargo build --release --features custom-protocol

# Trigger GitHub Actions Release (Win Setup .exe + Win Portable .zip + macOS arm64/x64 .dmg)
git tag v0.x.y; git push origin v0.x.y
```

---

## 6. Local Dependencies & Shared Caches

- **Workspace index**: See [../AGENTS.md](../AGENTS.md).
- **Rust build caches**: Workspace CLI/libs build in `target/`; desktop app builds in `apps/desktop/src-tauri/target/`. Both carry `.metadata_never_index` (do not delete or run `cargo clean`). Duplicate explicit `aarch64-apple-darwin` target folders were removed; use the host default target on Apple Silicon.
- **Global compiler cache**: `~/.cargo/config.toml` enables `sccache` (`~/Library/Caches/Mozilla.sccache`, `20 GiB` LRU cap) and `[profile.dev]` (`debug = "line-tables-only"`, `[profile.dev.package."*"] debug = false`). In sandboxed shells where `sccache` returns `Operation not permitted`, prefix commands with `RUSTC_WRAPPER=""`. Cargo registry lives in `~/.cargo/registry`.
- **Frontend dependencies**: `npm` under `apps/desktop/web/node_modules/`.
- **Cross-repo consumer**: `../CAN-RELATE/runtime/crates/can-contracts` path-depends on `crates/can-protocol`.
- **Bundle cleanup**: After installing `/Applications/CAN TRANSLATE.app` (`can-translate`, `cantranslate`, `icon.icns`, `liblitert-lm.dylib`, `README.txt`), remove staged `.app` bundles inside `apps/desktop/src-tauri/target/.../bundle/macos/` to avoid duplicate Spotlight/LaunchServices entries.
