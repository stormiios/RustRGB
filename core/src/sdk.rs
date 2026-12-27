use super::{LedPosition, SpatialGeometry, SpatialZone};
use std::{
    hash::{Hash, Hasher},
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};
pub const IDS: [&str; 2] = ["VID_1462&PID_7D99", "VID_0951&PID_16E6"];
type R<T> = io::Result<T>;
fn check(b: bool) -> R<()> {
    if b {
        Ok(())
    } else {
        Err(io::Error::other("Uventet svar fra OpenRGB"))
    }
}
fn take<'a>(b: &mut &'a [u8], n: usize) -> R<&'a [u8]> {
    b.split_off(..n)
        .ok_or_else(|| io::Error::other("Avkortet SDK-svar"))
}
fn short(b: &mut &[u8]) -> R<usize> {
    Ok(u16::from_le_bytes(take(b, 2)?.try_into().unwrap()) as usize)
}
fn number(b: &mut &[u8]) -> R<u32> {
    Ok(u32::from_le_bytes(take(b, 4)?.try_into().unwrap()))
}
fn exact_u32(mut b: &[u8]) -> R<u32> {
    check(b.len() == 4)?;
    number(&mut b)
}
fn string(b: &mut &[u8]) -> R<String> {
    let n = short(b)?; // Protocol length is u16, and packet size is capped.
    let bytes = take(b, n)?;
    let (&last, chars) = bytes
        .split_last()
        .ok_or_else(|| io::Error::other("Tom SDK-streng"))?;
    check(last == 0 && !chars.contains(&0))?;
    let value = std::str::from_utf8(chars).map_err(|_| io::Error::other("Ugyldig SDK-streng"))?;
    Ok(value.to_ascii_uppercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    index: u32,
    pub count: u16,
    pub zones: usize,
    pub active: usize,
}
// Exact geometry verified on this prototype setup, not a generic count guess.
const MSI_LENGTHS: [u32; 3] = [1, 60, 60];
const HYPERX_LENGTHS: [u32; 1] = [87];
#[derive(Clone, Debug, PartialEq, Eq)]
struct Controller {
    slot: usize,
    device: Device,
    path: String,
    mode_names: Vec<String>,
    geometry: Vec<u8>,
    zones: Vec<(String, usize, usize)>,
    led_names: Vec<String>,
    matrix: Option<MatrixPositions>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MatrixPositions {
    width: u32,
    height: u32,
    positions: Vec<(u32, u32)>,
}
// Official SDK Matrix Map Data, row-major u32 entries; 0xFFFFFFFF == no LED.
// Only expose complete, unique, exact global keyboard indices (one verified zone).
fn keyboard_matrix(mut b: &[u8], count: usize) -> Option<MatrixPositions> {
    let height = number(&mut b).ok()?;
    let width = number(&mut b).ok()?;
    if width == 0 || height == 0 || width > 128 || height > 128 {
        return None;
    }
    let cells = (width as usize).checked_mul(height as usize)?;
    if cells < count || cells > 4096 || b.len() != cells.checked_mul(4)? {
        return None;
    }
    let mut positions = vec![None; count];
    for i in 0..cells {
        let n = number(&mut b).ok()?;
        if n == u32::MAX {
            continue;
        }
        let slot = positions.get_mut(n as usize)?;
        if slot.is_some() {
            return None;
        }
        *slot = Some((i as u32 % width, i as u32 / width));
    }
    Some(MatrixPositions {
        width,
        height,
        positions: positions.into_iter().collect::<Option<Vec<_>>>()?,
    })
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GeometryProof(Controller);
impl GeometryProof {
    pub(crate) fn public(&self) -> SpatialGeometry {
        let c = &self.0;
        // Local stable label for drafts only. Exact descriptor equality is independently required before use.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        c.slot.hash(&mut h);
        c.path.hash(&mut h);
        c.geometry.hash(&mut h);
        c.mode_names.hash(&mut h);
        let id = format!("{}-{:016x}", c.slot, h.finish());
        let suggested_positions = c.matrix.as_ref().map(|m| {
            m.positions
                .iter()
                .map(|&(x, y)| LedPosition {
                    x: (x as f32 + 0.5) / m.width as f32,
                    y: (y as f32 + 0.5) / m.height as f32,
                })
                .collect()
        });
        SpatialGeometry {
            id,
            slot: c.slot,
            led_names: c.led_names.clone(),
            zones: c
                .zones
                .iter()
                .map(|(name, start, count)| SpatialZone {
                    name: name.clone(),
                    start: *start,
                    count: *count,
                })
                .collect(),
            suggested_positions,
        }
    }
}
fn hid_slot(path: &str) -> R<usize> {
    check(path.starts_with("HID"))?;
    let mut matches = IDS.iter().enumerate().filter(|(_, id)| {
        path.match_indices(&format!("HID#{id}"))
            .any(|(offset, matched)| {
                let suffix = &path[offset + matched.len()..];
                suffix.is_empty() || suffix.starts_with(['&', '#'])
            })
    });
    let slot = matches
        .next()
        .ok_or_else(|| io::Error::other("Ukjent OpenRGB-kontroller"))?
        .0;
    check(matches.next().is_none())?;
    Ok(slot)
}
// SDK protocol 5. Strictly accept only our two known USB controllers.
fn parse(index: u32, mut b: &[u8]) -> R<Controller> {
    let size = b.len();
    check(number(&mut b)? as usize == size)?;
    let kind = number(&mut b)?;
    let name = string(&mut b)?;
    for _ in 0..4 {
        string(&mut b)?;
    }
    let path = string(&mut b)?;
    let slot = hid_slot(&path)?;
    check(match slot {
        0 => kind == 0 && name.contains("MSI") && name.contains("7D99"),
        _ => kind == 5 && name == "HYPERX ALLOY ORIGINS CORE",
    })?;
    let modes = short(&mut b)?;
    take(&mut b, 4)?;
    let mut mode_names = Vec::with_capacity(modes.min(128));
    check(modes <= 128)?;
    for _ in 0..modes {
        mode_names.push(string(&mut b)?);
        take(&mut b, 48)?;
        let n = short(&mut b)?;
        take(&mut b, n * 4)?;
    }
    check(mode_names.iter().filter(|name| *name == "DIRECT").count() == 1)?;
    // Keep exact raw static zone/LED descriptors in memory. Unlike a hash or
    // aggregate count, this catches changed sizes, names, order, maps and
    // identifiers. Exclude active mode and runtime color values.
    let before_geometry = b;
    let zones = short(&mut b)?;
    let (expected_names, expected_lengths): (&[&str], &[u32]) = if slot == 0 {
        (&["JRGB1", "JRAINBOW1", "JRAINBOW2"], &MSI_LENGTHS)
    } else {
        (&["KEYBOARD"], &HYPERX_LENGTHS)
    };
    check(zones == expected_names.len())?;
    let mut total = 0usize;
    let mut mapped_zones = Vec::new();
    let mut matrix = None;
    for (&label, &expected_len) in expected_names.iter().zip(expected_lengths) {
        let zone = string(&mut b)?;
        // SDK zone_type, leds_min, leds_max, leds_count.
        let zone_kind = number(&mut b)?;
        let min = number(&mut b)?;
        let max = number(&mut b)?;
        let len = number(&mut b)?;
        check(zone == label && len == expected_len && min <= max)?;
        // OpenRGB may use zero min/max for zones not supporting resizing.
        // A reported nonzero bound must still agree with the verified size.
        check((min == 0 || min <= len) && (max == 0 || len <= max))?;
        mapped_zones.push((zone.clone(), total, len as usize));
        total += len as usize;
        #[cfg(test)]
        println!("{zone} {len}");
        let n = short(&mut b)?;
        let map = take(&mut b, n)?;
        if slot == 1 && zone_kind == 2 && n > 0 {
            matrix = keyboard_matrix(map, len as usize);
        }
        for _ in 0..short(&mut b)? {
            string(&mut b)?;
            take(&mut b, 12)?;
        }
        take(&mut b, 4)?;
    }
    let n = short(&mut b)?;
    check(total == n && (1..=4096).contains(&n))?;
    let mut led_names = Vec::with_capacity(n);
    for _ in 0..n {
        led_names.push(string(&mut b)?);
        take(&mut b, 4)?;
    }
    let mut geometry = before_geometry[..before_geometry.len() - b.len()].to_vec();
    check(short(&mut b)? == n)?;
    take(&mut b, n * 4)?; // Dynamic RGB colors never enter identity equality.
    // v5 adds alternate LED display names and controller flags after colors.
    // A v6-only tail or an incomplete v5 response must fail closed.
    let tail = b;
    let names = short(&mut b)?;
    check(names <= 4096)?;
    for _ in 0..names {
        string(&mut b)?;
    }
    number(&mut b)?; // controller flags, static configuration/capabilities
    check(b.is_empty())?;
    geometry.extend_from_slice(tail);
    Ok(Controller {
        slot,
        device: Device {
            index,
            count: n as u16,
            zones,
            active: zones,
        },
        path,
        mode_names,
        geometry,
        zones: mapped_zones,
        led_names,
        matrix,
    })
}
fn send(s: &mut TcpStream, index: u32, id: u32, data: &[u8]) -> R<()> {
    s.write_all(
        &[
            b"ORGB".as_slice(),
            &index.to_le_bytes(),
            &id.to_le_bytes(),
            &(data.len() as u32).to_le_bytes(),
            data,
        ]
        .concat(),
    )
}
fn query(s: &mut TcpStream, index: u32, id: u32, data: &[u8]) -> R<Vec<u8>> {
    send(s, index, id, data)?;
    let mut h = [0; 16];
    s.read_exact(&mut h)?;
    let mut b = h.as_slice();
    check(take(&mut b, 4)? == b"ORGB" && number(&mut b)? == index && number(&mut b)? == id)?;
    let n = number(&mut b)? as usize;
    check(n <= 2_000_000)?;
    let mut data = vec![0; n];
    s.read_exact(&mut data)?;
    Ok(data)
}
const VERSION: [u8; 4] = 5u32.to_le_bytes();
fn read_controllers(s: &mut TcpStream) -> R<[Option<Controller>; 2]> {
    let count = exact_u32(&query(s, 0, 0, &[])?)?;
    check(count <= IDS.len() as u32)?;
    let mut controllers = [None, None];
    for i in 0..count {
        let c = parse(i, &query(s, i, 1, &VERSION)?)?;
        let slot = c.slot;
        check(controllers[slot].is_none())?;
        controllers[slot] = Some(c);
    }
    Ok(controllers)
}
pub struct Sdk {
    stream: TcpStream,
    pub devices: [Option<Device>; 2],
    controllers: [Option<Controller>; 2],
}
impl Sdk {
    pub fn open() -> R<Self> {
        Self::connect(([127, 0, 0, 1], 6742).into())
    }
    fn connect(addr: SocketAddr) -> R<Self> {
        let t = Duration::from_millis(800);
        let mut s = TcpStream::connect_timeout(&addr, t)
            .map_err(|_| io::Error::other("OpenRGB SDK mangler på 127.0.0.1:6742"))?;
        s.set_read_timeout(Some(t))?;
        s.set_write_timeout(Some(t))?;
        s.set_nodelay(true)?;
        // Request wire v5; accept the tested stable v6 backend and v5 peers.
        check(matches!(
            exact_u32(&query(&mut s, 0, 40, &VERSION)?)?,
            5 | 6
        ))?;
        send(&mut s, 0, 50, b"RustRGB\0")?;
        let controllers = read_controllers(&mut s)?;
        let devices = std::array::from_fn(|slot| controllers[slot].as_ref().map(|c| c.device));
        Ok(Self {
            stream: s,
            devices,
            controllers,
        })
    }
    fn revalidate(&mut self) -> R<()> {
        // Re-check the entire bounded list before every write, not just the
        // target index: unknown/duplicate additions and swaps must fail closed.
        check(read_controllers(&mut self.stream)? == self.controllers)
    }

    pub(crate) fn geometry_proof(&self, k: usize) -> Option<GeometryProof> {
        self.controllers
            .get(k)?
            .as_ref()
            .cloned()
            .map(GeometryProof)
    }
    /// Whole-device vector, exact SDK-index order and count. No single-LED command storm.
    /// Every packet retains fresh descriptor and caller ownership/session guards.
    pub(crate) fn colors_guarded(
        &mut self,
        k: usize,
        colors: &[[u8; 3]],
        first: bool,
        authorize: impl FnMut() -> R<()>,
    ) -> R<()> {
        self.colors_guarded_with(k, colors, first, authorize, || {
            if super::blocked() {
                Err(io::Error::other("Another lighting program active"))
            } else {
                Ok(())
            }
        })
    }
    fn colors_guarded_with(
        &mut self,
        k: usize,
        colors: &[[u8; 3]],
        first: bool,
        mut authorize: impl FnMut() -> R<()>,
        mut writers: impl FnMut() -> R<()>,
    ) -> R<()> {
        let d = self
            .controllers
            .get(k)
            .and_then(|c| c.as_ref())
            .map(|c| c.device)
            .ok_or_else(|| io::Error::other("Missing verified USB device"))?;
        let data = vector_payload(d.count, colors)?;
        self.revalidate()?;
        writers()?;
        if first {
            authorize()?;
            send(&mut self.stream, d.index, 1100, &[])?;
            self.revalidate()?;
            writers()?;
        }
        authorize()?;
        send(&mut self.stream, d.index, 1050, &data)
    }
    pub fn color_guarded(
        &mut self,
        k: usize,
        rgb: [u8; 3],
        first: bool,
        authorize: impl FnMut() -> R<()>,
    ) -> R<()> {
        let d = self
            .controllers
            .get(k)
            .and_then(|c| c.as_ref())
            .map(|c| c.device)
            .ok_or_else(|| io::Error::other("Enhet mangler i OpenRGB"))?;
        self.revalidate()?;
        if super::blocked() {
            return Err(io::Error::other("Et annet lysprogram er aktivt"));
        }
        direct_guarded(&mut self.stream, d, rgb, first, authorize)
    }
}
#[cfg(test)]
fn direct(s: &mut TcpStream, d: Device, rgb: [u8; 3], first: bool) -> R<()> {
    direct_guarded(s, d, rgb, first, || Ok(()))
}
fn direct_guarded(
    s: &mut TcpStream,
    d: Device,
    rgb: [u8; 3],
    first: bool,
    mut authorize: impl FnMut() -> R<()>,
) -> R<()> {
    if first {
        authorize()?;
        send(s, d.index, 1100, &[])?;
    }
    let data = payload(d.count, rgb);
    authorize()?;
    send(s, d.index, 1050, &data)
}

fn vector_payload(n: u16, colors: &[[u8; 3]]) -> R<Vec<u8>> {
    check(n > 0 && usize::from(n) == colors.len() && colors.len() <= 4096)?;
    let mut data = (6 + 4 * u32::from(n)).to_le_bytes().to_vec();
    data.extend(n.to_le_bytes());
    for &[r, g, b] in colors {
        data.extend([r, g, b, 0]);
    }
    Ok(data)
}
fn payload(n: u16, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let mut data = (6 + 4 * u32::from(n)).to_le_bytes().to_vec();
    data.extend(n.to_le_bytes());
    data.extend([r, g, b, 0].repeat(n as usize));
    data
}
#[test]
fn protocol() {
    assert_eq!(
        payload(2, [10, 20, 30]),
        [14, 0, 0, 0, 2, 0, 10, 20, 30, 0, 10, 20, 30, 0]
    );
    assert!(parse(0, &[4, 0, 0, 0]).is_err());
}
#[test]
#[ignore = "Krever lokal OpenRGB-profil v5"]
fn profile() {
    let bytes = std::fs::read(std::env::var_os("RGB_TEST_PROFILE").unwrap()).unwrap();
    assert_eq!(&bytes[..20], b"OPENRGB_PROFILE\0\x05\0\0\0");
    let mut b = &bytes[20..];
    let mut found = [false; 2];
    while !b.is_empty() {
        let n = number(&mut &b[..]).unwrap() as usize;
        assert!(n >= 8);
        let c = parse(0, take(&mut b, n).unwrap()).unwrap();
        assert!(!found[c.slot]);
        println!(
            "{} Direct: {} soner, {} LED",
            IDS[c.slot], c.device.zones, c.device.count
        );
        found[c.slot] = true;
    }
    assert_eq!(found, [true, true]);
}

// Fixtures are constructed in-memory; no real profile/device/SDK access.
#[cfg(test)]
fn fixture(slot: usize, lens: &[u32], suffix: &str) -> Vec<u8> {
    fn text(data: &mut Vec<u8>, s: &str) {
        data.extend((s.len() as u16 + 1).to_le_bytes());
        data.extend(s.as_bytes());
        data.push(0);
    }
    let kind = if slot == 0 { 0u32 } else { 5 };
    let name = if slot == 0 {
        "MSI Mystic Light MS_7D99"
    } else {
        "HyperX Alloy Origins Core"
    };
    let path = format!("HID: HID#{}{suffix}", IDS[slot]);
    let zones: &[&str] = if slot == 0 {
        &["JRGB1", "JRAINBOW1", "JRAINBOW2"]
    } else {
        &["Keyboard"]
    };
    let mut data = vec![0; 4];
    data.extend(kind.to_le_bytes());
    for t in [name, "", "", "", "", &path] {
        text(&mut data, t);
    }
    data.extend([1, 0, 0, 0, 0, 0]);
    text(&mut data, "Direct");
    data.extend([0; 50]);
    data.extend((zones.len() as u16).to_le_bytes());
    for (label, &len) in zones.iter().zip(lens) {
        text(&mut data, label);
        data.extend([0; 12]); // zone type/min/max; non-resizing zeros are valid.
        data.extend(len.to_le_bytes());
        data.extend([0; 8]);
    }
    let n = lens.iter().sum::<u32>() as u16;
    data.extend(n.to_le_bytes());
    for i in 0..n {
        text(&mut data, &format!("LED {i}"));
        data.extend(u32::from(i).to_le_bytes());
    }
    data.extend(n.to_le_bytes());
    data.extend(vec![0; n as usize * 4]);
    // v5 tail: zero or a set of alternate display names + controller flags.
    data.extend((if slot == 1 { n } else { 0 }).to_le_bytes());
    if slot == 1 {
        for i in 0..n {
            text(&mut data, &format!("Display {i}"));
        }
    }
    data.extend(0u32.to_le_bytes());
    let len = data.len() as u32;
    data[..4].copy_from_slice(&len.to_le_bytes());
    data
}
#[cfg(test)]
fn request(s: &mut TcpStream, index: u32, id: u32, content: &[u8]) -> R<()> {
    let mut h = [0; 16];
    s.read_exact(&mut h)?;
    assert_eq!(&h[..4], b"ORGB");
    assert_eq!(&h[4..8], &index.to_le_bytes());
    assert_eq!(&h[8..12], &id.to_le_bytes());
    assert_eq!(&h[12..], &(content.len() as u32).to_le_bytes());
    let mut body = vec![0; content.len()];
    s.read_exact(&mut body)?;
    assert_eq!(body, content);
    Ok(())
}
#[cfg(test)]
fn mock(
    rounds: Vec<Vec<Vec<u8>>>,
    version: u32,
    expected_color: Option<(u32, u16, [u8; 3])>,
) -> R<(SocketAddr, std::thread::JoinHandle<R<()>>)> {
    use std::{net::TcpListener, thread};
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let server = thread::spawn(move || -> R<()> {
        let (mut s, _) = listener.accept()?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.set_write_timeout(Some(Duration::from_secs(3)))?;
        request(&mut s, 0, 40, &VERSION)?;
        send(&mut s, 0, 40, &version.to_le_bytes())?;
        request(&mut s, 0, 50, b"RustRGB\0")?;
        for devices in rounds {
            request(&mut s, 0, 0, &[])?;
            send(&mut s, 0, 0, &(devices.len() as u32).to_le_bytes())?;
            for (i, data) in devices.iter().enumerate() {
                request(&mut s, i as u32, 1, &VERSION)?;
                send(&mut s, i as u32, 1, data)?;
            }
        }
        if let Some((i, n, rgb)) = expected_color {
            request(&mut s, i, 1100, &[])?;
            request(&mut s, i, 1050, &payload(n, rgb))?;
        }
        Ok(())
    });
    Ok((addr, server))
}
#[test]
fn loopback() -> R<()> {
    let controller = fixture(1, &[87], "&MI_02");
    let (addr, server) = mock(
        vec![vec![controller.clone()], vec![controller]],
        6,
        Some((0, 87, [30, 60, 90])),
    )?;
    let mut sdk = Sdk::connect(addr)?;
    let d = sdk.devices[1].unwrap();
    assert_eq!(d.count, 87);
    sdk.revalidate()?;
    // The only non-read operations target this ephemeral fixture socket.
    direct(&mut sdk.stream, d, [30, 60, 90], true)?;
    server.join().unwrap()
}
#[test]
fn exact_geometry_and_hid_boundaries() {
    assert_eq!(
        parse(0, &fixture(0, &[1, 60, 60], "#A"))
            .unwrap()
            .device
            .count,
        121
    );
    assert!(parse(0, &fixture(0, &[1, 59, 61], "#A")).is_err());
    assert!(parse(0, &fixture(0, &[1, 0, 120], "#A")).is_err());
    assert!(parse(0, &fixture(1, &[86], "&MI_02")).is_err());
    assert!(parse(0, &fixture(1, &[87], "F&MI_02")).is_err());
    assert!(parse(0, &fixture(1, &[87], "&MI_02")).is_ok());
    let mut mode = fixture(1, &[87], "&MI_02");
    let offset = mode
        .windows(b"Direct\0".len())
        .position(|x| x == b"Direct\0")
        .unwrap();
    mode[offset..offset + 6].copy_from_slice(b"Custom");
    assert!(parse(0, &mode).is_err());
    let mut zone = fixture(0, &[1, 60, 60], "#A");
    let offset = zone
        .windows(b"JRAINBOW1\0".len())
        .position(|x| x == b"JRAINBOW1\0")
        .unwrap();
    zone[offset + 8] = b'2';
    assert!(parse(0, &zone).is_err());
}
#[test]
fn unknown_duplicate_and_new_geometry() -> R<()> {
    let known = fixture(1, &[87], "&MI_02");
    let unknown = fixture(1, &[87], "F&MI_02");
    for invalid in [vec![unknown], vec![known.clone(), known.clone()]] {
        let (addr, server) = mock(vec![invalid], 5, None)?;
        assert!(Sdk::connect(addr).is_err());
        server.join().unwrap()?;
    }
    let msi = fixture(0, &[1, 60, 60], "#A");
    let drift = fixture(0, &[1, 59, 61], "#A");
    let changed_identity = fixture(0, &[1, 60, 60], "#B");
    for changed in [drift, changed_identity] {
        let (addr, server) = mock(vec![vec![msi.clone()], vec![changed]], 6, None)?;
        let mut sdk = Sdk::connect(addr)?;
        assert!(sdk.revalidate().is_err());
        drop(sdk);
        server.join().unwrap()?;
    }
    Ok(())
}
#[test]
fn layout_and_controller_list_change() -> R<()> {
    let known = fixture(1, &[87], "&MI_02");
    let mut changed = known.clone();
    let pos = changed
        .windows(b"LED 0\0".len())
        .position(|b| b == b"LED 0\0")
        .unwrap();
    changed[pos + 4] = b'X';
    for new_list in [
        vec![changed],
        vec![known.clone(), known.clone()],
        vec![fixture(1, &[87], "F&MI_02")],
    ] {
        let (addr, server) = mock(vec![vec![known.clone()], new_list], 6, None)?;
        let mut sdk = Sdk::connect(addr)?;
        assert!(sdk.revalidate().is_err());
        drop(sdk);
        server.join().unwrap()?;
    }
    Ok(())
}

#[test]
fn v5_tail_is_exact_and_static_only() {
    fn retag(p: &mut [u8]) {
        let len = p.len() as u32;
        p[..4].copy_from_slice(&len.to_le_bytes());
    }
    let valid = fixture(1, &[87], "&MI_02");
    let original = parse(0, &valid).unwrap();
    let first_name = valid
        .windows(b"Display 0\0".len())
        .position(|b| b == b"Display 0\0")
        .unwrap();
    let tail = first_name - 4; // count then first string length
    let mut malformed = valid.clone();
    malformed.pop();
    retag(&mut malformed);
    assert!(parse(0, &malformed).is_err()); // truncated controller flags
    let mut malformed = valid.clone();
    malformed.truncate(tail); // omitted v5 tail
    retag(&mut malformed);
    assert!(parse(0, &malformed).is_err());
    let mut malformed = valid.clone();
    malformed.push(0);
    retag(&mut malformed);
    assert!(parse(0, &malformed).is_err()); // extra v6/unexpected bytes
    let mut malformed = valid.clone();
    malformed[tail..tail + 2].copy_from_slice(&4097u16.to_le_bytes());
    assert!(parse(0, &malformed).is_err()); // impossible tail count
    let mut malformed = valid.clone();
    malformed[first_name - 2..first_name].copy_from_slice(&0u16.to_le_bytes());
    assert!(parse(0, &malformed).is_err()); // length omits required NUL
    let mut malformed = valid.clone();
    malformed[first_name + b"Display 0".len()] = b'!';
    assert!(parse(0, &malformed).is_err()); // unterminated string
    let mut malformed = valid.clone();
    malformed[first_name + 1] = 0;
    assert!(parse(0, &malformed).is_err()); // embedded NUL
    let mut malformed = valid.clone();
    malformed[first_name] = 0xff;
    assert!(parse(0, &malformed).is_err()); // malformed UTF-8
    let mut runtime = valid.clone();
    runtime[tail - 87 * 4] = 97;
    assert_eq!(parse(0, &runtime).unwrap(), original); // RGB change ignored
    let mut changed = valid.clone();
    changed[first_name] = b'X';
    assert_ne!(parse(0, &changed).unwrap(), original);
    let mut changed = valid;
    let end = changed.len() - 4;
    changed[end] = 1;
    assert_ne!(parse(0, &changed).unwrap(), original);
}
#[test]
fn exact_v5_scalar_replies() -> R<()> {
    use std::{net::TcpListener, thread};
    // Reject short and extra version data in actual handshake.
    for version in [vec![5, 0, 0], vec![6, 0, 0, 0, 0, 0, 0, 0]] {
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = l.local_addr()?;
        let server = thread::spawn(move || -> R<()> {
            let (mut s, _) = l.accept()?;
            s.set_read_timeout(Some(Duration::from_secs(3)))?;
            request(&mut s, 0, 40, &VERSION)?;
            send(&mut s, 0, 40, &version)
        });
        assert!(Sdk::connect(addr).is_err());
        server.join().unwrap()?;
    }
    // A v6 peer negotiated to v5 must still reply with only a 4-byte count.
    // Test both initial and subsequent count with a v6-style unique-ID tail.
    for on_revalidate in [false, true] {
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = l.local_addr()?;
        let server = thread::spawn(move || -> R<()> {
            let (mut s, _) = l.accept()?;
            s.set_read_timeout(Some(Duration::from_secs(3)))?;
            request(&mut s, 0, 40, &VERSION)?;
            send(&mut s, 0, 40, &6u32.to_le_bytes())?;
            request(&mut s, 0, 50, b"RustRGB\0")?;
            if on_revalidate {
                request(&mut s, 0, 0, &[])?;
                send(&mut s, 0, 0, &1u32.to_le_bytes())?;
                request(&mut s, 0, 1, &VERSION)?;
                send(&mut s, 0, 1, &fixture(1, &[87], "&MI_02"))?;
            }
            request(&mut s, 0, 0, &[])?;
            send(&mut s, 0, 0, &[1, 0, 0, 0, 77, 0, 0, 0])
        });
        if on_revalidate {
            let mut sdk = Sdk::connect(addr)?;
            assert!(sdk.revalidate().is_err());
        } else {
            assert!(Sdk::connect(addr).is_err());
        }
        server.join().unwrap()?;
    }
    // Exact v5 peer and wire layout continue to work.
    let (addr, server) = mock(vec![vec![fixture(0, &[1, 60, 60], "#A")]], 5, None)?;
    assert_eq!(Sdk::connect(addr)?.devices[0].unwrap().count, 121);
    server.join().unwrap()
}

#[test]
fn cancel_after_revalidation_stops_all_direct_packets() -> R<()> {
    use std::{net::TcpListener, thread};
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let controller = fixture(1, &[87], "&MI_02");
    let server = thread::spawn(move || -> R<()> {
        let (mut s, _) = listener.accept()?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        request(&mut s, 0, 40, &VERSION)?;
        send(&mut s, 0, 40, &6u32.to_le_bytes())?;
        request(&mut s, 0, 50, b"RustRGB\0")?;
        for _ in 0..2 {
            request(&mut s, 0, 0, &[])?;
            send(&mut s, 0, 0, &1u32.to_le_bytes())?;
            request(&mut s, 0, 1, &VERSION)?;
            send(&mut s, 0, 1, &controller)?;
        }
        let mut byte = [0];
        assert_eq!(s.read(&mut byte)?, 0);
        Ok(())
    });
    let mut sdk = Sdk::connect(addr)?;
    let d = sdk.devices[1].unwrap();
    sdk.revalidate()?;
    assert!(
        direct_guarded(&mut sdk.stream, d, [1, 2, 3], true, || Err(
            io::Error::other("cancel")
        ))
        .is_err()
    );
    drop(sdk);
    server.join().unwrap()
}
#[test]
fn cancel_between_direct_and_update_sends_no_update() -> R<()> {
    use std::{net::TcpListener, thread};
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let server = thread::spawn(move || -> R<()> {
        let (mut s, _) = listener.accept()?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        request(&mut s, 0, 1100, &[])?;
        let mut byte = [0];
        assert_eq!(s.read(&mut byte)?, 0);
        Ok(())
    });
    let mut stream = TcpStream::connect(addr)?;
    let d = parse(0, &fixture(1, &[87], "&MI_02"))?.device;
    let mut calls = 0;
    assert!(
        direct_guarded(&mut stream, d, [1, 2, 3], true, || {
            calls += 1;
            if calls == 1 {
                Ok(())
            } else {
                Err(io::Error::other("cancel"))
            }
        })
        .is_err()
    );
    assert_eq!(calls, 2);
    drop(stream);
    server.join().unwrap()
}

#[test]
fn spatial_sdk_vector_and_keyboard_matrix_guard() {
    let v = vector_payload(2, &[[255, 0, 0], [0, 0, 255]]).unwrap();
    assert_eq!(v, [14, 0, 0, 0, 2, 0, 255, 0, 0, 0, 0, 0, 255, 0]);
    assert!(vector_payload(87, &[[0, 0, 0]; 86]).is_err());
    assert!(vector_payload(0, &[]).is_err());
    let mut map = Vec::new();
    for n in [2u32, 2, 0, u32::MAX, 1, 2] {
        map.extend(n.to_le_bytes());
    }
    let m = keyboard_matrix(&map, 3).unwrap();
    assert_eq!(m.positions, vec![(0, 0), (0, 1), (1, 1)]);
    map[12..16].copy_from_slice(&0u32.to_le_bytes());
    assert!(keyboard_matrix(&map, 3).is_none());
    map[12..16].copy_from_slice(&3u32.to_le_bytes());
    assert!(keyboard_matrix(&map, 3).is_none());
    assert!(keyboard_matrix(&map[..8], 3).is_none());
}

#[test]
fn spatial_mock_whole_vector_revalidation_and_cancel() -> R<()> {
    use std::{net::TcpListener, thread};
    for cancel in [false, true] {
        let colors: Vec<[u8; 3]> = (0..87)
            .map(|i| if i % 2 == 0 { [255, 0, 0] } else { [0, 0, 255] })
            .collect();
        let expected = vector_payload(87, &colors)?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let controller = fixture(1, &[87], "&MI_02");
        let server = thread::spawn(move || -> R<()> {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            request(&mut stream, 0, 40, &VERSION)?;
            send(&mut stream, 0, 40, &6u32.to_le_bytes())?;
            request(&mut stream, 0, 50, b"RustRGB\0")?;
            for round in 0..3 {
                request(&mut stream, 0, 0, &[])?;
                send(&mut stream, 0, 0, &1u32.to_le_bytes())?;
                request(&mut stream, 0, 1, &VERSION)?;
                send(&mut stream, 0, 1, &controller)?;
                if round == 1 {
                    request(&mut stream, 0, 1100, &[])?;
                }
            }
            if cancel {
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte)?, 0);
            } else {
                request(&mut stream, 0, 1050, &expected)?;
            }
            Ok(())
        });
        let mut sdk = Sdk::connect(addr)?;
        let mut checks = 0;
        let mut writers = 0;
        let result = sdk.colors_guarded_with(
            1,
            &colors,
            true,
            || {
                checks += 1;
                if cancel && checks == 2 {
                    Err(io::Error::other("cancelled"))
                } else {
                    Ok(())
                }
            },
            || {
                writers += 1;
                Ok(())
            },
        );
        assert_eq!(result.is_err(), cancel);
        assert_eq!(checks, 2);
        assert_eq!(writers, 2);
        drop(sdk);
        server.join().unwrap()?;
    }
    Ok(())
}
