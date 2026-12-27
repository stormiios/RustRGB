# Third-party notices (Studio linked candidate)

RustRGB original application source is MIT; dependencies retain their respective licenses. Inter source comes from Google Fonts revision `23e54b51ddffbc7713c583748e3bd86f62b1fa4a` (SIL OFL 1.1). Two static instances were renamed RustRGB Studio UI using fontTools; preserve `assets/Inter-OFL.txt`. Official portable MSYS2 binutils and supporting DLLs are **development-only**, not distributed with the application. eframe/egui 0.31.1 is MIT OR Apache-2.0; explicit Glow + AccessKit, no wgpu/Electron/WebView.

Actual Windows GNU normal/build dependency closure from the locked Cargo graph:

| Package | Version | Cargo license metadata | Upstream | Copied notice/license files |
|---|---:|---|---|---:|
| ab_glyph | 0.2.33 | Apache-2.0 | https://github.com/alexheretic/ab-glyph | 1 |
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 | https://github.com/alexheretic/ab-glyph | 1 |
| accesskit | 0.17.1 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit | 0 |
| accesskit_consumer | 0.26.0 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit | 0 |
| accesskit_windows | 0.24.1 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit | 0 |
| accesskit_winit | 0.23.1 | Apache-2.0 | https://github.com/AccessKit/accesskit | 0 |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 | 3 |
| ahash | 0.8.17 | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash | 2 |
| arboard | 3.7.0 | MIT OR Apache-2.0 | https://github.com/1Password/arboard | 2 |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec | 2 |
| autocfg | 1.5.2 | Apache-2.0 OR MIT | https://github.com/cuviper/autocfg | 2 |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags | 2 |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck | 3 |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck | 3 |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite | 2 |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if | 2 |
| cfg_aliases | 0.2.2 | MIT | https://github.com/katharostech/cfg_aliases | 2 |
| clipboard-win | 5.5.1 | BSL-1.0 | https://github.com/DoumanAsh/clipboard-win | 0 |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast | 2 |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/cursor-icon | 3 |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | https://github.com/yaahc/displaydoc | 2 |
| document-features | 0.2.12 | MIT OR Apache-2.0 | https://github.com/slint-ui/document-features | 2 |
| dpi | 0.1.2 | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit | 2 |
| ecolor | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui | 0 |
| eframe | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/master/crates/eframe | 0 |
| egui | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui | 0 |
| egui-winit | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/master/crates/egui-winit | 0 |
| egui_glow | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/master/crates/egui_glow | 0 |
| emath | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/master/crates/emath | 0 |
| epaint | 0.31.1 | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/master/crates/epaint | 0 |
| epaint_default_fonts | 0.31.1 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | https://github.com/emilk/egui/tree/master/crates/epaint_default_fonts | 4 |
| error-code | 3.4.1 | BSL-1.0 | https://github.com/DoumanAsh/error-code | 1 |
| fax | 0.2.7 | MIT | https://github.com/pdf-rs/fax | 1 |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate | 2 |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs | 2 |
| foldhash | 0.1.5 | Zlib | https://github.com/orlp/foldhash | 1 |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | https://github.com/servo/rust-url | 2 |
| gl_generator | 0.14.0 | Apache-2.0 | https://github.com/brendanzab/gl-rs/ | 0 |
| glow | 0.16.0 | MIT OR Apache-2.0 OR Zlib | https://github.com/grovesNL/glow | 3 |
| glutin | 0.32.3 | Apache-2.0 | https://github.com/rust-windowing/glutin | 1 |
| glutin-winit | 0.5.0 | MIT | https://github.com/rust-windowing/glutin | 1 |
| glutin_egl_sys | 0.7.1 | Apache-2.0 | https://github.com/rust-windowing/glutin | 1 |
| glutin_wgl_sys | 0.6.1 | Apache-2.0 | https://github.com/rust-windowing/glutin | 1 |
| half | 2.7.1 | MIT OR Apache-2.0 | https://github.com/VoidStarKat/half-rs | 2 |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown | 2 |
| icu_collections | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_locale_core | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_normalizer | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_properties | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_properties_data | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| icu_provider | 2.4.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| idna | 1.1.0 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ | 2 |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | https://github.com/hsivonen/idna_adapter | 2 |
| image | 0.25.10 | MIT OR Apache-2.0 | https://github.com/image-rs/image | 2 |
| immutable-chunkmap | 2.1.8 | Apache-2.0 OR MIT | https://github.com/estokes/immutable-chunkmap | 2 |
| itoa | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa | 2 |
| khronos_api | 3.1.0 | Apache-2.0 | https://github.com/brendanzab/gl-rs/ | 0 |
| libloading | 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ | 1 |
| litemap | 0.8.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| litrs | 1.1.0 | MIT OR Apache-2.0 | https://github.com/LukasKalbertodt/litrs | 2 |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | 2 |
| log | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log | 2 |
| memchr | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr | 3 |
| memoffset | 0.9.1 | MIT | https://github.com/Gilnaa/memoffset | 1 |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | 4 |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide | 4 |
| moxcms | 0.8.2 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git | 2 |
| nohash-hasher | 0.2.0 | Apache-2.0 OR MIT | https://github.com/paritytech/nohash-hasher | 2 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits | 2 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell | 2 |
| owned_ttf_parser | 0.25.3 | Apache-2.0 | https://github.com/alexheretic/owned-ttf-parser | 1 |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | 2 |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot | 2 |
| paste | 1.0.15 | MIT OR Apache-2.0 | https://github.com/dtolnay/paste | 2 |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ | 2 |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite | 2 |
| png | 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png | 2 |
| potential_utf | 0.1.6 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| proc-macro2 | 1.0.112 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 | 2 |
| profiling | 1.0.18 | MIT OR Apache-2.0 | https://github.com/aclysma/profiling | 0 |
| pxfm | 0.2.4 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm | 2 |
| quick-error | 2.0.1 | MIT/Apache-2.0 | http://github.com/tailhook/quick-error | 2 |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote | 2 |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle | 3 |
| rustrgb | 0.1.0 | MIT (local reviewed RustRGB core source) | https://crates.io/crates/rustrgb | 0 |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard | 2 |
| serde | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | 2 |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | 2 |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | 2 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json | 2 |
| simd-adler32 | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 | 1 |
| smallvec | 1.16.7 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec | 2 |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-analyzer/smol_str | 2 |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait | 2 |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs | 2 |
| syn | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | 2 |
| syn | 3.0.11 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | 2 |
| synstructure | 0.14.0 | MIT | https://github.com/mystor/synstructure | 1 |
| tiff | 0.11.3 | MIT | https://github.com/image-rs/image-tiff | 2 |
| tinystr | 0.8.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| tracing | 0.1.45 | MIT | https://github.com/tokio-rs/tracing | 1 |
| tracing-attributes | 0.1.32 | MIT | https://github.com/tokio-rs/tracing | 1 |
| tracing-core | 0.1.37 | MIT | https://github.com/tokio-rs/tracing | 2 |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | https://github.com/harfbuzz/ttf-parser | 3 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident | 3 |
| unicode-segmentation | 1.14.0 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation | 3 |
| url | 2.5.9 | MIT OR Apache-2.0 | https://github.com/servo/rust-url | 2 |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf8_iter | 3 |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf_types | 3 |
| version_check | 0.9.5 | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check | 2 |
| web-time | 1.1.0 | MIT OR Apache-2.0 | https://github.com/daxpedda/web-time | 2 |
| webbrowser | 1.2.9 | MIT OR Apache-2.0 | https://github.com/amodm/webbrowser-rs | 2 |
| weezl | 0.1.12 | MIT OR Apache-2.0 | https://github.com/image-rs/weezl | 2 |
| winapi | 0.3.9 | MIT/Apache-2.0 | https://github.com/retep998/winapi-rs | 2 |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 | https://github.com/retep998/winapi-rs | 1 |
| windows | 0.58.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-core | 0.58.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-implement | 0.58.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-interface | 0.58.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-result | 0.2.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-strings | 0.1.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | 2 |
| winit | 0.30.13 | Apache-2.0 | https://github.com/rust-windowing/winit | 1 |
| writeable | 0.6.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| xml-rs | 0.8.29 | MIT | https://github.com/kornelski/xml-rs | 1 |
| yoke | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| yoke-derive | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy | 3 |
| zerocopy-derive | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy | 3 |
| zerofrom | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zerotrie | 0.2.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zerovec | 0.11.9 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zerovec-derive | 0.11.7 | Unicode-3.0 | https://github.com/unicode-org/icu4x | 1 |
| zlib-rs | 0.6.10 | Zlib | https://github.com/trifectatechfoundation/zlib-rs | 1 |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij | 1 |
| zune-core | 0.5.6 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image | 3 |
| zune-jpeg | 0.5.19 | MIT OR Apache-2.0 OR Zlib | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg | 3 |

For packages without a separate license text in the registry archive, retain their upstream license metadata and source repository; review before public binary redistribution.

## Upstream notices obtained for crates whose registry archive omitted a license file

The following license texts were fetched from the exact Git commit recorded in the published crate's `.cargo_vcs_info.json` and included under `third-party-licenses/`:

- `egui-family-0.31.1`: ecolor, eframe, egui, egui-winit, egui_glow, emath, epaint. https://github.com/emilk/egui/tree/1669e52a7ccfc3489c1b0999b9ed48894a0b3887 (MIT/Apache texts).
- `AccessKit-family`: accesskit, accesskit_consumer, accesskit_windows, accesskit_winit. https://github.com/AccessKit/accesskit/tree/405d578cdfd8496ee79020d24cfaac8c29a8a48f (MIT/Apache texts).
- `clipboard-win-5.5.1`: https://github.com/DoumanAsh/clipboard-win/tree/f5c82a7986ab40b61fc11969cdc10a243e73c175 (BSL license).
- `gl_generator-0.14.0`: https://github.com/brendanzab/gl-rs/tree/ea503e8d5fb6d73c6030e6191ce738cd3bf3433e (Apache license).
- `khronos_api-3.1.0`: https://github.com/brendanzab/gl-rs/tree/f150967b1c44ae888e6676f93f639ebc82771bdc (Apache license).
- `profiling-1.0.18`: https://github.com/aclysma/profiling/tree/8271551172eb6fa4cba47369aedd93790c623df9 (MIT/Apache texts).

All 15 registry-archive gaps have a pinned upstream group license text included. Verify release packaging and all applicable notices before public redistribution; this candidate is not public.

OpenRGB is a separate GPL-licensed runtime, not bundled, linked or distributed here. Its documented SDK is accessed through local sockets. A local detector export fixture and an accidentally collected binary import library are not distributed. See https://github.com/CalcProgrammer1/OpenRGB/blob/master/LICENSE and https://github.com/CalcProgrammer1/OpenRGB/blob/master/Documentation/OpenRGBSDK.md.
