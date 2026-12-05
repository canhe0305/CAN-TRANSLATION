# Changelog

All notable changes to CAN Translate will be documented in this file.

## [0.1.0-m0] - 2026-12-05

### Added
- Initialized independent `CAN-TRANSLATION` repository and Rust Workspace (`can-translate-core`, `can-translate-providers`, `can-translate-cli`).
- Added product whitepaper (`WHITEPAPER.md`), execution rules (`CORTEX.md`), architecture specification (`ARCHITECTURE.md`), license register (`LICENSES.md`), and ADRs (`0001-technology-stack.md`, `0002-provider-interface.md`).
- Added external recommended model config (`config/recommended-models.json`).
- Implemented core domain types, unified error taxonomy, `TranslationProvider` trait, Ollama HTTP adapter (version, model listing, streaming chat with cancellation), and `cantranslate` CLI prototype aligned with `CAN PDF`'s `--json` `JsonEnvelope` convention.
