# Changelog

All notable changes to CAN Translate will be documented in this file.

## [0.1.0] - 2026-12-06

### Added
- **M3 (`can-translate-storage` + Cloud Providers)**:
  - Implemented SQLite persistence (`providers`, `models`, `translation_history`, `app_settings`) with privacy history toggle, search, delete, and clear.
  - Added `OsCredentialStore` (`keyring`) isolating OpenAI & Anthropic API keys in Windows Credential Manager / macOS Keychain.
  - Implemented `OpenAiCompatibleProvider` and `AnthropicProvider` with SSE streaming and cancellation.
- **M4 & M5 (Tauri 2 Desktop + Quick Translate)**:
  - Built lightweight Vite + React 19 + TypeScript frontend (`apps/desktop/web`, 257 kB bundle) using the CANS palette (`#ededeb` / `#fdfdfc` / `#252724` / `#3f4843`).
  - Implemented Tauri 2 frameless desktop backend (`apps/desktop/src-tauri`, `app.can.translate`) with dual-pane translation, streaming IPC channels, 6-tab Settings, History drawer, configurable global shortcut (`Ctrl+Shift+T` / `Cmd+Shift+T`), clipboard-preserving selection capture, and Quick Translate floating window.
- **M6 (Release & CI)**:
  - Added `.github/workflows/release.yml` for Windows x64 + macOS Apple Silicon/Intel automated builds and verified release binary build & launch on Windows.

## [0.1.0-m2] - 2026-12-06

### Added
- Added `can-translate-platform` crate (`windows.rs` / `macos.rs`) for host RAM, available disk space, and `MemoryTier` (`Entry8Gb` vs `High16GbPlus`) detection.
- Added streaming model download (`download_model_with_progress` with HTTP `Range` resume and cancellation) and safe model deletion (`delete_litert_model`), plus `OllamaProvider::pull_model` and `delete_model`.
- Updated `config/recommended-models.json` to schema v2 based on 7-model RTX 4080 benchmarks (`gemma-4-E2B-it.litertlm` default for 8GB+, `gemma-4-E4B-it.litertlm` for 16GB+, `translategemma:4b` optional).
- Implemented `cantranslate mcp` JSON-RPC 2.0 (`2024-11-05`) stdio server aligned with `CAN PDF`, exposing `translate_health`, `translate_list_models`, `translate_detect_language`, and `translate_text`.

## [0.1.0-litert-ffi] - 2026-12-05

### Added
- Implemented pure Rust `LiteRtProvider` (`crates/can-translate-providers/src/litert.rs`) over official LiteRT-LM C ABI `1.1.0` (`libloading`), supporting lazy engine caching, VRAM release on drop/model switch, async streaming callback bridging, and cooperative cancellation (`litert_lm_conversation_cancel_process`).
- Added `ProviderKind::LiteRt` to `can-translate-core` and updated `PromptBuilder` to include an explicit user-turn translation directive for reliable small-model instruction adherence.
- Wired `cantranslate` CLI to default to `litert` while retaining `--provider ollama`, verified live on Windows 11 + RTX 4080 with `gemma-4-E2B-it.litertlm` (27/27 workspace tests passing).

## [0.1.0-m1] - 2026-12-05

### Added
- Completed `can-translate-core` Translation Core with zero UI dependencies:
  - Lightweight local language detection (`language.rs`) distinguishing Simplified vs Traditional Chinese, Japanese, Korean, French, German, Spanish, English, with short-text fallback and manual override.
  - Non-translatable span protector (`protect.rs`) for fenced code, display/inline LaTeX math, inline code, and URLs, plus streaming placeholder restoration across chunk boundaries.
  - Full 10-rule Prompt Builder (`prompt.rs`) supporting all 5 `TranslationMode`s and bounded `TranslationContext` (`None` / `UserContext` / `PreviousText`).
  - Output normalization (`normalize.rs`) and paragraph-preserving segmentation (`segment.rs`) with `MAX_INPUT_CHARS` resource guard.
  - `TranslationService` trait and `DefaultTranslationService` (`service.rs`) with Local-first enforcement, cooperative cancellation, pure-code short-circuiting, and `RedactedLogSummary` log redaction.
- Wired `cantranslate translate` CLI command through `DefaultTranslationService`.
- Added 20 core unit & integration tests (23 workspace tests total) plus live Ollama end-to-end verification.

## [0.1.0-m0] - 2026-12-05

### Added
- Initialized independent `CAN-TRANSLATION` repository and Rust Workspace (`can-translate-core`, `can-translate-providers`, `can-translate-cli`).
- Added product whitepaper (`WHITEPAPER.md`), execution rules (`CORTEX.md`), architecture specification (`ARCHITECTURE.md`), license register (`LICENSES.md`), and ADRs (`0001-technology-stack.md`, `0002-provider-interface.md`).
- Added external recommended model config (`config/recommended-models.json`).
- Implemented core domain types, unified error taxonomy, `TranslationProvider` trait, Ollama HTTP adapter (version, model listing, streaming chat with cancellation), and `cantranslate` CLI prototype aligned with `CAN PDF`'s `--json` `JsonEnvelope` convention.
