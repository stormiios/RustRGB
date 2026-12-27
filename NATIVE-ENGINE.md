# Native engine preview

This experimental feature is an inert demo and protocol-validation foundation, not a working replacement for the current OpenRGB-backed live mode. All three model profiles are illustrative, not discovered hardware. The native engine does not expose a production physical permit; it cannot enumerate/open HID devices, discover or control LAN lights, start capture, or send physical RGB frames. No OpenRGB process or SDK is required for the demo. The same executable still includes the separate existing legacy live mode.

Build and open the demo on Windows:

    cargo build --manifest-path studio/Cargo.toml --release --locked --features native-engine
    studio\target\release\rustrgb-studio-ambience.exe --native-preview

Explicit native preview takes precedence over --live. With no flag, Studio opens its normal UI preview. Do not use --live expecting native hardware control.

| Model profile | Current implementation | Physical native status |
| --- | --- | --- |
| MSI MS-7D99 | Logical 1 + 60 + 60 RGB group validation; not a physical LED-count measurement | Unsupported; no vendor packet encoder or write path |
| HyperX Alloy Origins Core | Independent standard LampArray and model-specific mock packet planners | HOLD; exact descriptor, firmware variant, lighting ownership, complete key/auxiliary map and cadence unverified |
| Govee H6047 | One logical uniform static color; guarded adapter to existing desk-only LAN implementation | HOLD; unreachable without physical permit, no dynamic effects |

The previous confirmed hardware control used a separate OpenRGB runtime for USB and a separately authorized desk-light LAN path; that does not prove native hardware control. No actual descriptor, approved device binding, profile, private network address, or binary is included here.

Safe offline tests:

    cargo test --manifest-path core/Cargo.toml --release --locked --features native-engine
    cargo test --manifest-path studio/Cargo.toml --release --locked --features native-engine

Do not run ignored hardware/fixture tests casually. No physical tests were performed in this preview. Testing synthetic report construction is not evidence that sending such a report to a real device is safe or effective. Future hardware acceptance must be owner-present, exact-model/descriptor bound, with competing controllers closed normally, no guessed vendor commands, and an explicitly verified volatile output/recovery path. See [MSI notes](NATIVE-MSI.md) and [HyperX notes](NATIVE-HYPERX.md).

The new module implementations are original Rust, with standards and published protocol facts identified in the model notes. The separate OpenRGB reference project is GPL-licensed; no source implementation, physical key map, vendor plugin, or binary from it is included. Existing dependency notices and license terms remain unchanged.
