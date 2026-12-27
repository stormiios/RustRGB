use serde_json::{Value, json};
use std::os::windows::io::AsRawSocket;
use std::{
    cell::Cell,
    io::{self, Error, Read},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA},
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{
        AF_INET, IP_MULTICAST_IF, IPPROTO_IP, IpDadStatePreferred, SOCKADDR_IN, WSAGetLastError,
        setsockopt,
    },
};

fn select_lan(mut ips: Vec<(u32, Ipv4Addr)>) -> io::Result<Ipv4Addr> {
    ips.sort_unstable();
    ips.dedup();
    match ips.as_slice() {
        [(_, ip)] => Ok(*ip),
        [] => Err(Error::other("Ingen aktiv fysisk IPv4-adapter for Govee.")),
        _ => Err(Error::other(
            "Flere fysiske IPv4-adresser for Govee; adaptervalg kreves.",
        )),
    }
}

fn physical_ipv4() -> io::Result<Ipv4Addr> {
    let mut size = 15 * 1024u32;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // The Windows adapter buffer contains native aligned structs and live pointers into it.
    for _ in 0..3 {
        if size > 1024 * 1024 {
            break;
        }
        let mut storage = vec![0u64; (size as usize).div_ceil(8)];
        let ptr = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        unsafe {
            let res = GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), ptr, &mut size);
            if res == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if res == ERROR_NO_DATA {
                return select_lan(Vec::new());
            }
            if res != 0 {
                return Err(Error::from_raw_os_error(res as i32));
            }
            let mut adapter = ptr;
            let mut ips = Vec::new();
            while let Some(a) = adapter.as_ref() {
                adapter = a.Next;
                if a.OperStatus != IfOperStatusUp
                    || !matches!(a.IfType, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
                {
                    continue;
                }
                let mut row: MIB_IF_ROW2 = std::mem::zeroed();
                row.InterfaceIndex = a.Anonymous1.Anonymous.IfIndex;
                // HardwareInterface is the first flag in MIB_IF_ROW2.
                if GetIfEntry2(&mut row) != 0 || row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
                {
                    continue;
                }
                let mut next = a.FirstUnicastAddress;
                while let Some(u) = next.as_ref() {
                    next = u.Next;
                    if u.DadState != IpDadStatePreferred
                        || u.Address.iSockaddrLength < std::mem::size_of::<SOCKADDR_IN>() as i32
                    {
                        continue;
                    }
                    if let Some(addr) = u.Address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() {
                        if addr.sin_family == AF_INET {
                            let ip = Ipv4Addr::from(addr.sin_addr.S_un.S_addr.to_ne_bytes());
                            if ip.is_private() {
                                ips.push((row.InterfaceIndex, ip));
                            }
                        }
                    }
                }
            }
            return select_lan(ips);
        }
    }
    Err(Error::other(
        "Kunne ikke lese nettverksadaptere; prov igjen.",
    ))
}

fn use_multicast_interface(socket: &UdpSocket, local: Ipv4Addr) -> io::Result<()> {
    // Windows's default multicast route can point at a VPN/virtual NIC even with a working LAN.
    // IP_MULTICAST_IF chooses the outgoing interface; membership chooses the receiving interface.
    let octets = local.octets();
    if unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            IPPROTO_IP,
            IP_MULTICAST_IF,
            octets.as_ptr(),
            4,
        )
    } != 0
    {
        return Err(Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(())
}

#[test]
fn lan_selection_is_unambiguous() {
    let a = Ipv4Addr::new(10, 254, 77, 7);
    let b = Ipv4Addr::new(10, 254, 77, 8);
    assert_eq!(select_lan(vec![(9, a), (9, a)]).unwrap(), a);
    assert!(select_lan(Vec::new()).is_err());
    assert!(select_lan(vec![(9, a), (10, b)]).is_err());
    assert!(select_lan(vec![(9, a), (10, a)]).is_err());
}

#[test]
#[ignore = "Read-only metadata; no network requests or lighting writes"]
fn native_physical_ipv4() -> io::Result<()> {
    assert!(physical_ipv4()?.is_private());
    Ok(())
}

#[derive(Clone, PartialEq)]
pub struct Lamp {
    pub sku: String,
    ip: Ipv4Addr,
    id: String,
}
// Synthetic identity only for native permit unit tests; no device I/O.
#[cfg(all(test, feature = "native-engine"))]
pub(crate) fn native_test_lamp(other: bool) -> Lamp {
    Lamp {
        sku: "H6047".into(),
        ip: Ipv4Addr::new(192, 0, 2, if other { 2 } else { 1 }),
        id: if other {
            "02:00:00:00:00:02".into()
        } else {
            "02:00:00:00:00:01".into()
        },
    }
}

pub struct Lan {
    socket: UdpSocket,
    pub lamps: Vec<Lamp>,
    authorized: Option<Lamp>,
    observed_at: Instant,
    attempted_status: Cell<bool>,
    last_status: Cell<Option<StatusSnapshot>>,
    // Declared after socket so native Winsock startup is balanced only after
    // the socket is closed. The legacy path has no additional WSA reference.
    #[cfg(feature = "native-engine")]
    _winsock: Option<NativeWinsock>,
}

// The operator binds ONE physically verified desk device ID, never its mutable IP
// or a model shared with another room. An absent/malformed file authorizes nothing.
pub struct AllowedId(String);
impl AllowedId {
    pub fn parse(text: &str) -> io::Result<Self> {
        let v = text.trim();
        let parts: Vec<_> = v.split(':').collect();
        if !matches!(parts.len(), 6 | 8)
            || parts
                .iter()
                .any(|p| p.len() != 2 || !p.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(Error::other("Ugyldig godkjent Govee-ID."));
        }
        Ok(Self(v.to_ascii_uppercase()))
    }
    pub fn load() -> io::Result<Self> {
        let path = std::env::current_exe()?.with_file_name("govee-desk-device.txt");
        let mut file = std::fs::File::open(path)
            .map_err(|_| Error::other("PC-lys er ikke godkjent. Avventer bekreftet enhets-ID."))?;
        let mut text = String::new();
        file.by_ref().take(81).read_to_string(&mut text)?;
        if text.len() > 80 {
            return Err(Error::other("Ugyldig Govee-ID-fil."));
        }
        Self::parse(&text)
    }
    pub fn matches(&self, lamp: &Lamp) -> bool {
        lamp.sku == "H6047" && lamp.id == self.0
    }
}

fn select_approved(lamps: &[Lamp], approval: &AllowedId) -> io::Result<(Lamp, usize)> {
    let mut matches = lamps.iter().filter(|l| l.id == approval.0);
    let only = matches
        .next()
        .ok_or_else(|| Error::other("Godkjent PC-lys svarte ikke."))?;
    if matches.next().is_some()
        || !approval.matches(only)
        || lamps.iter().filter(|l| l.ip == only.ip).count() != 1
    {
        return Err(Error::other(
            "Motstridende Govee-identitet. Styring sperret.",
        ));
    }
    Ok((only.clone(), lamps.len() - 1))
}

fn exact_approval(
    lamps: &[Lamp],
    authorized: Option<&Lamp>,
    requested: &Lamp,
    current: &AllowedId,
) -> bool {
    lamps == std::slice::from_ref(requested)
        && authorized == Some(requested)
        && current.matches(requested)
}
fn parse(data: &[u8], ip: Ipv4Addr) -> Option<Lamp> {
    let v: Value = serde_json::from_slice(data).ok()?;
    let d = &v["msg"]["data"];
    let sku = d["sku"].as_str()?;
    let id = d["device"].as_str()?;
    if !ip.is_private()
        || d["ip"].as_str()?.parse::<Ipv4Addr>().ok()? != ip
        || v["msg"]["cmd"] != "scan"
        || !(8..=32).contains(&id.len())
        || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b':')
        || sku.len() != 5
        || !sku.starts_with('H')
        || !sku
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return None;
    }
    Some(Lamp {
        sku: sku.into(),
        ip,
        id: id.to_ascii_uppercase(),
    })
}
fn packet(cmd: &str, data: Value) -> String {
    json!({"msg":{"cmd":cmd,"data":data}}).to_string()
}
impl Lamp {
    pub fn key(&self) -> usize {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.id.hash(&mut h);
        h.finish() as usize | 4
    }
}
fn insert(found: &mut Vec<Lamp>, lamp: Lamp) -> io::Result<()> {
    if found.contains(&lamp) {
        return Ok(());
    }
    if found
        .iter()
        .any(|item| item.id == lamp.id || item.ip == lamp.ip)
    {
        return Err(Error::other(
            "Motstridende Govee-svar. Søk på nytt.",
        ));
    }
    found.push(lamp);
    Ok(())
}
const DISCOVERY_TTL: Duration = Duration::from_secs(10);
const STATUS_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LampStatus {
    pub on: bool,
    pub rgb: [u8; 3],
    pub brightness: u8,
    pub kelvin: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct StatusSnapshot {
    pub state: LampStatus,
    received_at: Instant,
}
impl StatusSnapshot {
    pub fn age(&self) -> Duration {
        self.received_at.elapsed()
    }
    pub fn is_fresh(&self) -> bool {
        self.age() <= STATUS_TTL
    }
}

fn scan_conflicts(approved: &Lamp, observed: &Lamp) -> bool {
    (approved.id == observed.id || approved.ip == observed.ip) && approved != observed
}

fn status_packet(
    approved: &Lamp,
    source: Ipv4Addr,
    bytes: &[u8],
) -> io::Result<Option<LampStatus>> {
    if let Some(observed) = parse(bytes, source) {
        if scan_conflicts(approved, &observed) {
            return Err(Error::other("Govee-identitet endret. Styring sperret."));
        }
        return Ok(None);
    }
    if source != approved.ip {
        return Ok(None);
    }
    let malformed = || Error::other("Ugyldig Govee-status fra godkjent adresse.");
    let v: Value = serde_json::from_slice(bytes).map_err(|_| malformed())?;
    if v["msg"]["cmd"] == "scan" {
        // A same-address discovery packet that failed identity validation is not harmless.
        return Err(malformed());
    }
    if v["msg"]["cmd"] != "devStatus" {
        return Ok(None);
    }
    let d = &v["msg"]["data"];
    let on = match d["onOff"].as_u64() {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(malformed()),
    };
    let level = d["brightness"]
        .as_u64()
        .filter(|&n| n <= 100 && (!on || n > 0))
        .ok_or_else(malformed)?;
    let component = |k: &str| {
        d["color"][k]
            .as_u64()
            .filter(|&n| n <= 255)
            .map(|n| n as u8)
            .ok_or_else(malformed)
    };
    let kelvin = d["colorTemInKelvin"]
        .as_u64()
        .filter(|&n| n == 0 || (2000..=9000).contains(&n))
        .ok_or_else(malformed)?;
    Ok(Some(LampStatus {
        on,
        rgb: [component("r")?, component("g")?, component("b")?],
        brightness: level as u8,
        kelvin: kelvin as u16,
    }))
}

fn merge_status(
    state: &mut Option<StatusSnapshot>,
    next: LampStatus,
    received_at: Instant,
) -> io::Result<()> {
    match state {
        Some(old) if old.state != next => {
            Err(Error::other("Motstridende Govee-status. Sok pa nytt."))
        }
        Some(_) => Ok(()), // Identical duplicates cannot refresh the first response's age.
        None => {
            *state = Some(StatusSnapshot {
                state: next,
                received_at,
            });
            Ok(())
        }
    }
}

fn take_static_permit(
    cache: &Cell<Option<StatusSnapshot>>,
    level: u8,
    first: bool,
) -> io::Result<StatusSnapshot> {
    let proof = cache
        .take()
        .ok_or_else(|| Error::other("Govee krever ny identitetskontroll og status."))?;
    if !first || !(1..=100).contains(&level) || !proof.state.on || !proof.is_fresh() {
        return Err(Error::other(
            "Govee krever fersk pa-status og fast farge; ingen skriving.",
        ));
    }
    Ok(proof)
}

fn discard_pending_packet(approved: &Lamp, source: Ipv4Addr, bytes: &[u8]) -> io::Result<()> {
    // Apply the same validation as fresh replies, but never save old status data.
    status_packet(approved, source, bytes).map(|_| ())
}
fn drain_pending(socket: &UdpSocket, approved: &Lamp) -> io::Result<()> {
    // A devStatus response has no transaction ID. Discard queued datagrams before
    // the single explicit request; never reuse a previous response as fresh proof.
    socket.set_nonblocking(true)?;
    let result = (|| {
        let mut buf = [0u8; 2048];
        for _ in 0..64 {
            match socket.recv_from(&mut buf) {
                Ok((n, SocketAddr::V4(src))) => {
                    discard_pending_packet(approved, *src.ip(), &buf[..n])?;
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Err(Error::other("For mye Govee-trafikk. Sok pa nytt."))
    })();
    let restored = socket.set_nonblocking(false);
    result.and(restored)
}
// Native mode requires real exclusive ownership of the IPv4 wildcard port.
// SO_EXCLUSIVEADDRUSE is defined by Microsoft's Winsock2.h as ~SO_REUSEADDR.
// Set before bind; never set a reuse option and never try another port.
// https://learn.microsoft.com/windows/win32/winsock/so-exclusiveaddruse
#[cfg(feature = "native-engine")]
struct NativeWinsock;
#[cfg(feature = "native-engine")]
impl Drop for NativeWinsock {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Networking::WinSock::WSACleanup();
        }
    }
}
#[cfg(feature = "native-engine")]
fn native_socket() -> io::Result<(UdpSocket, NativeWinsock)> {
    use std::os::windows::io::FromRawSocket;
    use windows_sys::Win32::Networking::WinSock::*;
    unsafe {
        let mut data: WSADATA = std::mem::zeroed();
        let code = WSAStartup(0x0202, &mut data);
        if code != 0 {
            return Err(Error::from_raw_os_error(code));
        }
        let startup = NativeWinsock;
        if data.wVersion != 0x0202 {
            return Err(Error::other("Winsock 2.2 unavailable"));
        }
        let raw = socket(AF_INET as i32, SOCK_DGRAM, IPPROTO_UDP);
        if raw == INVALID_SOCKET {
            return Err(Error::from_raw_os_error(WSAGetLastError()));
        }
        struct RawSocket(SOCKET);
        impl Drop for RawSocket {
            fn drop(&mut self) {
                unsafe {
                    closesocket(self.0);
                }
            }
        }
        let raw = RawSocket(raw);
        let on: i32 = 1;
        if setsockopt(
            raw.0,
            SOL_SOCKET,
            !SO_REUSEADDR,
            (&on as *const i32).cast(),
            4,
        ) != 0
        {
            return Err(Error::other("Exclusive Govee socket option unavailable"));
        }
        let addr = SOCKADDR_IN {
            sin_family: AF_INET,
            sin_port: 4002u16.to_be(),
            sin_addr: std::mem::zeroed(),
            sin_zero: [0; 8],
        };
        if bind(
            raw.0,
            (&addr as *const SOCKADDR_IN).cast(),
            std::mem::size_of::<SOCKADDR_IN>() as i32,
        ) != 0
        {
            return Err(Error::other(
                "Exclusive Govee UDP 4002 unavailable; close competing controller",
            ));
        }
        let socket = UdpSocket::from_raw_socket(raw.0 as _);
        std::mem::forget(raw);
        Ok((socket, startup))
    }
}

impl Lan {
    pub fn discover() -> io::Result<Self> {
        let socket = UdpSocket::bind("0.0.0.0:4002")
            .map_err(|_| Error::other("Govee-port 4002 opptatt eller sperret"))?;
        Self::discover_inner(
            socket,
            || Ok(()),
            #[cfg(feature = "native-engine")]
            None,
        )
    }

    #[cfg(feature = "native-engine")]
    pub(crate) fn discover_guarded(
        mut authorize: impl FnMut() -> io::Result<()>,
    ) -> io::Result<Self> {
        authorize()?;
        let (socket, startup) = native_socket()?;
        Self::discover_inner(socket, authorize, Some(startup))
    }

    fn discover_inner(
        socket: UdpSocket,
        mut authorize: impl FnMut() -> io::Result<()>,
        #[cfg(feature = "native-engine")] winsock: Option<NativeWinsock>,
    ) -> io::Result<Self> {
        // This local owner also ensures socket is destroyed before balancing
        // Winsock startup on every error path.
        struct BoundSocket {
            socket: UdpSocket,
            #[cfg(feature = "native-engine")]
            winsock: Option<NativeWinsock>,
        }
        let bound = BoundSocket {
            socket,
            #[cfg(feature = "native-engine")]
            winsock,
        };
        let socket = &bound.socket;
        authorize()?;
        socket.set_read_timeout(Some(Duration::from_millis(150)))?;
        let group = Ipv4Addr::new(239, 255, 255, 250);
        authorize()?;
        let local = physical_ipv4()?;
        use_multicast_interface(&socket, local)?;
        socket.join_multicast_v4(&group, &local)?;
        authorize()?;
        socket.send_to(
            packet("scan", json!({"account_topic":"reserve"})).as_bytes(),
            (group, 4001),
        )?;
        let start = Instant::now();
        let mut found = Vec::new();
        let mut buf = [0; 2048];
        while start.elapsed() < Duration::from_millis(1800) {
            authorize()?;
            match socket.recv_from(&mut buf) {
                Ok((n, SocketAddr::V4(src))) => {
                    if let Some(lamp) = parse(&buf[..n], *src.ip()) {
                        insert(&mut found, lamp)?;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => return Err(e),
                _ => (),
            }
        }
        authorize()?;
        if found.is_empty() {
            return Err(Error::other("Ingen svar. Sjekk LAN Control."));
        }
        found.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Self {
            socket: bound.socket,
            lamps: found,
            authorized: None,
            observed_at: start,
            attempted_status: Cell::new(false),
            last_status: Cell::new(None),
            #[cfg(feature = "native-engine")]
            _winsock: bound.winsock,
        })
    }
    pub fn restrict(&mut self, approval: &AllowedId) -> io::Result<usize> {
        self.authorized = None;
        self.last_status.set(None);
        let (only, excluded) = select_approved(&self.lamps, approval)?;
        self.authorized = Some(only.clone());
        self.lamps = vec![only];
        Ok(excluded)
    }
    fn check_approved(&self, lamp: &Lamp) -> io::Result<()> {
        let current = AllowedId::load()?;
        if self.observed_at.elapsed() > DISCOVERY_TTL
            || !exact_approval(&self.lamps, self.authorized.as_ref(), lamp, &current)
        {
            return Err(Error::other(
                "Govee-identitet ikke bekreftet. Søk på nytt.",
            ));
        }
        Ok(())
    }
    pub fn read_status(&self, lamp: &Lamp) -> io::Result<StatusSnapshot> {
        self.read_status_guarded(lamp, || Ok(()))
    }
    pub(crate) fn read_status_guarded(
        &self,
        lamp: &Lamp,
        mut authorize: impl FnMut() -> io::Result<()>,
    ) -> io::Result<StatusSnapshot> {
        authorize()?;
        self.last_status.set(None);
        self.check_approved(lamp)?;
        if self.attempted_status.replace(true) {
            return Err(Error::other("Govee-status krever ny identitetskontroll."));
        }
        authorize()?;
        drain_pending(&self.socket, lamp)?;
        self.check_approved(lamp)?;
        let request = packet("devStatus", json!({}));
        send_authorized(
            request.as_bytes(),
            &mut authorize,
            || self.check_approved(lamp),
            |bytes| self.socket.send_to(bytes, (lamp.ip, 4003)),
        )?;
        let start = Instant::now();
        let mut state = None;
        let mut buf = [0; 2048];
        while start.elapsed() < Duration::from_millis(1400) {
            authorize()?;
            match self.socket.recv_from(&mut buf) {
                Ok((n, SocketAddr::V4(src))) => {
                    if let Some(next) = status_packet(lamp, *src.ip(), &buf[..n])? {
                        merge_status(&mut state, next, Instant::now())?;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => return Err(e),
                _ => (),
            }
        }
        authorize()?;
        self.check_approved(lamp)?;
        let snapshot = state.ok_or_else(|| Error::other("Govee svarte ikke med gyldig status."))?;
        self.last_status.set(Some(snapshot));
        Ok(snapshot)
    }
    // Existing callers use this before APPLY; an off device is online but must
    // not be powered on as a side effect of a color write.
    pub fn check_status(&self, lamp: &Lamp) -> io::Result<StatusSnapshot> {
        let status = self.read_status(lamp)?;
        if !status.state.on {
            self.last_status.set(None);
            return Err(Error::other(
                "Govee er av. Slå på PC-lyset først.",
            ));
        }
        Ok(status)
    }
    pub fn color_guarded(
        &self,
        lamp: &Lamp,
        rgb: [u8; 3],
        level: u8,
        first: bool,
        authorize: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        self.color_guarded_progress(lamp, rgb, level, first, authorize, |_| {})
    }

    // Observer only receives fixed phases, never address, ID, packet or color.
    pub(crate) fn color_guarded_progress(
        &self,
        lamp: &Lamp,
        [r, g, b]: [u8; 3],
        level: u8,
        first: bool,
        mut authorize: impl FnMut() -> io::Result<()>,
        progress: impl FnMut(ColorSendPhase),
    ) -> io::Result<()> {
        let progress = std::cell::RefCell::new(progress);
        let progress = |phase| (progress.borrow_mut())(phase);
        progress(ColorSendPhase::Status);
        let proof = take_static_permit(&self.last_status, level, first)?;
        let mut send = |cmd: &str, data: Value| {
            progress(ColorSendPhase::Identity);
            self.check_approved(lamp)?;
            progress(ColorSendPhase::Status);
            if !proof.is_fresh() {
                return Err(Error::other("Govee-status utlopte. Sok pa nytt."));
            }
            let request = packet(cmd, data);
            send_authorized(
                request.as_bytes(),
                &mut || {
                    progress(ColorSendPhase::Guard);
                    authorize()
                },
                || {
                    // The native guard can take substantial time (ACL/process checks).
                    // Recheck the exact approved identity and status freshness after
                    // it succeeds, not merely before it begins.
                    progress(ColorSendPhase::Identity);
                    self.check_approved(lamp)?;
                    progress(ColorSendPhase::Status);
                    if !proof.is_fresh() {
                        return Err(Error::other("Govee-status utlopte. Sok pa nytt."));
                    }
                    Ok(())
                },
                |bytes| {
                    progress(if cmd == "brightness" {
                        ColorSendPhase::BrightnessAttempt
                    } else {
                        ColorSendPhase::ColorAttempt
                    });
                    self.socket.send_to(bytes, (lamp.ip, 4003))
                },
            )
        };
        send("brightness", json!({"value":level}))?;
        send(
            "colorwc",
            json!({"color":{"r":r,"g":g,"b":b},"colorTemInKelvin":0}),
        )?;
        // UDP sends do not acknowledge that the lamp applied the requested state.
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorSendPhase {
    Identity,
    Status,
    Guard,
    BrightnessAttempt,
    ColorAttempt,
}

fn send_authorized(
    bytes: &[u8],
    authorize: &mut impl FnMut() -> io::Result<()>,
    recheck: impl FnOnce() -> io::Result<()>,
    send: impl FnOnce(&[u8]) -> io::Result<usize>,
) -> io::Result<()> {
    authorize()?;
    recheck()?;
    if send(bytes)? != bytes.len() {
        return Err(Error::other("Govee-kommando ble ikke sendt."));
    }
    Ok(())
}
#[test]
fn cancel_between_govee_datagrams_blocks_second() {
    let mut checks = 0;
    let mut packets = Vec::new();
    let mut authorize = || {
        checks += 1;
        if checks == 1 {
            Ok(())
        } else {
            Err(Error::other("cancelled"))
        }
    };
    send_authorized(b"brightness", &mut authorize, || Ok(()), |b| {
        packets.push(b.to_vec());
        Ok(b.len())
    })
    .unwrap();
    assert!(
        send_authorized(b"colorwc", &mut authorize, || Ok(()), |b| {
            packets.push(b.to_vec());
            Ok(b.len())
        })
        .is_err()
    );
    assert_eq!(packets, vec![b"brightness".to_vec()]);
    assert_eq!(checks, 2);
}
#[test]
fn freshness_rechecked_after_slow_guard_before_datagram() {
    let status = StatusSnapshot {
        state: LampStatus { on: true, rgb: [1, 2, 3], brightness: 50, kelvin: 0 },
        received_at: Instant::now(),
    };
    let observed = Cell::new(status);
    let discovery_fresh = Cell::new(true);
    let sent = Cell::new(0);
    // Model a slow ACL/process gate without sleeping or invoking any native I/O.
    let mut stale_status_guard = || {
        observed.set(StatusSnapshot {
            received_at: Instant::now() - STATUS_TTL - Duration::from_secs(1),
            ..status
        });
        Ok(())
    };
    assert!(observed.get().is_fresh());
    assert!(send_authorized(
        b"colorwc", &mut stale_status_guard,
        || if observed.get().is_fresh() { Ok(()) } else { Err(Error::other("stale status")) },
        |bytes| { sent.set(sent.get() + 1); Ok(bytes.len()) },
    ).is_err());
    let mut stale_discovery_guard = || { discovery_fresh.set(false); Ok(()) };
    assert!(discovery_fresh.get());
    assert!(send_authorized(
        b"devStatus", &mut stale_discovery_guard,
        || if discovery_fresh.get() { Ok(()) } else { Err(Error::other("stale discovery")) },
        |bytes| { sent.set(sent.get() + 1); Ok(bytes.len()) },
    ).is_err());
    assert_eq!(sent.get(), 0);
}

#[test]
fn discovery() {
    let data = packet(
        "scan",
        json!({"sku":"H1234","device":"02:00:00:00:00:01","ip":"10.254.77.1"}),
    );
    assert!(parse(data.as_bytes(), Ipv4Addr::new(10, 254, 77, 1)).is_some());
    assert!(parse(data.as_bytes(), Ipv4Addr::new(10, 254, 77, 9)).is_none());
    let a = parse(data.as_bytes(), Ipv4Addr::new(10, 254, 77, 1)).unwrap();
    let mut b = a.clone();
    let mut list = vec![];
    insert(&mut list, a.clone()).unwrap();
    insert(&mut list, a).unwrap();
    assert_eq!(list.len(), 1);
    b.ip = Ipv4Addr::new(10, 254, 77, 9);
    assert!(insert(&mut list, b.clone()).is_err());
    b.id = "02:00:00:00:00:02".into();
    insert(&mut list, b).unwrap();
    assert_eq!(list.len(), 2);
    assert!(parse(b"{}", Ipv4Addr::LOCALHOST).is_none());
}
#[test]
#[ignore = "Read-only approved desk identity and status; no color writes"]
fn h6047() -> io::Result<()> {
    super::free()?;
    let mut lan = Lan::discover()?;
    lan.restrict(&AllowedId::load()?)?;
    super::free()?;
    lan.check_status(&lan.lamps[0])?;
    Ok(())
}

#[test]
fn desk_identity_allowlist() {
    let approved = AllowedId::parse("02:00:00:00:00:00:00:03").unwrap();
    let other_id = AllowedId::parse("02:00:00:00:00:00:00:04").unwrap();
    let desk = Lamp {
        sku: "H6047".into(),
        ip: Ipv4Addr::new(10, 254, 77, 2),
        id: approved.0.clone(),
    };
    let other = Lamp {
        sku: "H6047".into(),
        ip: Ipv4Addr::new(10, 254, 77, 10),
        id: other_id.0.clone(),
    };
    let found = vec![other.clone(), desk.clone()];
    let (selected, excluded) = select_approved(&found, &approved).unwrap();
    assert!(selected == desk);
    assert_eq!(excluded, 1);
    assert!(select_approved(&[other.clone()], &approved).is_err());
    assert!(select_approved(&[desk.clone(), desk.clone()], &approved).is_err());
    let mut conflict = other.clone();
    conflict.ip = desk.ip;
    assert!(select_approved(&[desk.clone(), conflict], &approved).is_err());
    let mut wrong_sku = desk.clone();
    wrong_sku.sku = "H1234".into();
    assert!(select_approved(&[wrong_sku], &approved).is_err());
    let mut changed_ip = desk.clone();
    changed_ip.ip = other.ip;
    assert!(select_approved(&[desk.clone(), changed_ip.clone()], &approved).is_err());
    assert!(exact_approval(
        &[desk.clone()],
        Some(&desk),
        &desk,
        &approved
    ));
    assert!(!exact_approval(&found, Some(&desk), &desk, &approved));
    assert!(!exact_approval(
        &[desk.clone()],
        Some(&desk),
        &other,
        &approved
    ));
    assert!(!exact_approval(&[desk.clone()], None, &desk, &approved));
    assert!(!exact_approval(
        &[desk.clone()],
        Some(&desk),
        &changed_ip,
        &approved
    ));
    assert!(!exact_approval(
        &[desk.clone()],
        Some(&desk),
        &desk,
        &other_id
    ));
    for bad in [
        "",
        "H6047",
        "10.254.77.2",
        "aa:01",
        "02:00:00:00:00:00:00:03\n02:00:00:00:00:00:00:04",
    ] {
        assert!(AllowedId::parse(bad).is_err());
    }
}

#[test]
fn status_validation_and_reassignment() {
    let desk = Lamp {
        sku: "H6047".into(),
        ip: Ipv4Addr::new(10, 254, 77, 3),
        id: "02:00:00:00:00:05".into(),
    };
    let other = Ipv4Addr::new(10, 254, 77, 4);
    let good =
        json!({"onOff":1,"brightness":52,"color":{"r":12,"g":34,"b":56},"colorTemInKelvin":0});
    let valid = packet("devStatus", good.clone());
    let state = status_packet(&desk, desk.ip, valid.as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(
        state,
        LampStatus {
            on: true,
            rgb: [12, 34, 56],
            brightness: 52,
            kelvin: 0
        }
    );
    assert!(
        status_packet(&desk, other, valid.as_bytes())
            .unwrap()
            .is_none()
    );
    let off = packet(
        "devStatus",
        json!({"onOff":0,"brightness":0,"color":{"r":0,"g":255,"b":0},"colorTemInKelvin":4500}),
    );
    let off = status_packet(&desk, desk.ip, off.as_bytes())
        .unwrap()
        .unwrap();
    assert!(!off.on);
    assert_eq!(off.brightness, 0);
    assert_eq!(off.kelvin, 4500);
    for (field, value) in [
        ("onOff", json!(2)),
        ("onOff", json!("1")),
        ("brightness", json!(0)),
        ("brightness", json!(101)),
        ("brightness", json!(-1)),
        ("color", json!({"r":256,"g":0,"b":0})),
        ("color", json!({"r":0,"g":"0","b":0})),
        ("colorTemInKelvin", json!(1999)),
        ("colorTemInKelvin", json!(9001)),
        ("colorTemInKelvin", Value::Null),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        assert!(status_packet(&desk, desk.ip, packet("devStatus", bad).as_bytes()).is_err());
    }
    assert!(status_packet(&desk, desk.ip, b"not-json").is_err());
    let same = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:05","ip":"10.254.77.3"}),
    );
    assert!(
        status_packet(&desk, desk.ip, same.as_bytes())
            .unwrap()
            .is_none()
    );
    let same_address_other_id = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:06","ip":"10.254.77.3"}),
    );
    assert!(status_packet(&desk, desk.ip, same_address_other_id.as_bytes()).is_err());
    let same_id_other_address = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:05","ip":"10.254.77.4"}),
    );
    assert!(status_packet(&desk, other, same_id_other_address.as_bytes()).is_err());
    let different = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:06","ip":"10.254.77.4"}),
    );
    assert!(
        status_packet(&desk, other, different.as_bytes())
            .unwrap()
            .is_none()
    );
    let malformed_scan = packet("scan", json!({}));
    assert!(status_packet(&desk, desk.ip, malformed_scan.as_bytes()).is_err());
}

#[test]
fn status_freshness_conflict_and_single_static_permit() {
    let state = LampStatus {
        on: true,
        rgb: [10, 20, 30],
        brightness: 50,
        kelvin: 0,
    };
    let now = Instant::now();
    let older = now - STATUS_TTL - Duration::from_secs(1);
    let mut observed = None;
    merge_status(&mut observed, state, older).unwrap();
    merge_status(&mut observed, state, now).unwrap();
    let stale = observed.unwrap();
    assert!(!stale.is_fresh());
    assert!(stale.age() >= STATUS_TTL);
    let mut changed = state;
    changed.rgb = [0, 0, 0];
    assert!(merge_status(&mut observed, changed, now).is_err());

    let fresh = StatusSnapshot {
        state,
        received_at: now,
    };
    assert!(fresh.is_fresh());
    let cache = Cell::new(Some(fresh));
    assert!(take_static_permit(&cache, 50, true).is_ok());
    assert!(take_static_permit(&cache, 50, true).is_err());
    for (snapshot, level, first) in [
        (fresh, 50, false),
        (fresh, 0, true),
        (fresh, 101, true),
        (stale, 50, true),
        (
            StatusSnapshot {
                state: LampStatus { on: false, ..state },
                received_at: now,
            },
            50,
            true,
        ),
    ] {
        cache.set(Some(snapshot));
        assert!(take_static_permit(&cache, level, first).is_err());
        assert!(cache.get().is_none());
    }
}

#[test]
fn prequeued_packets_do_not_bypass_validation_or_refresh_permit() {
    let desk = Lamp {
        sku: "H6047".into(),
        ip: Ipv4Addr::new(10, 254, 77, 5),
        id: "02:00:00:00:00:05".into(),
    };
    let other = Ipv4Addr::new(10, 254, 77, 6);
    // Simulated queued UDP datagrams: this is the exact drain_pending validator,
    // not a real socket, app allowlist, or hardware request.
    let stale_reply = packet(
        "devStatus",
        json!({"onOff":1,"brightness":55,"color":{"r":10,"g":20,"b":30},"colorTemInKelvin":0}),
    );
    let malformed = packet("scan", json!({}));
    let same_address_conflict = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:06","ip":"10.254.77.5"}),
    );
    let same_id_conflict = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:05","ip":"10.254.77.6"}),
    );
    let same_identity = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:05","ip":"10.254.77.5"}),
    );
    let other_identity = packet(
        "scan",
        json!({"sku":"H6047","device":"02:00:00:00:00:06","ip":"10.254.77.6"}),
    );
    assert!(discard_pending_packet(&desk, desk.ip, malformed.as_bytes()).is_err());
    assert!(discard_pending_packet(&desk, desk.ip, same_address_conflict.as_bytes()).is_err());
    assert!(discard_pending_packet(&desk, other, same_id_conflict.as_bytes()).is_err());
    assert!(discard_pending_packet(&desk, desk.ip, same_identity.as_bytes()).is_ok());
    assert!(discard_pending_packet(&desk, other, other_identity.as_bytes()).is_ok());
    assert!(discard_pending_packet(&desk, desk.ip, b"not-json").is_err());
    assert!(discard_pending_packet(&desk, desk.ip, stale_reply.as_bytes()).is_ok());
    assert!(discard_pending_packet(&desk, other, stale_reply.as_bytes()).is_ok());
    let cache = Cell::new(None);
    assert!(discard_pending_packet(&desk, desk.ip, stale_reply.as_bytes()).is_ok());
    assert!(take_static_permit(&cache, 55, true).is_err()); // discarded status added no permit
    let state = status_packet(&desk, desk.ip, stale_reply.as_bytes())
        .unwrap()
        .unwrap();
    let now = Instant::now();
    let stale = StatusSnapshot {
        state,
        received_at: now - STATUS_TTL - Duration::from_secs(1),
    };
    cache.set(Some(stale));
    assert!(discard_pending_packet(&desk, desk.ip, stale_reply.as_bytes()).is_ok());
    assert_eq!(cache.get().unwrap().received_at, stale.received_at);
    assert!(take_static_permit(&cache, 55, true).is_err());
    let fresh = StatusSnapshot {
        state,
        received_at: now,
    };
    cache.set(Some(fresh));
    assert!(discard_pending_packet(&desk, desk.ip, stale_reply.as_bytes()).is_ok());
    assert_eq!(cache.get().unwrap().received_at, fresh.received_at);
    assert!(take_static_permit(&cache, 55, true).is_ok());
    assert!(take_static_permit(&cache, 55, true).is_err());
}
