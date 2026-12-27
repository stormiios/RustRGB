//! Explicit real-mode UI adapter. Never constructed in default preview.
use rustrgb::{ALBUM_AMBIENCE, Command, Controller, DeviceState, Profile, Snapshot, SpatialPlan};
use std::path::PathBuf;
pub struct Live {
    controller: Option<Controller>,
    pub snapshot: Snapshot,
    pub path: String,
    pub feedback: String,
    pub pending: Option<Profile>,
    pub pending_spatial: Option<SpatialPlan>,
    pub closing: bool,
    pub close_ready: bool,
}
impl Live {
    pub fn new() -> Self {
        match Controller::new() {
            Ok(c) => {
                let snapshot = c.snapshot();
                Self {
                    controller: Some(c),
                    snapshot,
                    path: String::new(),
                    feedback: "Ingen enheter søkt. Koble til en eksisterende OpenRGB i Enheter."
                        .into(),
                    pending: None,
                    pending_spatial: None,
                    closing: false,
                    close_ready: false,
                }
            }
            Err(e) => Self {
                controller: None,
                snapshot: Snapshot::default(),
                path: String::new(),
                feedback: format!("LIVE låst: {e}"),
                pending: None,
                pending_spatial: None,
                closing: false,
                close_ready: false,
            },
        }
    }
    pub fn available(&self) -> bool {
        self.controller.is_some()
    }
    pub fn poll(&mut self) {
        if let Some(c) = &self.controller {
            let s = c.snapshot();
            // Report actual worker state. Never synthesize successful Apply.
            if s.message != self.snapshot.message
                || s.busy != self.snapshot.busy
                || s.active != self.snapshot.active
                || s.screen_ambience_active != self.snapshot.screen_ambience_active
                || s.spatial_active != self.snapshot.spatial_active
                || s.album_ambience_active != self.snapshot.album_ambience_active
            {
                self.feedback = s.message.clone();
            }
            self.snapshot = s;
        }
        if self.pending.is_none() {
            self.pending_spatial = None;
        }
        if self.closing
            && !self.snapshot.busy
            && !self.snapshot.active
            && !self.snapshot.screen_ambience_active
            && !self.snapshot.album_ambience_active
        {
            self.close_ready = true;
        }
    }
    pub fn idle(&self) -> bool {
        self.available() && !self.closing && !self.snapshot.busy
    }
    pub fn submit(&mut self, cmd: Command) -> bool {
        if !self.idle() {
            self.feedback = "En operasjon pågår eller LIVE er låst.".into();
            return false;
        }
        let result = self
            .controller
            .as_ref()
            .expect("checked controller")
            .submit(cmd);
        match result {
            Ok(()) => {
                self.snapshot = self.controller.as_ref().unwrap().snapshot();
                self.feedback = "Forespørsel sendt til lokal worker…".into();
                true
            }
            Err(e) => {
                self.feedback = e.to_string();
                false
            }
        }
    }
    pub fn connect(&mut self) {
        let path = PathBuf::from(self.path.trim());
        if !path.is_absolute() {
            self.feedback = "Velg full sti til OpenRGB.exe.".into();
            return;
        }
        self.submit(Command::Connect(path));
    }
    pub fn stop(&mut self) {
        self.pending = None;
        self.pending_spatial = None;
        if let Some(c) = &self.controller {
            c.stop();
            self.feedback = if self.snapshot.album_ambience_active {
                "Stopp forespurt. Lokal medielesing og lysstrom stanser; siste farge kan bli staende.".into()
            } else if self.snapshot.screen_ambience_active {
                "Stopp forespurt. Skjermlesing og lysstrøm stanser; siste farge kan bli stående."
                    .into()
            } else {
                "Stopp forespurt. Siste lysfarge kan bli stående.".into()
            };
        }
    }
    pub fn begin_close(&mut self) {
        if !self.closing {
            self.closing = true;
            self.stop();
        }
        if !self.snapshot.busy
            && !self.snapshot.active
            && !self.snapshot.screen_ambience_active
            && !self.snapshot.album_ambience_active
        {
            self.close_ready = true;
        }
    }
    fn can_apply_base(&self, p: Profile) -> bool {
        let (color, brightness, effects) = self.snapshot.target_capabilities(p.target);
        let requires_usb = matches!(p.target, 0 | 1 | 3 | 4);
        self.idle()
            && p.validate().is_ok()
            && color
            && brightness
            && (p.effect == 0 || effects)
            && (!requires_usb || self.snapshot.attached)
            && (!matches!(p.effect, 4 | ALBUM_AMBIENCE) || matches!(p.target, 0 | 1 | 4))
    }
    pub fn can_apply(&self, p: Profile) -> bool {
        p.effect != ALBUM_AMBIENCE && self.can_apply_base(p)
    }
    pub fn can_apply_album(&self, p: Profile, plan: &SpatialPlan) -> bool {
        p.effect == ALBUM_AMBIENCE
            && self.can_apply_base(p)
            && plan.validate(p, &self.snapshot.spatial_geometry).is_ok()
    }
    pub fn ask_album_apply(&mut self, p: Profile, plan: SpatialPlan) {
        self.pending = None;
        self.pending_spatial = None;
        if self.can_apply_album(p, &plan) {
            self.pending = Some(p);
            self.pending_spatial = Some(plan);
        } else {
            self.feedback =
                "Album Ambience krever kalibrert USB-kart og lysstyrke maks 70%.".into();
        }
    }
    pub fn ask_apply(&mut self, p: Profile) {
        // Copy exact draft to confirmation. No I/O on opening modal.
        self.pending_spatial = None;
        if self.can_apply(p) {
            self.pending = Some(p)
        } else {
            self.feedback = "Søk på nytt og kontroller at målet støtter utkastet.".into();
        }
    }
    pub fn can_apply_spatial(&self, p: Profile, plan: &SpatialPlan) -> bool {
        self.can_apply(p)
            && p.effect == 4
            && plan.validate(p, &self.snapshot.spatial_geometry).is_ok()
    }
    pub fn ask_spatial_apply(&mut self, p: Profile, plan: SpatialPlan) {
        self.pending = None;
        self.pending_spatial = None;
        if self.can_apply_spatial(p, &plan) {
            self.pending = Some(p);
            self.pending_spatial = Some(plan);
        } else {
            self.feedback =
                "Kontroller eksakt LED-kart, valgt USB og kalibrering for alle mal.".into();
        }
    }
    pub fn confirm_apply(&mut self) {
        let Some(p) = self.pending.take() else {
            return;
        };
        let spatial = self.pending_spatial.take();
        self.poll();
        if let Some(plan) = spatial {
            if self.can_apply_album(p, &plan) {
                self.submit(Command::ApplyAlbumAmbience(p, plan));
            } else if self.can_apply_spatial(p, &plan) {
                self.submit(Command::ApplySpatialAmbience(p, plan));
            } else {
                self.feedback =
                    "LED-geometrien eller tilstanden har endret seg. Sok og kalibrer pa nytt."
                        .into();
            }
            return;
        }
        if self.can_apply(p) {
            if p.effect == 4 {
                self.submit(Command::ApplyScreenAmbience(p));
            } else {
                self.submit(Command::Apply(p));
            }
        } else {
            self.feedback = "Tilstanden endret seg. Sok pa nytt for bruk.".into();
        }
    }
    pub fn state_text(&self, i: usize) -> &'static str {
        match self.snapshot.devices[i].state {
            DeviceState::Unknown => "Ikke søkt",
            DeviceState::Detected => "Funnet",
            DeviceState::Disconnected => "Frakoblet",
            DeviceState::Connected => "Sist funnet",
            DeviceState::Locked => "Låst",
        }
    }
    pub fn scan_age(&self) -> String {
        self.snapshot
            .last_scan
            .map_or("Ingen søk ennå".into(), |t| {
                format!("Siste manuelle søk · {} s siden", t.elapsed().as_secs())
            })
    }
}
pub fn choose_exe() -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let mut path = vec![0u16; 32768];
    let filter: Vec<u16> = "OpenRGB.exe\0OpenRGB.exe\0\0".encode_utf16().collect();
    let title: Vec<u16> = "Velg offisiell OpenRGB.exe\0".encode_utf16().collect();
    unsafe {
        let mut dlg: OPENFILENAMEW = std::mem::zeroed();
        dlg.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dlg.lpstrFilter = filter.as_ptr();
        dlg.lpstrTitle = title.as_ptr();
        dlg.lpstrFile = path.as_mut_ptr();
        dlg.nMaxFile = path.len() as u32;
        dlg.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
        if GetOpenFileNameW(&mut dlg) == 0 {
            return None;
        }
    }
    let n = path.iter().position(|x| *x == 0)?;
    String::from_utf16(&path[..n]).ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_live_has_no_apply_and_closes_safely() {
        let mut l = Live {
            controller: None,
            snapshot: Snapshot::default(),
            path: String::new(),
            feedback: String::new(),
            pending: None,
            pending_spatial: None,
            closing: false,
            close_ready: false,
        };
        let p = Profile::default();
        assert!(!l.can_apply(p));
        l.ask_apply(p);
        assert!(l.pending.is_none());
        assert!(!l.submit(Command::Apply(p)));
        l.snapshot.busy = true;
        l.begin_close();
        assert!(l.closing && !l.close_ready);
        l.poll();
        assert!(!l.close_ready);
        l.snapshot.busy = false;
        l.poll();
        assert!(l.close_ready);
    }
}
