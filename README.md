# RustRGB
Native Windows RGB control, written in Rust. **Early public preview (0.1.0)**, not a finished hardware replacement or certified release.

RustRGB Studio uses egui/eframe (Glow and AccessKit) and an asynchronous hardware core. No Electron or WebView. It provides color editing, presets, editable draft profiles, manual device scanning, and guarded explicit Apply/Stop actions.

## Supported scope
- MSI Mystic Light MS_7D99 (B760M Gaming Plus) and HyperX Alloy Origins Core: uniform color and supported USB effects through a separate official OpenRGB portable backend.
- A separately authorized Govee H6047 desk light: LAN static RGB/brightness only; no discovery-based authorization.
- Screen Ambience: experimental primary-monitor uniform USB lighting at most 5 Hz, locally analyzed colors, brightness limit and smoothing. No per-key/spatial LED mapping; no Govee or All-three screen effects.

The earlier private RustRGB build was physically verified on all three intended devices. The new Studio/Ambience integration passed offline tests but has **not** completed user-present native capture or physical-light acceptance. Do not assume other devices or setups work.

## Privacy
Preview is inert: no hardware controller, LAN, capture or real profile files. Live is explicit, starts inert, and requires manual Connect and Scan. Screen Ambience requires separate informed Apply confirmation. Capture processes temporary low-resolution primary-display pixels locally, never saves or transmits images, and sends only the resulting uniform RGB to selected USB devices via the local SDK. Stop cancels further capture/sends (last color may remain); capture stops when a protected/unavailable state is detected. Session/display state is checked around samples, so very brief transitions between checks could be missed; this native feature remains experimental. No startup capture, background device takeover or externally accessible SDK listener.

Never run live alongside other RGB controllers. See [Studio guide](studio/README.md) and [core integration notes](core/INTEGRATION.md). No private bindings, profiles, logs, credentials or binaries are included. Authorize a local device only with its owner's permission. Keep local configurations out of Git.

## Build and safe tests
Use a current Rust stable toolchain with a Windows x86_64 target. Tested on GNU Windows with Rust 1.101.0; the local development build required GNU as/dlltool. Install the normal required build tools for your chosen target; no tools are bundled.

    cargo build --manifest-path studio/Cargo.toml --release --locked
    cargo test --manifest-path core/Cargo.toml --release --locked
    cargo test --manifest-path studio/Cargo.toml --release --locked

Default execution opens preview. The separate --live flag is experimental and for user-present testing only. Ignored tests are explicit manual hardware/backend fixture checks; do not run them casually.

## Licensing
Original RustRGB code: MIT ([LICENSE](LICENSE)). Dependency licenses and notices: [studio/THIRD_PARTY_NOTICES.md](studio/THIRD_PARTY_NOTICES.md) and studio/third-party-licenses. Inter fonts and modified named instances: OFL 1.1 (studio/assets/Inter-OFL.txt and FONT-NOTICE.md). OpenRGB is a separate GPL-licensed external application reached through its documented local SDK; it is not bundled or linked into RustRGB. Download only from https://openrgb.org/ or https://github.com/CalcProgrammer1/OpenRGB. Binary redistribution requires corresponding license compliance. This repository ships source and permitted font assets only.