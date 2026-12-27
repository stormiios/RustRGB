# Album Ambience dependency audit

The local album provider uses `windows = 0.58.0` with Foundation, Media_Control, Storage_Streams and Win32_System_WinRT, and `image = 0.25.10` with default features disabled and PNG/JPEG decoding only. There is no Spotify SDK, login/API, browser access, cloud request, bundled album image, audio reproduction, or new online service. Windows exposes the current local media-session aggregate. No private metadata or media file is committed.

Audit method: `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-gnu`, compared the core/studio lockfiles to commit `81e4a62`. Core adds 27 cached packages; Studio already had most via UI and image dependencies and needs only four new lockfile lines. New package license expressions from actual Cargo metadata:

- MIT OR Apache-2.0 (or reversed): autocfg 1.5.2, bitflags 2.13.2, cfg-if 1.0.5, crc32fast 1.5.6, fdeflate 0.3.7, flate2 1.1.11, image 0.25.10, num-traits 0.2.19, png 0.18.1, syn 2.0.119, windows 0.58.0, windows-core 0.58.0, windows-implement 0.58.0, windows-interface 0.58.0, windows-result 0.2.0, windows-strings 0.1.0.
- 0BSD OR MIT OR Apache-2.0: adler2 2.0.1.
- Zlib OR Apache-2.0 OR MIT: bytemuck 1.25.2.
- Unlicense OR MIT: byteorder-lite 0.1.0.
- MIT OR Zlib OR Apache-2.0: miniz_oxide 0.8.9 and 0.9.1, zune-core 0.5.6, zune-jpeg 0.5.19.
- BSD-3-Clause OR Apache-2.0: moxcms 0.8.2, pxfm 0.2.4.
- MIT: simd-adler32 0.3.10.
- Zlib: zlib-rs 0.6.10.

These declarations are permissive and compatible with keeping RustRGB's own MIT source, but they do not eliminate attribution obligations. Before binary redistribution, include the exact dependency copyright/license texts for the selected license alternatives (including the Zlib notice; retain BSD copyright/disclaimer if choosing BSD, and Apache-2.0 NOTICE if applicable). This incremental inventory is not a complete third-party notice bundle for the existing Studio GUI or all of its transitive dependencies. Do not claim the entire binary is solely MIT. The Windows SDK/API itself remains subject to Microsoft platform terms; no Windows DLL or Spotify assets are distributed by this source change. This audit does not certify legal compliance or dependency security; it records exact dependency declarations and the release packaging gate.

Independent notice verification: all 27 new core package versions already exist in the Studio dependency closure. The Studio lock adds no package versions. All 27 exact package notice folders are present at studio/third-party-licenses; 60 of 60 retained textual license/notice files match the corresponding locally cached published crate contents after line-ending normalization. No extra copied binaries, code, or assets are needed. Core lock SHA256 7715D0D23B596FD2BDDD7467915BC66FAFD32FC14E261E211C178858A2B8A5FA; Studio lock SHA256 81F7FC0E3C1DBDCBD6CB203B0CE0ABE35653E0D0D452C660F22ED72F2CF842C8. This is a source-only audit; binary redistribution still requires corresponding third-party notices and current license compliance.
