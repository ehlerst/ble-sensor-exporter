# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.2.0] - 2026-12-25

### Changed
- **MSRV & Toolchain:** Updated to Rust `1.101.0` across `rust-toolchain.toml`, `Cargo.toml` (`rust-version`), and `.github/workflows/release.yml`.
- **Rust 1.101.0 Optimizations:** Added per-function `#[optimize(speed)]` / `#[optimize(size)]` attributes on hot vs. cold paths and enabled `trim-paths = "all"` in `[profile.release]` for smaller, reproducible binaries.
- **CI:** Updated `actions/checkout` (`v6` → `v7.0.1`), `actions/upload-artifact` (`v6` → `v7.0.2`), and `dtolnay/rust-toolchain` (`v1`).

## [1.1.0] - 2026-12-19

### Added
- Pinned Rust toolchain to `1.100.1` via `rust-toolchain.toml`, `Cargo.toml` (`rust-version`), and `.github/workflows/release.yml`.
- Added `crates-io` publish job in `.github/workflows/release.yml` and `documentation`, `keywords`, and `categories` metadata in `Cargo.toml` for crates.io discoverability.
- GitHub Pages documentation site in `docs/` (`index.html`, `styles.css`, `sitemap.xml`, `robots.txt`, `.nojekyll`) with OpenGraph, Twitter Card, JSON-LD, and SEO metadata.
- `CHANGELOG.md` and `generate_release_notes: true` in `.github/workflows/release.yml`.

### Changed
- **MSRV & Edition:** Updated to Rust `1.100.1` and Rust Edition `2024`.
- Updated dependencies: `ureq` (`2.9.7` → `3.6.0`), `serde` (`1.0` → `1.0.230`), `serde_json` (`1.0` → `1.0.157`), and refreshed `Cargo.lock`.
- Migrated OTLP HTTP POST client call to the `ureq` 3.x API.
- **Generic defaults & examples:** Replaced host-specific OTLP hostnames, fallback hostname (`pizero` → `localhost`), and example MAC addresses with generic placeholders (`AA:BB:CC:DD:EE:FF`, `localhost`) across `src/main.rs`, `ble-sensor-exporter.default`, and `README.md`.

## [1.0.0] - 2026-06-13

### Added
- Initial Rust implementation of `ble-sensor-exporter` supporting Govee, Xiaomi Mijia (ATC/PVVX), Inkbird (IBS-TH1/IBS-TH2), and RuuviTag (RAWv2) BLE environmental sensors.
- Built-in Prometheus `/metrics` HTTP endpoint (default port `9103`) and OpenTelemetry (OTLP) HTTP JSON push.
- Autodiscovery and explicit MAC filtering with custom `-location` label mappings.
- Systemd service unit (`ble-sensor-exporter.service`), `/etc/default/ble-sensor-exporter` template, and `Makefile`.
- Multi-architecture release build matrix (`x86_64`, `arm`, `armv7`, `aarch64` GNU and MUSL targets).

[Unreleased]: https://github.com/ehlerst/ble-sensor-exporter/compare/v1.2.0...HEAD
[1.2.0]: https://github.com/ehlerst/ble-sensor-exporter/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/ehlerst/ble-sensor-exporter/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/ehlerst/ble-sensor-exporter/releases/tag/v1.0.0
