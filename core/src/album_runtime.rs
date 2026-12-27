//! Local media palette runtime. The only metadata crossing the provider boundary
//! is three RGB triplets. No artwork/title/stream leaves the worker.
use super::{
    ALBUM_BRIGHTNESS_CAP, SPATIAL_SAFE_RATE_CAP, SpatialPlan,
    album_color::{AlbumEffect, AlbumPosition, Palette},
    album_media::{AlbumMedia, AlbumMediaError},
    ambience_capture::{CaptureError, LocalSessionGuard},
};
use std::{
    cell::Cell,
    io::{self, Error},
    time::{Duration, Instant},
};
type Vectors = [Option<Vec<[u8; 3]>>; 2];
fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(Error::other("Album Ambience cancelled"))
    } else {
        Ok(())
    }
}
fn media_error(e: AlbumMediaError) -> Error {
    Error::other(e)
}
pub(crate) fn waiting_error(e: &io::Error) -> bool {
    e.get_ref()
        .and_then(|e| e.downcast_ref::<AlbumMediaError>())
        == Some(&AlbumMediaError::WaitingTrack)
}
fn session_error(e: CaptureError) -> Error {
    Error::other(format!("Album Ambience session stopped: {e:?}"))
}
trait PaletteSource {
    fn palette(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<Option<Palette>>;
    fn guard(&self, cancelled: &impl Fn() -> bool) -> io::Result<()>;
}
struct LocalPalette {
    media: AlbumMedia,
    session: LocalSessionGuard,
}
impl LocalPalette {
    fn start(cancelled: &impl Fn() -> bool) -> io::Result<Self> {
        check(cancelled)?;
        let session = LocalSessionGuard::start(true, cancelled).map_err(session_error)?;
        let media = AlbumMedia::start(true, cancelled).map_err(media_error)?;
        session.check(cancelled).map_err(session_error)?;
        Ok(Self { media, session })
    }
}
impl PaletteSource for LocalPalette {
    fn palette(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<Option<Palette>> {
        self.session.check(cancelled).map_err(session_error)?;
        let p = self.media.poll_palette(cancelled).map_err(media_error)?;
        self.session.check(cancelled).map_err(session_error)?;
        check(cancelled)?;
        Ok(p)
    }
    fn guard(&self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.session.check(cancelled).map_err(session_error)?;
        self.media.guard_write(cancelled).map_err(media_error)?;
        self.session.check(cancelled).map_err(session_error)?;
        check(cancelled)
    }
}
impl Drop for LocalPalette {
    fn drop(&mut self) {
        self.media.stop();
    }
}
struct Runtime<S> {
    source: S,
    positions: [Vec<AlbumPosition>; 2],
    effects: [AlbumEffect; 2],
    interval: Duration,
    next: Instant,
    last: Option<Instant>,
    waiting: Cell<bool>,
}
impl<S: PaletteSource> Runtime<S> {
    fn new(source: S, plan: SpatialPlan, now: Instant) -> io::Result<Self> {
        let mut positions: [Vec<AlbumPosition>; 2] = Default::default();
        for device in plan.devices {
            if device.slot >= 2 || !positions[device.slot].is_empty() {
                return Err(Error::other("Invalid album USB slot"));
            }
            positions[device.slot] = device
                .positions
                .into_iter()
                .map(|p| {
                    device
                        .transform
                        .map(p)
                        .map(|p| AlbumPosition { x: p.x, y: p.y })
                        .map_err(|e| Error::other(format!("Invalid album position: {e:?}")))
                })
                .collect::<io::Result<Vec<_>>>()?;
            if positions[device.slot].is_empty() {
                return Err(Error::other("Empty album position set"));
            }
        }
        let fps = plan.fps.min(SPATIAL_SAFE_RATE_CAP).max(1);
        Ok(Self {
            source,
            positions,
            effects: std::array::from_fn(|_| AlbumEffect::new()),
            interval: Duration::from_nanos(1_000_000_000u64.div_ceil(fps as u64)),
            next: now,
            last: None,
            waiting: Cell::new(false),
        })
    }
    fn step(
        &mut self,
        brightness: u8,
        now: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<(Vectors, Palette)>> {
        check(cancelled)?;
        if now < self.next {
            return Ok(None);
        }
        self.next = now + self.interval;
        let palette = match self.source.palette(cancelled) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return Err(Error::other(
                    "Album Ambience stopped: no fresh playing Spotify cover. Apply again when available.",
                ));
            }
            Err(e) if waiting_error(&e) => {
                self.waiting.set(true);
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if let Err(e) = self.guard(cancelled) {
            if waiting_error(&e) {
                return Ok(None);
            }
            return Err(e);
        }
        let dt = self
            .last
            .map_or(self.interval, |t| now.saturating_duration_since(t));
        let mut out = std::array::from_fn(|_| None);
        for (slot, positions) in self.positions.iter().enumerate() {
            if !positions.is_empty() {
                check(cancelled)?;
                self.effects[slot].set_palette(palette);
                let colors = self.effects[slot]
                    .colors(positions, brightness.min(ALBUM_BRIGHTNESS_CAP), dt)
                    .map_err(Error::other)?;
                if colors.len() != positions.len() {
                    return Err(Error::other("Album layout size changed"));
                }
                out[slot] = Some(colors);
            }
        }
        if let Err(e) = self.guard(cancelled) {
            if waiting_error(&e) {
                return Ok(None);
            }
            return Err(e);
        }
        self.waiting.set(false);
        self.last = Some(now);
        Ok(Some((out, palette)))
    }
    fn guard(&self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        check(cancelled)?;
        let result = self.source.guard(cancelled);
        if result.as_ref().is_err_and(waiting_error) {
            self.waiting.set(true);
        }
        result?;
        check(cancelled)
    }
}
pub(crate) struct AlbumAmbience(Runtime<LocalPalette>);
impl AlbumAmbience {
    pub(crate) fn start(plan: SpatialPlan, cancelled: &impl Fn() -> bool) -> io::Result<Self> {
        check(cancelled)?;
        let source = LocalPalette::start(cancelled)?;
        Ok(Self(Runtime::new(source, plan, Instant::now())?))
    }
    pub(crate) fn step(
        &mut self,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<(Vectors, Palette)>> {
        self.0.step(brightness, Instant::now(), cancelled)
    }
    pub(crate) fn waiting(&self) -> bool {
        self.0.waiting.get()
    }
    pub(crate) fn guard_write(&self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.0.guard(cancelled)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceTransform, LedPosition, SpatialDevice};
    use std::cell::Cell;
    const COLORS: Palette = Palette {
        colors: [[255, 0, 0], [0, 0, 255], [0, 255, 0]],
    };
    struct Mock<'a> {
        value: Option<Palette>,
        cancel: Option<&'a Cell<bool>>,
        guard_ok: bool,
        calls: usize,
    }
    impl PaletteSource for Mock<'_> {
        fn palette(&mut self, _: &impl Fn() -> bool) -> io::Result<Option<Palette>> {
            self.calls += 1;
            if let Some(c) = self.cancel {
                c.set(true);
            }
            Ok(self.value)
        }
        fn guard(&self, _: &impl Fn() -> bool) -> io::Result<()> {
            if self.guard_ok {
                Ok(())
            } else {
                Err(Error::other("invalidated media/session"))
            }
        }
    }
    fn plan() -> SpatialPlan {
        SpatialPlan {
            fps: 30,
            devices: vec![SpatialDevice {
                slot: 0,
                geometry_id: "fixture".into(),
                calibrated: true,
                transform: DeviceTransform {
                    center_x: 0.5,
                    center_y: 0.5,
                    width: 1.,
                    height: 1.,
                    rotation_deg: 0.,
                },
                positions: vec![
                    LedPosition { x: 0.1, y: 0.5 },
                    LedPosition { x: 0.9, y: 0.5 },
                ],
            }],
        }
    }
    #[test]
    fn palette_uses_frozen_positions_and_hard_rate_brightness_bounds() {
        let now = Instant::now();
        let mut r = Runtime::new(
            Mock {
                value: Some(COLORS),
                cancel: None,
                guard_ok: true,
                calls: 0,
            },
            plan(),
            now,
        )
        .unwrap();
        let (out, palette) = r.step(100, now, &|| false).unwrap().unwrap();
        assert_eq!(palette, COLORS);
        assert_eq!(out[0].as_ref().unwrap().len(), 2);
        assert!(out[1].is_none());
        assert!(
            r.step(100, now + Duration::from_millis(199), &|| false)
                .unwrap()
                .is_none()
        );
        assert_eq!(r.source.calls, 1);
        let mut latest = out;
        for i in 1..=30 {
            latest = r
                .step(100, now + Duration::from_millis(i * 200), &|| false)
                .unwrap()
                .unwrap()
                .0;
        }
        let v = latest[0].as_ref().unwrap();
        assert_ne!(v[0], v[1]);
        assert!(v.iter().flatten().all(|&n| n <= 179));
    }
    #[test]
    fn missing_stale_or_cancelled_media_never_yields_a_vector() {
        let now = Instant::now();
        let c = Cell::new(false);
        let mut r = Runtime::new(
            Mock {
                value: Some(COLORS),
                cancel: Some(&c),
                guard_ok: true,
                calls: 0,
            },
            plan(),
            now,
        )
        .unwrap();
        assert!(r.step(40, now, &|| c.get()).is_err());
        assert!(r.guard(&|| c.get()).is_err());
        for (value, guard_ok) in [(None, true), (Some(COLORS), false)] {
            let mut r = Runtime::new(
                Mock {
                    value,
                    cancel: None,
                    guard_ok,
                    calls: 0,
                },
                plan(),
                now,
            )
            .unwrap();
            assert!(r.step(40, now, &|| false).is_err());
        }
    }
    #[test]
    fn stale_after_success_rejects_next_output() {
        let now = Instant::now();
        let mut r = Runtime::new(
            Mock {
                value: Some(COLORS),
                cancel: None,
                guard_ok: true,
                calls: 0,
            },
            plan(),
            now,
        )
        .unwrap();
        assert!(r.step(40, now, &|| false).unwrap().is_some());
        r.source.guard_ok = false;
        assert!(r.guard(&|| false).is_err());
        assert!(
            r.step(40, now + Duration::from_millis(200), &|| false)
                .is_err()
        );
        r.source.guard_ok = true;
        r.source.value = None;
        assert!(
            r.step(40, now + Duration::from_millis(400), &|| false)
                .is_err()
        );
    }
}

#[cfg(test)]
mod track_tests {
    use super::*;
    use crate::{DeviceTransform, LedPosition, SpatialDevice};
    const OLD: Palette = Palette {
        colors: [[255, 0, 0], [255, 0, 0], [255, 0, 0]],
    };
    const NEW: Palette = Palette {
        colors: [[0, 0, 255], [0, 0, 255], [0, 0, 255]],
    };
    struct TrackMock {
        palette: Palette,
        waiting: bool,
        terminal: bool,
    }
    impl PaletteSource for TrackMock {
        fn palette(&mut self, _: &impl Fn() -> bool) -> io::Result<Option<Palette>> {
            if self.terminal {
                Err(media_error(AlbumMediaError::PlaybackChanged))
            } else if self.waiting {
                Err(media_error(AlbumMediaError::WaitingTrack))
            } else {
                Ok(Some(self.palette))
            }
        }
        fn guard(&self, _: &impl Fn() -> bool) -> io::Result<()> {
            if self.terminal {
                Err(media_error(AlbumMediaError::PlaybackChanged))
            } else if self.waiting {
                Err(media_error(AlbumMediaError::WaitingTrack))
            } else {
                Ok(())
            }
        }
    }
    fn plan() -> SpatialPlan {
        SpatialPlan {
            fps: 30,
            devices: vec![SpatialDevice {
                slot: 0,
                geometry_id: "test".into(),
                calibrated: true,
                transform: DeviceTransform {
                    center_x: 0.5,
                    center_y: 0.5,
                    width: 1.,
                    height: 1.,
                    rotation_deg: 0.,
                },
                positions: vec![LedPosition { x: 0.5, y: 0.5 }],
            }],
        }
    }
    #[test]
    fn same_session_track_wait_and_fresh_palette_crossfade_no_stale_frames() {
        let now = Instant::now();
        let mut r = Runtime::new(
            TrackMock {
                palette: OLD,
                waiting: false,
                terminal: false,
            },
            plan(),
            now,
        )
        .unwrap();
        let mut last = [0; 3];
        for i in 0..25 {
            last = r
                .step(70, now + Duration::from_millis(i * 200), &|| false)
                .unwrap()
                .unwrap()
                .0[0]
                .as_ref()
                .unwrap()[0];
        }
        assert!(last[0] > last[2]);
        r.source.waiting = true;
        assert!(waiting_error(&r.guard(&|| false).unwrap_err()));
        for i in 25..30 {
            assert!(
                r.step(70, now + Duration::from_millis(i * 200), &|| false)
                    .unwrap()
                    .is_none()
            );
            assert!(r.waiting.get());
        }
        r.source.palette = NEW;
        r.source.waiting = false;
        let (out, p) = r
            .step(70, now + Duration::from_secs(6), &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(p, NEW);
        assert!(!r.waiting.get());
        let c = out[0].as_ref().unwrap()[0];
        assert!(c[0] > c[2]);
        assert!(last[0].abs_diff(c[0]) <= 30);
        let mut final_c = c;
        for i in 31..65 {
            final_c = r
                .step(70, now + Duration::from_millis(i * 200), &|| false)
                .unwrap()
                .unwrap()
                .0[0]
                .as_ref()
                .unwrap()[0];
        }
        assert!(final_c[2] > final_c[0]);
    }
    #[test]
    fn playback_failure_is_not_recoverable_wait() {
        let now = Instant::now();
        let mut r = Runtime::new(
            TrackMock {
                palette: OLD,
                waiting: false,
                terminal: true,
            },
            plan(),
            now,
        )
        .unwrap();
        let e = r.step(40, now, &|| false).unwrap_err();
        assert!(!waiting_error(&e));
        assert!(!r.waiting.get());
    }
}
