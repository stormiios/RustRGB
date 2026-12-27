#![allow(unsafe_op_in_unsafe_fn)]
mod album_color;
mod album_media;
mod album_runtime;
mod ambience_capture;
mod ambience_color;
mod ambience_runtime;
mod backend;
mod controller;
mod govee;
mod sdk;
#[cfg(feature = "native-engine")]
pub mod native;
#[cfg(feature = "native-engine")]
mod native_transport;
#[cfg(feature = "native-engine")]
mod native_msi;
#[cfg(feature = "native-engine")]
mod native_hyperx;
#[cfg(feature = "native-engine")]
mod native_govee;
pub use album_color::{ALBUM_BRIGHTNESS_CAP, Palette};
pub use controller::*;
// Public spatial DTOs are draft data, never device authorization. Exact fresh SDK geometry
// is checked independently in the worker before any capture or LED vector send.
pub use ambience_color::{DeviceTransform, LedPosition, SampleOptions, sample_leds};
pub const SPATIAL_SAFE_RATE_CAP: u8 = 5; // Raising requires owner-present hardware acceptance, not a UI setting.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialZone {
    pub name: String,
    pub start: usize,
    pub count: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialGeometry {
    pub id: String,
    pub slot: usize,
    pub led_names: Vec<String>,
    pub zones: Vec<SpatialZone>,
    pub suggested_positions: Option<Vec<LedPosition>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialDevice {
    pub slot: usize,
    pub transform: DeviceTransform,
    pub positions: Vec<LedPosition>,
    pub geometry_id: String,
    pub calibrated: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialPlan {
    pub devices: Vec<SpatialDevice>,
    pub fps: u8,
}
impl SpatialPlan {
    pub fn validate(
        &self,
        profile: Profile,
        geometry: &[Option<SpatialGeometry>; 2],
    ) -> io::Result<()> {
        profile.validate()?;
        if !matches!(profile.effect, SCREEN_AMBIENCE | ALBUM_AMBIENCE)
            || !matches!(profile.target, 0 | 1 | 4)
            || !(15..=30).contains(&self.fps)
        {
            return Err(Error::other(
                "Spatial ambience requires verified USB and requested 15–30 FPS",
            ));
        }
        let expected = if profile.target == 4 { 2 } else { 1 };
        if self.devices.len() != expected {
            return Err(Error::other(
                "Spatial plan must include exactly selected USB devices",
            ));
        }
        let mut seen = [false; 2];
        for d in &self.devices {
            if d.slot >= 2 || !profile.selected(d.slot) || seen[d.slot] || !d.calibrated {
                return Err(Error::other(
                    "Spatial device mapping must be explicitly calibrated for each selected USB target",
                ));
            }
            seen[d.slot] = true;
            let g = geometry[d.slot]
                .as_ref()
                .filter(|g| g.slot == d.slot && g.id == d.geometry_id)
                .ok_or_else(|| Error::other("Spatial geometry changed or not scanned"))?;
            let expected = if d.slot == 0 { 121 } else { 87 };
            if d.positions.len() != expected || g.led_names.len() != expected {
                return Err(Error::other(
                    "Spatial LED count must match exact SDK geometry",
                ));
            }
            // Validate draft-only geometry without sampling pixels or allocating output vectors on UI redraw.
            d.transform
                .validate()
                .map_err(|e| Error::other(format!("Invalid spatial transform: {e:?}")))?;
            for point in &d.positions {
                point
                    .validate()
                    .map_err(|e| Error::other(format!("Invalid spatial point: {e:?}")))?;
            }
        }
        Ok(())
    }
}

use std::{
    fs,
    io::{self, Error, Read, Write},
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn usb() -> io::Result<[bool; 2]> {
    unsafe {
        let mut n = 0;
        let flags = CM_GETIDLIST_FILTER_PRESENT | CM_GETIDLIST_FILTER_ENUMERATOR;
        let filter = wide("USB");
        if CM_Get_Device_ID_List_SizeW(&mut n, filter.as_ptr(), flags) != 0 {
            return Err(Error::other("USB-feil"));
        }
        let mut buf = vec![0; n as usize];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), n, flags) != 0 {
            return Err(Error::other("USB-endring. Søk på nytt."));
        }
        let ids = String::from_utf16_lossy(&buf).to_ascii_uppercase();
        Ok(sdk::IDS.map(|id| ids.contains(id)))
    }
}
fn blocked() -> bool {
    backend::competing_writer()
}
fn require_backend(b: &mut backend::Backend) -> io::Result<()> {
    if b.ready()? {
        Ok(())
    } else {
        Err(Error::other(
            "Koble til en eksisterende lokal OpenRGB først.",
        ))
    }
}
fn free() -> io::Result<()> {
    if blocked() {
        Err(Error::other(
            "Styring låst. Lukk andre aktive RGB-programmer og søk på nytt.",
        ))
    } else {
        Ok(())
    }
}
pub const EFFECT_NAMES: [&str; 6] = [
    "Fast farge",
    "Pust",
    "Regnbue",
    "Fargeskift",
    "Screen Ambience",
    "Album Ambience",
];
pub const SCREEN_AMBIENCE: usize = 4;
pub const ALBUM_AMBIENCE: usize = 5;
pub const TARGET_NAMES: [&str; 5] = ["MSI", "HyperX", "PC-lys", "Alle", "Begge USB"];
pub const BUILTIN: [(&str, [u8; 3], u8, usize, u16); 22] = [
    ("Rav", [255, 176, 74], 45, 0, 100),
    ("Peis", [255, 118, 46], 25, 0, 100),
    ("Honning", [255, 201, 128], 40, 0, 100),
    ("Solnedgang", [229, 126, 103], 30, 0, 100),
    ("Papir", [243, 233, 218], 60, 0, 100),
    ("Perle", [231, 239, 245], 55, 0, 100),
    ("Nøytral", [221, 227, 232], 65, 0, 100),
    ("Skumring", [164, 156, 146], 35, 0, 100),
    ("Isblå", [98, 205, 247], 45, 0, 100),
    ("Havblå", [63, 143, 209], 40, 0, 100),
    ("Fjord", [45, 155, 160], 35, 0, 100),
    ("Skog", [40, 165, 108], 35, 0, 100),
    ("Rubin", [228, 56, 72], 25, 0, 100),
    ("Lavendel", [173, 132, 228], 30, 0, 100),
    ("Måneskinn", [139, 161, 194], 20, 0, 100),
    ("Midnatt", [59, 79, 134], 20, 0, 100),
    ("Ravglød", [255, 176, 74], 35, 1, 65),
    ("Ispuls", [98, 205, 247], 40, 1, 100),
    ("Rolig spektrum", [98, 205, 247], 35, 2, 60),
    ("Kontrastskift", [66, 107, 194], 35, 3, 80),
    ("Screen Ambience", [0, 0, 0], 40, SCREEN_AMBIENCE, 100),
    ("Album Ambience", [0, 0, 0], 40, ALBUM_AMBIENCE, 100),
];
pub fn builtin_profile(index: usize, target: usize) -> io::Result<Profile> {
    let &(_, rgb, level, effect, speed) = BUILTIN
        .get(index)
        .ok_or_else(|| Error::other("Ukjent preset."))?;
    Profile {
        target,
        rgb,
        level,
        effect,
        speed,
    }
    .validate()
}
pub const PALETTE: [(&str, [u8; 3]); 6] = [
    ("Rav", [255, 176, 74]),
    ("Isblå", [98, 205, 247]),
    ("Skog", [42, 170, 112]),
    ("Rubin", [220, 55, 68]),
    ("Perle", [234, 241, 247]),
    ("Lavendel", [169, 119, 239]),
];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Profile {
    pub target: usize,
    pub rgb: [u8; 3],
    pub level: u8,
    pub effect: usize,
    pub speed: u16,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            target: 0,
            rgb: [98, 205, 247],
            level: 40,
            effect: 0,
            speed: 100,
        }
    }
}
impl Profile {
    pub fn validate(self) -> io::Result<Self> {
        if self.target > 4
            || self.effect >= EFFECT_NAMES.len()
            || !(1..=100).contains(&self.level)
            || (self.effect == ALBUM_AMBIENCE && self.level > ALBUM_BRIGHTNESS_CAP)
            || !(25..=200).contains(&self.speed)
            || (self.selected(2) && self.effect != 0)
        {
            return Err(Error::other(
                "Ugyldig lysoppsett. Govee og Alle støtter kun fast farge.",
            ));
        }
        Ok(self)
    }
}
pub fn rgb(s: &str) -> io::Result<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|x| x.is_ascii_hexdigit()) {
        return Err(Error::other("Skriv seks heksadesimale tegn."));
    }
    let [_, r, g, b] = u32::from_str_radix(s, 16).unwrap().to_be_bytes();
    Ok([r, g, b])
}
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("{r:02X}{g:02X}{b:02X}")
}
pub fn scale(c: [u8; 3], v: f32) -> [u8; 3] {
    c.map(|x| (x as f32 * v).round() as u8)
}
impl Profile {
    pub fn frame(self, elapsed: f32) -> [u8; 3] {
        let t = elapsed * self.speed as f32 / 100.;
        match self.effect {
            1 => scale(self.rgb, 0.6 + 0.4 * (t * 1.256637).cos()),
            2 => [0., 4., 2.]
                .map(|x| (((t * 0.6 + x) % 6. - 3.).abs() - 1.).clamp(0., 1.))
                .map(|v| (255. * v) as u8),
            // Gradual complementary-color cycle, no per-key "wave" claim
            // until the backend exposes a verified per-LED transport.
            3 => {
                let blend = 0.5 - 0.5 * (t * 0.7853982).cos();
                self.rgb
                    .map(|v| (v as f32 * (1. - blend) + (255 - v) as f32 * blend).round() as u8)
            }
            _ => self.rgb,
        }
    }
    pub fn selected(self, i: usize) -> bool {
        (i < 3 && self.target == 3) || (i < 2 && self.target == 4) || self.target == i
    }
}
// Named local profiles are settings only. They contain no device ID/IP or
// authorization. The existing per-device apply gate remains the only way to send.
pub const PROFILE_LIMIT: usize = 32;
pub type Profiles = Vec<(String, Profile)>;
pub fn profile_name(name: &str) -> io::Result<String> {
    let n = name.trim();
    if n.is_empty() || n.encode_utf16().count() > 32 || n.chars().any(|c| c.is_control()) {
        return Err(Error::other("Profilnavn må ha 1–32 tegn."));
    }
    Ok(n.to_string())
}
pub fn profile_index(list: &Profiles, name: &str) -> Option<usize> {
    let key = name.to_lowercase();
    list.iter().position(|(n, _)| n.to_lowercase() == key)
}
pub fn encode_profiles(list: &Profiles) -> io::Result<String> {
    let mut seen: Vec<String> = Vec::new();
    if list.len() > PROFILE_LIMIT {
        return Err(Error::other("For mange profiler."));
    }
    let mut rows = Vec::new();
    for (name, p) in list {
        let n = profile_name(name)?;
        if seen.contains(&n.to_lowercase()) {
            return Err(Error::other("Duplisert profilnavn."));
        }
        seen.push(n.to_lowercase());
        p.validate()?;
        rows.push(serde_json::json!({"name":n, "target":p.target, "rgb":hex(p.rgb), "level":p.level, "effect":p.effect, "speed":p.speed}));
    }
    serde_json::to_string_pretty(&serde_json::json!({"version":1,"profiles":rows}))
        .map_err(Error::other)
}
pub fn decode_profiles(raw: &str) -> io::Result<Profiles> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(Error::other)?;
    let invalid = || Error::other("Ugyldig profilfil.");
    let rows = v["profiles"]
        .as_array()
        .filter(|a| a.len() <= PROFILE_LIMIT)
        .ok_or_else(invalid)?;
    if v["version"] != 1 || v.as_object().is_none_or(|obj| obj.len() != 2) {
        return Err(invalid());
    }
    let mut list = Profiles::new();
    for row in rows {
        if row.as_object().is_none_or(|obj| obj.len() != 6) {
            return Err(invalid());
        }
        let name = profile_name(row["name"].as_str().ok_or_else(invalid)?)?;
        if profile_index(&list, &name).is_some() {
            return Err(invalid());
        }
        let p = Profile {
            target: usize::try_from(row["target"].as_u64().ok_or_else(invalid)?)
                .map_err(Error::other)?,
            rgb: rgb(row["rgb"].as_str().ok_or_else(invalid)?)?,
            level: u8::try_from(row["level"].as_u64().ok_or_else(invalid)?)
                .map_err(Error::other)?,
            effect: usize::try_from(row["effect"].as_u64().ok_or_else(invalid)?)
                .map_err(Error::other)?,
            speed: u16::try_from(row["speed"].as_u64().ok_or_else(invalid)?)
                .map_err(Error::other)?,
        }
        .validate()?;
        list.push((name, p));
    }
    list.sort_by_key(|(n, _)| n.to_lowercase());
    Ok(list)
}
pub fn profiles_path() -> io::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("rust-rgb-profiles-studio-album.json"))
}
pub fn load_profiles() -> io::Result<Profiles> {
    let path = profiles_path()?;
    // Do not write the fallback profile schema: it cannot read the new screen effect.
    // Legacy import is read-only; explicit save writes only the dedicated new file.
    if !path.exists() {
        let spatial = path.with_file_name("rust-rgb-profiles-studio-ambience.json");
        if spatial.exists() {
            return load_profiles_at(&spatial);
        }
        return load_profiles_at(&path.with_file_name("rust-rgb-profiles-v2.json"));
    }
    load_profiles_at(&path)
}
fn reject_reparse(path: &std::path::Path) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const REPARSE: u32 = 0x400;
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_attributes() & REPARSE != 0 => {
            Err(Error::other("Profile path is a reparse point"))
        }
        Ok(m) if !m.is_file() => Err(Error::other("Profile path is not a regular file")),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
fn load_profiles_at(path: &std::path::Path) -> io::Result<Profiles> {
    reject_reparse(path)?;
    let f = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut raw = String::new();
    f.take(65537).read_to_string(&mut raw)?;
    if raw.len() > 65536 {
        return Err(Error::other("Profilfil er for stor."));
    }
    decode_profiles(&raw)
}
pub fn save_profiles(list: &Profiles) -> io::Result<()> {
    save_profiles_at(&profiles_path()?, list)
}
fn save_profiles_at(path: &std::path::Path, list: &Profiles) -> io::Result<()> {
    reject_reparse(path)?;
    let json = encode_profiles(list)?;
    let temp = path.with_extension("tmp");
    // Create only our private temporary file; an interrupted save leaves the old
    // JSON intact. Existing stale temp is a clear error, never silently deleted.
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = f.write_all(json.as_bytes()).and_then(|_| f.sync_all());
    drop(f);
    let result = result
        .and_then(|_| reject_reparse(path))
        .and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn read_speed(text: &str, effect: usize) -> io::Result<u16> {
    let speed = text.parse::<u16>().ok().filter(|v| (25..=200).contains(v));
    if effect == 0 {
        Ok(speed.unwrap_or(100))
    } else {
        speed.ok_or_else(|| Error::other("Velg hastighet fra 25 til 200 %."))
    }
}
fn govee_readout(snapshot: govee::StatusSnapshot, excluded: usize) -> String {
    let state = snapshot.state;
    let tag = if snapshot.is_fresh() {
        "Sist lest"
    } else {
        "Utdatert status"
    };
    if !state.on {
        format!("{tag}: Av · {excluded} utelatt")
    } else {
        let color = if state.kelvin > 0 {
            format!("{}K", state.kelvin)
        } else {
            format!("#{}", hex(state.rgb))
        };
        format!(
            "{tag}: På, {}%, {color} · {excluded} utelatt",
            state.brightness
        )
    }
}
// This chooser never starts an executable. The reviewed backend module verifies
// the running owner of 127.0.0.1:6742, its pinned handle and complete package.
#[test]
fn effects() {
    assert_eq!(rgb("#00ff88").unwrap(), [0, 255, 136]);
    assert!(rgb("zzzzzz").is_err());
    assert_eq!(scale([200, 20, 0], 0.5), [100, 10, 0]);
    let p = Profile {
        effect: 2,
        ..Default::default()
    };
    assert_eq!(p.frame(0.), [255, 0, 0]);
    assert_eq!(p.frame(5.), [0, 255, 255]);
}

#[test]
fn all_and_profile_targets_preserve_govee_gate() {
    for target in 0..4 {
        let p = Profile {
            target,
            ..Default::default()
        };
        assert_eq!(p.selected(2), target == 2 || target == 3);
    }
    assert!(
        Profile {
            target: 3,
            effect: 1,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn palette_speed_and_named_profile_roundtrip() {
    for (name, color) in PALETTE {
        assert!(!name.is_empty());
        assert_eq!(rgb(&hex(color)).unwrap(), color);
    }
    let original = Profile {
        target: 1,
        rgb: PALETTE[0].1,
        level: 67,
        effect: 3,
        speed: 150,
    };
    let list = vec![("Evening".to_string(), original)];
    let json = encode_profiles(&list).unwrap();
    assert!(!json.contains("device_id"));
    assert_eq!(decode_profiles(&json).unwrap(), list);
    assert_eq!(profile_index(&list, "evening"), Some(0));
    let slow = Profile {
        speed: 50,
        ..original
    };
    let fast = Profile {
        speed: 100,
        ..original
    };
    assert_eq!(slow.frame(2.), fast.frame(1.));
    assert_eq!(original.frame(0.), original.rgb);
    assert_ne!(original.frame(2.), original.rgb);
    assert!(profile_name("").is_err());
    assert!(profile_name(&"x".repeat(33)).is_err());
    assert!(profile_name("bad\nname").is_err());
    assert!(encode_profiles(&vec![("Same".into(), original), ("same".into(), original)]).is_err());
    for invalid in [
        Profile {
            target: 5,
            ..original
        },
        Profile {
            level: 0,
            ..original
        },
        Profile {
            speed: 24,
            ..original
        },
        Profile {
            speed: 201,
            ..original
        },
        Profile {
            effect: 6,
            ..original
        },
        Profile {
            target: 2,
            ..original
        },
        Profile {
            target: 3,
            ..original
        },
    ] {
        assert!(invalid.validate().is_err());
    }
    let static_all = Profile {
        target: 3,
        effect: 0,
        ..original
    };
    assert!(static_all.validate().is_ok());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["profiles"][0]["device_id"] = serde_json::json!("not-authority");
    assert!(decode_profiles(&value.to_string()).is_err());
    assert!(decode_profiles(r#"{"version":2,"profiles":[]}"#).is_err());
    assert!(decode_profiles(r#"{"version":1,"profiles":[{"name":"bad","target":3,"rgb":"FF0000","level":100,"effect":1,"speed":100}]}"#).is_err());
}
#[test]
fn atomic_profile_file_fixture() -> io::Result<()> {
    let dir =
        std::env::temp_dir().join(format!("rustrgb-v2-profile-fixture-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("settings.json");
    let result = (|| {
        assert!(load_profiles_at(&path)?.is_empty());
        let a = vec![("First".into(), Profile::default())];
        save_profiles_at(&path, &a)?;
        assert_eq!(load_profiles_at(&path)?, a);
        let b = vec![(
            "Second".into(),
            Profile {
                target: 3,
                effect: 0,
                ..Profile::default()
            },
        )];
        save_profiles_at(&path, &b)?;
        assert_eq!(load_profiles_at(&path)?, b);
        fs::write(path.with_extension("tmp"), b"stale fixture")?;
        assert!(save_profiles_at(&path, &a).is_err());
        assert_eq!(load_profiles_at(&path)?, b);
        Ok(())
    })();
    let _ = fs::remove_file(path.with_extension("tmp"));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&dir);
    result
}

#[test]
fn builtins_and_static_speed_guards() {
    for index in 0..BUILTIN.len() {
        for target in 0..4 {
            let p = builtin_profile(index, target);
            assert_eq!(p.is_ok(), index < 16 || target < 2);
        }
    }
    assert_eq!(read_speed("nonsense", 0).unwrap(), 100);
    assert_eq!(read_speed("65", 0).unwrap(), 65);
    assert!(read_speed("201", 1).is_err());
    assert!(profile_name(&"😀".repeat(17)).is_err());
}

#[test]
fn ambience_preset_only_valid_on_usb_targets_and_group() {
    for target in 0..5 {
        let p = builtin_profile(20, target);
        assert_eq!(p.is_ok(), matches!(target, 0 | 1 | 4));
        if let Ok(p) = p {
            assert_eq!(p.effect, SCREEN_AMBIENCE);
            assert!(!p.selected(2));
            assert_eq!(p.frame(5.), [0, 0, 0]);
        }
    }
    let group = Profile {
        target: 4,
        ..Default::default()
    }
    .validate()
    .unwrap();
    assert!(group.selected(0) && group.selected(1) && !group.selected(2));
}

