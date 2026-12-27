# RustRGB
Native Windows RGB control, written in Rust. **Early public preview (0.1.0)**, not a finished hardware replacement or certified release.

RustRGB Studio uses egui/eframe (Glow and AccessKit) and an asynchronous hardware core. No Electron or WebView. It provides color editing, presets, editable draft profiles, manual device scanning, and guarded explicit Apply/Stop actions.

## Supported scope
- MSI Mystic Light MS_7D99 (B760M Gaming Plus) and HyperX Alloy Origins Core: uniform color and supported USB effects through a separate official OpenRGB portable backend.
- A separately authorized Govee H6047 desk light: LAN static RGB/brightness only; no discovery-based authorization.
- Screen Ambience 2.0: experimental primary-monitor spatial USB lighting. Arrange rectangular device regions by dragging, resizing or rotating; map each exact SDK LED index or explicitly assign a zone group to one point. A validated keyboard matrix may suggest positions, but the owner must confirm the complete mapping. Uniform USB mode remains available. No Govee or All-three screen effects.
- Album Ambience: experimental native Spotify cover-color lighting for calibrated MSI/HyperX/Both USB. Extracts three representative colors from the current local Windows media-session thumbnail and creates slow gradients. If the same authorized Playing session reports a cover/track metadata change, the effect waits for a freshly read thumbnail (no stale sends), then crossfades if the palette changes. Unsupported sources, missing/invalid covers, a timeout, playback/session changes or Stop end the effect; explicit Apply is required again. No Govee or All-three album effects.

The earlier private RustRGB build was physically verified on all three intended devices. The new Studio/Spatial and Album Ambience integration passed offline tests but has **not** completed user-present native screen capture, native Spotify-thumbnail access, physical LED-order mapping or physical-light acceptance. Do not assume other devices or setups work.

Spatial mode offers a requested 15–30 FPS setting; the experimental output path is deliberately limited to **at most 5 Hz**, and may be slower. Native capture has a technical 30 Hz start ceiling, not measured throughput. The current spatial runtime also obeys the conservative 5 Hz output cadence. The screen layout canvas uses synthetic colors; Album Ambience shows only the computed palette, not cover artwork. Calibrations are in-memory draft state, not saved physical measurements. Album Ambience also observes the 5 Hz output cap and a hard 70% intensity limit; gradual palette transitions target roughly four seconds and may take longer at slower update cadence.

## Privacy
Preview is inert: no hardware controller, LAN, capture or real profile files. Live is explicit, starts inert, and requires manual Connect and Scan. Screen and Album Ambience each require separate informed Apply confirmation. Capture processes temporary low-resolution primary-display pixels locally, never saves or transmits images, and sends only computed RGB vectors (or a uniform RGB value) to selected USB devices via the local SDK. Stop cancels further capture/sends (last color may remain); capture stops when a protected/unavailable state is detected. Session/display state is checked before and after samples and immediately before writes; a hidden local session/display event watcher latches transitions, but OS notification latency means very brief changes may still be missed. An in-flight capture/write cannot be undone. Native capture remains experimental. No startup capture, background device takeover or externally accessible SDK listener.

Album Ambience uses a strictly recognized current native Spotify session exposed by Windows. RustRGB asks the OS only for its current artwork thumbnail, not track titles, artist, lyrics, audio, account data or timeline. It performs no Spotify login, browser automation, Spotify API or external artwork fetch. Thumbnail processing is local and bounded; artwork and private metadata are not displayed, saved, logged or uploaded, only derived lighting colors are used. Windows may not expose a supported thumbnail, and notifications/provider data are not instantaneous; actual native compatibility remains unverified. During same-session cover changes, stale palette writes are blocked while waiting for a fresh cover; last physical color may remain. Playback/session changes, lock, timeout and errors stop rather than auto-resume.

Never run live alongside competing RGB controllers; only the separately verified external OpenRGB backend is expected. See [Studio guide](studio/README.md) and [core integration notes](core/INTEGRATION.md). No private bindings, profiles, logs, credentials or binaries are included. Authorize a local device only with its owner's permission. Keep local configurations out of Git.

## Build and safe tests
Use a current Rust stable toolchain with a Windows x86_64 target. Tested on GNU Windows with Rust 1.101.0; the local development build required GNU as/dlltool. Install the normal required build tools for your chosen target; no tools are bundled.

    cargo build --manifest-path studio/Cargo.toml --release --locked
    cargo test --manifest-path core/Cargo.toml --release --locked
    cargo test --manifest-path studio/Cargo.toml --release --locked

Default execution opens preview. The separate --live flag is experimental and for user-present testing only. Ignored tests are explicit manual hardware/backend fixture checks; do not run them casually.

## Licensing
Original RustRGB code: MIT ([LICENSE](LICENSE)). Dependency licenses and notices: [studio/THIRD_PARTY_NOTICES.md](studio/THIRD_PARTY_NOTICES.md) and studio/third-party-licenses. Inter fonts and modified named instances: OFL 1.1 (studio/assets/Inter-OFL.txt and FONT-NOTICE.md). OpenRGB is a separate GPL-licensed external application reached through its documented local SDK; it is not bundled or linked into RustRGB. Download only from https://openrgb.org/ or https://github.com/CalcProgrammer1/OpenRGB. Binary redistribution requires corresponding license compliance. This repository ships source and permitted font assets only. See [Album dependency audit](ALBUM-DEPENDENCIES.md) for the local Windows media/Image dependency closure.