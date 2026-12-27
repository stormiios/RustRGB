# Native MSI: independent Rust engine, exact board gate

## Established facts

- MSI B760M GAMING PLUS WIFI, prior tested device MS-7D99, USB VID/PID 1462:7D99.
- The official motherboard specifications and manual establish one conventional RGB header and two addressable V2 RGB headers. Hardware voltage/connector rules must never be changed by an application.
- Prior owner-verified color control used a logical frame of 1 + 60 + 60 LEDs. The two 60 values are a historical software calibration, not the actual physical strip LED count.
- That prior test used OpenRGB, not this new independent native implementation. It does not establish native on-wire command order, report IDs, safety, or firmware compatibility.

The standalone MSI module validates exact logical identity and geometry, splits RGB frame values into three logical groups, and rejects every attempted physical send as unsupported. The tests are pure in-memory. No speculative packet, vendor SDK binary, DLL, OpenRGB source or proprietary plugin is incorporated.

## Why direct physical output is HOLD

MSI publicly documents the high-level Mystic Light SDK; its own developer guide states that MSI Mystic Light-related applications must be installed before using SDK functions. This isn't a self-contained implementation and does not publish the precise USB HID packet format or the volatile-only semantics of the exact 1462:7D99 board. Microsoft's published HID API can obtain report capabilities and lengths but cannot explain proprietary vendor usages or distinguish transient LED changes from non-lighting, flash or configuration commands. A previously observed controller-family label is not a protocol specification.

No confirmed official standard HID LampArray capability for this exact unit is established here. Do not infer it from words such as Mystic Light, Direct, HID, or 185-byte. Report size alone does not authorize any command. No native report was created and no HID device has been opened.

## Owner-present acceptance gates before implementation

1. Close competing RGB controllers normally and verify no concurrent writer. Keep existing working RGB version untouched until independent candidate acceptance.
2. With separate permission, enumerate only the exact Windows HID collection via read-only metadata; verify VID/PID, firmware/interface/usage page, actual report descriptor or validated preparsed capability metadata, report IDs and lengths. Not generic I2C/SMBus or unknown USB scanning. Do not transmit vendor control reports merely to probe.
3. Establish a documented, independently implementable volatile RGB-only command specification for this exact device revision, with no firmware/EEPROM writes, flash, controller configuration, fan/pump operations, driver changes or elevated access. If exact protocol remains unclear, retain HOLD. A native standard HID LampArray implementation is an option only if the actual collection and standard usages are proven compatible, including autonomous mode behavior.
4. Implement from that reviewed factual specification; validate strict bounds and exact report identity/length and maintain a cancellation/competing-writer gate. Unit-test with recorded specifications or synthetic mock transport, including unsupported/malformed identity and no-send paths.
5. Owner explicitly approves a single low-brightness temporary lighting test on one exact target only. Observe physical behavior, disconnect/reconnect, Stop, conflict prevention, logical zone ordering and geometry. Do not guess physical LED counts or enable spatial effects until calibration is validated. If any unexpected behavior occurs, stop; retain prior fallback.

This module does not use OpenRGB and does not falsely imply the native motherboard works. The result is deliberate, fail-closed preparation while exact safe protocol evidence is missing.

## Primary references

- MSI motherboard specifications: https://www.msi.com/Motherboard/B760M-GAMING-PLUS-WIFI/Specification
- MSI motherboard manual: https://download.msi.com/archive/mnu_exe/mb/B760MGAMINGPLUSWIFI_EN.pdf
- MSI Mystic Light SDK: https://storage-asset.msi.com/files/pdf/Mystic_Light_Software_Development_Kit.pdf
- Microsoft HID API overview: https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/introduction-to-hid-concepts
- Microsoft preparsed data: https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/obtaining-preparsed-data
- Microsoft HidD_GetPreparsedData: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/hidsdi/nf-hidsdi-hidd_getpreparseddata

## Follow-up: 0x53-only handoff

Independent review of the exact OpenRGB 1.1 release source (8e16de27858cf2be6af54a33ce003df74cb9fd3e) establishes several implementation facts, not a manufacturer-issued protocol specification. Its 185-byte-family controller reads a feature report containing settings. The driver can infer Direct mode from an on-board effect field in that data. Its separate software flag for per-LED configuration starts false and is set only after a successful mode/configuration feature write. On its first per-LED update the driver explicitly reruns that configuration if the flag is false. A read-only snapshot therefore does not reproduce the upstream writer's tested startup path. The Direct mode flag does not authenticate firmware, all channel selectors, or the controller's continuing state.

The implementation uses a 725-byte per-LED feature report (240 RGB triples and a five-byte prefix); for separate ARGB groups it uses distinct header values, a delay between reports, and a final combined group containing conventional RGB. It initializes unused color entries to black. These are observations of the reference implementation, not independently confirmed behavior for this specific board revision. The combined group's conventional RGB position depends on other board zones; a USB-ID match and prior logical sizes alone do not prove the current physical mapping. The 185-byte settings report has a flash-persistence flag and is intentionally never written by this module. No vendor specification confirms the entire 725-byte command is volatile-only for every revision or guarantees a safe 0x53-only transition/recovery without a settings write.

The OpenRGB controller credits the ISC-licensed Mystic Why prototype. Its own author warns of prior RGB controller damage, limited testing on older MSI models (not MS-7D99), and lighting that may remain stuck after abnormal closure until a different mode/settings packet is sent. This is a concrete reason not to assume a live handoff or a stop/recovery path is harmless. Official MSI documentation has not supplied an exact low-level safe protocol for this revision.

**Decision:** keep the current mock logical frame only. Do not add a deployable 725-byte report encoder or a callable HID send path based solely on inferred header values. Physical output remains Unsupported. A future independently documented protocol fixture must verify all header field meanings, report capability/length, color order, exact zone mapping and padding semantics, current volatile direct-state preconditions, and safe stop/recovery without prohibited settings writes. The actual owner-authorized device remains untouched.

Additional primary references:
- Exact reference driver: https://github.com/CalcProgrammer1/OpenRGB/blob/8e16de27858cf2be6af54a33ce003df74cb9fd3e/Controllers/MSIMotherboardController/MSIMotherboard185Controller/MSIMotherboard185Controller.cpp
- Exact reference report structures: https://github.com/CalcProgrammer1/OpenRGB/blob/8e16de27858cf2be6af54a33ce003df74cb9fd3e/Controllers/MSIMotherboardController/MSIMotherboardCommon.h
- Original independently published Mystic Why project and author safety limitations: https://github.com/garashchenko/mystic-why
