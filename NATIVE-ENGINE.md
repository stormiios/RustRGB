# Native engine preview

There are two native-engine modes. The inert demo remains a protocol-validation foundation, not a working USB replacement. Its three model profiles are illustrative, not discovered hardware. The separate experimental Govee-only mode supports explicit desk-light scanning and guarded static Apply without OpenRGB. Native physical USB authority is still unavailable; no native screen or media capture, per-LED streaming, or other models. Neither the native demo nor native Govee mode uses the OpenRGB SDK. The same executable still includes the separate existing legacy live mode.

Build and open the demo on Windows:

    cargo build --manifest-path studio/Cargo.toml --release --locked --features native-engine
    studio\target\release\rustrgb-studio-ambience.exe --native-preview

Explicit preview flags take precedence over --native-live and --live. --native-live takes precedence over --live. With no flag, Studio opens its normal UI preview. Do not use --live expecting native hardware control.

| Model profile | Current implementation | Physical native status |
| --- | --- | --- |
| MSI MS-7D99 | Logical 1 + 60 + 60 RGB group validation; not a physical LED-count measurement | Unsupported; no vendor packet encoder or write path |
| HyperX Alloy Origins Core | Independent standard LampArray and model-specific mock packet planners | HOLD; exact descriptor, firmware variant, lighting ownership, complete key/auxiliary map and cadence unverified |
| Govee H6047 | One logical uniform static color; independent guarded desk-only LAN adapter | One H6047 static color/brightness change verified in earlier build; diagnostic build not physically tested; no dynamic effects |

Earlier USB control used a separate OpenRGB runtime and does not prove native USB hardware control. In a later owner-present trial, the independent native Govee mode read the approved H6047 status with OpenRGB closed, sent one explicitly confirmed static RGB/brightness change, and a fresh readback plus owner visual confirmation agreed. A first Apply attempt was unsuccessful and left the prior observed state unchanged; the cause was not established. The subsequent source adds bounded, nonidentifying failure phases and distinguishes pre-send rejection from possible partial sends. This diagnostic build has automated acceptance only; no new physical trial has been performed. No actual descriptor, approved device binding, profile, private network address, or binary is included here.

## Experimental native Govee-only mode

    studio\target\release\rustrgb-studio-ambience.exe --native-live

Launch is inert except for the per-session application singleton. Close competing controllers manually first, including the legacy OpenRGB-backed RustRGB instance and OpenRGB. The operator must have an already approved desk-light identity in a protected adjacent local binding file (govee-desk-device.txt); keep it private. The binding must be a local fixed-drive regular file with no reparse points in its path or additional hard links. Its owner must be the current user, with a protected DACL containing only explicit ordinary non-inherited access allowances for trusted owner/SYSTEM/administrators. No public binding or automatic enrollment is supplied. Do not broaden approval based on LAN discovery.

Explicit Scan sends local discovery and read-only status requests, retains only the one exact approved H6047, and reports its historical observed status. Scan must find it already on. A new static Apply requires explicit confirmation of the frozen RGB and brightness (1–100%), a recent scan, and revalidation of the same identity/address, current unlocked local session, freshness, binding and absence of known competing writers. No automatic power-on, streaming, retry, remote access, or USB control. Exclusive local UDP port ownership and per-datagram checks reduce conflicting writes; the LAN protocol does not cryptographically authenticate the lamp or acknowledge applied colors. Use only on a trusted LAN. Scan may reveal other lamps to the in-memory discovery parser, but they are never authorized for static commands.

Stop cancels outstanding authority; a last or partial color may remain because sent UDP datagrams cannot be recalled. Success means bounded datagrams sent, not confirmed light output. Displayed RGB/brightness remain historical scan observations, not a requested color falsely presented as confirmed. Any failure or expired authorization requires a new Scan. Local session and cancellation are checked throughout operations; in-flight packets and OS notification latency remain limitations. Native static control was physically confirmed on one approved H6047 in the earlier build. That test is not evidence of support for other devices, lighting effects or environments, and the newer diagnostic build awaits separate owner-present validation.
Safe offline tests:

    cargo test --manifest-path core/Cargo.toml --release --locked --features native-engine
    cargo test --manifest-path studio/Cargo.toml --release --locked --features native-engine

The diagnostic source passed 134 core/integration tests and 21 Studio tests (155 total); five manual fixture tests were ignored. Do not run ignored hardware/fixture tests casually. No hardware operation was performed by the diagnostic build test suite. Testing synthetic report construction is not evidence that sending such a report to a real device is safe or effective. Future hardware acceptance must be owner-present, exact-model/descriptor bound, with competing controllers closed normally, no guessed vendor commands, and an explicitly verified volatile output/recovery path. See [MSI notes](NATIVE-MSI.md) and [HyperX notes](NATIVE-HYPERX.md).

The new module implementations are original Rust, with standards and published protocol facts identified in the model notes. The separate OpenRGB reference project is GPL-licensed; no source implementation, physical key map, vendor plugin, or binary from it is included. Existing dependency notices and license terms remain unchanged.
