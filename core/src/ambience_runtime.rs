//! Transient screen color engine. Never return raw pixels from this module.
use super::{
    ambience_capture::{CaptureError, HEIGHT, PrimaryCapture, WIDTH},
    ambience_color::{self, Options, Region, Smoother},
};
use std::{
    io::{self, Error},
    time::{Duration, Instant},
};
const CADENCE: Duration = Duration::from_millis(200);
fn capture_error(e: CaptureError) -> Error {
    Error::other(format!("Screen Ambience stopped: {e:?}"))
}
fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(Error::other("Screen Ambience cancelled"))
    } else {
        Ok(())
    }
}
trait Source {
    fn sample_color(
        &mut self,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<[u8; 3]>>;
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()>;
    fn waiting_black(&self) -> bool {
        false
    }
}
impl Source for PrimaryCapture {
    fn sample_color(
        &mut self,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<[u8; 3]>> {
        let Some(frame) = self.sample(cancelled).map_err(capture_error)? else {
            return Ok(None);
        };
        let color = ambience_color::analyze_pixels(
            frame.pixels(),
            WIDTH,
            HEIGHT,
            Region::Global,
            Options {
                brightness,
                saturation: 100,
            },
        )
        .ok_or_else(|| Error::other("Invalid screen color sample"))?;
        drop(frame);
        check(cancelled)?;
        Ok(Some(color))
    }
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.guard_write(cancelled).map_err(capture_error)
    }
    fn waiting_black(&self) -> bool {
        PrimaryCapture::waiting_black(self)
    }
}
struct Runtime<S> {
    source: S,
    smoother: Smoother,
    next: Instant,
    last: Option<Instant>,
}
impl<S: Source> Runtime<S> {
    fn new(source: S, now: Instant) -> Self {
        Self {
            source,
            smoother: Smoother::default(),
            next: now,
            last: None,
        }
    }
    fn step(
        &mut self,
        brightness: u8,
        now: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<[u8; 3]>> {
        check(cancelled)?;
        if now < self.next {
            return Ok(None);
        }
        self.next = now + CADENCE;
        let Some(target) = self.source.sample_color(brightness, cancelled)? else {
            check(cancelled)?;
            return Ok(None);
        };
        check(cancelled)?;
        self.source.guard(cancelled)?;
        check(cancelled)?;
        let dt = self
            .last
            .map_or(CADENCE, |prev| now.saturating_duration_since(prev));
        self.last = Some(now);
        Ok(Some(self.smoother.update(target, dt)))
    }
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        check(cancelled)?;
        self.source.guard(cancelled)?;
        check(cancelled)
    }
}
/// Real constructed only after an explicitly confirmed live ApplyScreenAmbience.
pub(crate) struct Ambience(Runtime<PrimaryCapture>);
impl Ambience {
    pub(crate) fn start(cancelled: &impl Fn() -> bool) -> io::Result<Self> {
        check(cancelled)?;
        let source = PrimaryCapture::start(true, cancelled).map_err(capture_error)?;
        Ok(Self(Runtime::new(source, Instant::now())))
    }
    pub(crate) fn step(
        &mut self,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<[u8; 3]>> {
        self.0.step(brightness, Instant::now(), cancelled)
    }
    pub(crate) fn waiting_black(&self) -> bool {
        self.0.source.waiting_black()
    }
    pub(crate) fn guard_write(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.0.guard(cancelled)
    }
}
impl Drop for Ambience {
    fn drop(&mut self) {
        self.0.source.stop();
    }
}

/// Screen capture stays on the same I/O worker. Only exact per-device RGB vectors
/// leave this function, never pixels or captures. Current physical rate is capped
/// independently of the requested target until owner-present acceptance.
type SpatialVectors = [Option<Vec<[u8; 3]>>; 2];
trait SpatialSource {
    fn sample_vectors(
        &mut self,
        plan: &super::SpatialPlan,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<SpatialVectors>>;
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()>;
    fn waiting_black(&self) -> bool {
        false
    }
}
impl SpatialSource for PrimaryCapture {
    fn sample_vectors(
        &mut self,
        plan: &super::SpatialPlan,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<SpatialVectors>> {
        let Some(frame) = self.sample(cancelled).map_err(capture_error)? else {
            return Ok(None);
        };
        let out =
            sample_spatial_pixels(plan, frame.pixels(), WIDTH, HEIGHT, brightness, cancelled)?;
        drop(frame);
        check(cancelled)?;
        Ok(Some(out))
    }
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.guard_write(cancelled).map_err(capture_error)
    }
    fn waiting_black(&self) -> bool {
        PrimaryCapture::waiting_black(self)
    }
}
fn sample_spatial_pixels(
    plan: &super::SpatialPlan,
    pixels: &[[u8; 3]],
    width: usize,
    height: usize,
    brightness: u8,
    cancelled: &impl Fn() -> bool,
) -> io::Result<SpatialVectors> {
    let mut out = std::array::from_fn(|_| None);
    for d in &plan.devices {
        check(cancelled)?;
        if d.slot >= 2 || out[d.slot].is_some() {
            return Err(Error::other("Unexpected spatial slot"));
        }
        let colors = ambience_color::sample_leds(
            pixels,
            width,
            height,
            d.transform,
            &d.positions,
            ambience_color::SampleOptions {
                brightness,
                saturation: 100,
                black_bars: true,
                radius: 0.035,
            },
        )
        .map_err(|e| Error::other(format!("Spatial sample failed: {e:?}")))?;
        out[d.slot] = Some(colors);
    }
    Ok(out)
}
struct SpatialRuntime<S> {
    source: S,
    plan: super::SpatialPlan,
    smoother: [Vec<Smoother>; 2],
    interval: Duration,
    next: Instant,
    last: Option<Instant>,
}
impl<S: SpatialSource> SpatialRuntime<S> {
    fn new(source: S, plan: super::SpatialPlan, now: Instant) -> Self {
        let fps = plan.fps.min(super::SPATIAL_SAFE_RATE_CAP).max(1);
        let interval = Duration::from_nanos(1_000_000_000u64.div_ceil(fps as u64));
        let smoother = std::array::from_fn(|slot| {
            plan.devices
                .iter()
                .find(|d| d.slot == slot)
                .map_or_else(Vec::new, |d| {
                    (0..d.positions.len())
                        .map(|_| Smoother::default())
                        .collect()
                })
        });
        Self {
            source,
            plan,
            smoother,
            interval,
            next: now,
            last: None,
        }
    }
    fn step(
        &mut self,
        brightness: u8,
        now: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<SpatialVectors>> {
        check(cancelled)?;
        if now < self.next {
            return Ok(None);
        }
        self.next = now + self.interval;
        let Some(mut targets) = self
            .source
            .sample_vectors(&self.plan, brightness, cancelled)?
        else {
            check(cancelled)?;
            return Ok(None);
        };
        check(cancelled)?;
        self.guard(cancelled)?;
        // Validate every vector before updating smoothing or returning any output.
        for (slot, target) in targets.iter().enumerate() {
            if self.smoother[slot].is_empty() {
                if target.is_some() {
                    return Err(Error::other("Unexpected spatial vector"));
                }
            } else if target
                .as_ref()
                .is_none_or(|v| v.len() != self.smoother[slot].len())
            {
                return Err(Error::other("Spatial sample count changed"));
            }
        }
        let dt = self
            .last
            .map_or(self.interval, |prev| now.saturating_duration_since(prev));
        for (slot, target) in targets.iter_mut().enumerate() {
            if let Some(colors) = target {
                for (color, smoother) in colors.iter_mut().zip(self.smoother[slot].iter_mut()) {
                    *color = smoother.update(*color, dt);
                }
            }
        }
        check(cancelled)?;
        self.last = Some(now);
        Ok(Some(targets))
    }
    fn guard(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        check(cancelled)?;
        self.source.guard(cancelled)?;
        check(cancelled)
    }
}
pub(crate) struct SpatialAmbience(SpatialRuntime<PrimaryCapture>);
impl SpatialAmbience {
    pub(crate) fn start(
        plan: super::SpatialPlan,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Self> {
        check(cancelled)?;
        let capture = PrimaryCapture::start(true, cancelled).map_err(capture_error)?;
        Ok(Self(SpatialRuntime::new(capture, plan, Instant::now())))
    }
    pub(crate) fn step(
        &mut self,
        brightness: u8,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<SpatialVectors>> {
        self.0.step(brightness, Instant::now(), cancelled)
    }
    pub(crate) fn waiting_black(&self) -> bool {
        self.0.source.waiting_black()
    }
    pub(crate) fn guard_write(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.0.guard(cancelled)
    }
}
impl Drop for SpatialAmbience {
    fn drop(&mut self) {
        self.0.source.stop();
    }
}
#[cfg(test)]
mod spatial_runtime_tests {
    use super::*;
    use crate::{DeviceTransform, LedPosition, SpatialDevice, SpatialPlan};
    use std::cell::Cell;
    struct TestSource<'a> {
        cancel: Option<&'a Cell<bool>>,
        guard_ok: bool,
        malformed: bool,
        calls: usize,
    }
    impl SpatialSource for TestSource<'_> {
        fn sample_vectors(
            &mut self,
            plan: &SpatialPlan,
            brightness: u8,
            cancelled: &impl Fn() -> bool,
        ) -> io::Result<Option<SpatialVectors>> {
            self.calls += 1;
            let pixels: Vec<[u8; 3]> = (0..64 * 36)
                .map(|i| {
                    if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 0, 255]
                    }
                })
                .collect();
            let mut v = sample_spatial_pixels(plan, &pixels, 64, 36, brightness, cancelled)?;
            if self.malformed {
                v[1] = Some(vec![[0, 0, 0]]);
            }
            if let Some(c) = self.cancel {
                c.set(true);
            }
            Ok(Some(v))
        }
        fn guard(&mut self, _: &impl Fn() -> bool) -> io::Result<()> {
            if self.guard_ok {
                Ok(())
            } else {
                Err(Error::other("session invalid"))
            }
        }
    }
    fn plan() -> SpatialPlan {
        SpatialPlan {
            fps: 30,
            devices: vec![SpatialDevice {
                slot: 0,
                transform: DeviceTransform {
                    center_x: 0.5,
                    center_y: 0.5,
                    width: 1.,
                    height: 1.,
                    rotation_deg: 0.,
                },
                positions: vec![
                    LedPosition { x: 0.2, y: 0.5 },
                    LedPosition { x: 0.8, y: 0.5 },
                ],
                geometry_id: "fixture-only".into(),
                calibrated: true,
            }],
        }
    }
    #[test]
    fn spatial_runtime_distinct_vectors_and_cap() {
        let now = Instant::now();
        let mut r = SpatialRuntime::new(
            TestSource {
                cancel: None,
                guard_ok: true,
                malformed: false,
                calls: 0,
            },
            plan(),
            now,
        );
        let out = r.step(50, now, &|| false).unwrap().unwrap();
        let colors = out[0].as_ref().unwrap();
        assert!(colors[0][0] > colors[0][2] && colors[1][2] > colors[1][0]);
        assert!(out[1].is_none());
        assert!(
            r.step(50, now + Duration::from_millis(199), &|| false)
                .unwrap()
                .is_none()
        );
        assert_eq!(r.source.calls, 1);
    }
    #[test]
    fn spatial_runtime_cancellation_session_and_malformed_frame_fail_closed() {
        let now = Instant::now();
        let c = Cell::new(false);
        let mut r = SpatialRuntime::new(
            TestSource {
                cancel: Some(&c),
                guard_ok: true,
                malformed: false,
                calls: 0,
            },
            plan(),
            now,
        );
        assert!(r.step(50, now, &|| c.get()).is_err());
        assert!(r.guard(&|| c.get()).is_err());
        for (guard_ok, malformed) in [(false, false), (true, true)] {
            let mut r = SpatialRuntime::new(
                TestSource {
                    cancel: None,
                    guard_ok,
                    malformed,
                    calls: 0,
                },
                plan(),
                now,
            );
            assert!(r.step(50, now, &|| false).is_err());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Synthetic<'a> {
        calls: usize,
        cancel: Option<&'a Cell<bool>>,
        guard_ok: bool,
        empty: bool,
    }
    impl Source for Synthetic<'_> {
        fn sample_color(
            &mut self,
            brightness: u8,
            _: &impl Fn() -> bool,
        ) -> io::Result<Option<[u8; 3]>> {
            self.calls += 1;
            if let Some(c) = self.cancel {
                c.set(true);
            }
            if self.empty {
                return Ok(None);
            }
            let pixels = [[255, 0, 0]; WIDTH * HEIGHT];
            Ok(ambience_color::analyze_pixels(
                &pixels,
                WIDTH,
                HEIGHT,
                Region::Global,
                Options {
                    brightness,
                    saturation: 100,
                },
            ))
        }
        fn guard(&mut self, _: &impl Fn() -> bool) -> io::Result<()> {
            if self.guard_ok {
                Ok(())
            } else {
                Err(Error::other("session changed"))
            }
        }
    }
    #[test]
    fn synthetic_uniform_at_most_5hz_and_brightness_bound() {
        let now = Instant::now();
        let mut runtime = Runtime::new(
            Synthetic {
                calls: 0,
                cancel: None,
                guard_ok: true,
                empty: false,
            },
            now,
        );
        let first = runtime.step(40, now, &|| false).unwrap().unwrap();
        assert!(first[0] > 0 && first[0] <= 102 && first[1..] == [0, 0]);
        assert!(
            runtime
                .step(40, now + Duration::from_millis(199), &|| false)
                .unwrap()
                .is_none()
        );
        assert_eq!(runtime.source.calls, 1);
        assert!(
            runtime
                .step(40, now + CADENCE, &|| false)
                .unwrap()
                .is_some()
        );
        assert_eq!(runtime.source.calls, 2);
    }
    #[test]
    fn cancel_during_sample_and_session_change_reject_output() {
        let now = Instant::now();
        let c = Cell::new(false);
        let mut r = Runtime::new(
            Synthetic {
                calls: 0,
                cancel: Some(&c),
                guard_ok: true,
                empty: false,
            },
            now,
        );
        assert!(r.step(40, now, &|| c.get()).is_err());
        assert!(r.guard(&|| c.get()).is_err());
        let mut r = Runtime::new(
            Synthetic {
                calls: 0,
                cancel: None,
                guard_ok: false,
                empty: false,
            },
            now,
        );
        assert!(r.step(40, now, &|| false).is_err());
        assert!(r.guard(&|| false).is_err());
    }
    #[test]
    fn none_is_throttle_not_synthetic_color() {
        let now = Instant::now();
        let mut r = Runtime::new(
            Synthetic {
                calls: 0,
                cancel: None,
                guard_ok: true,
                empty: true,
            },
            now,
        );
        assert!(r.step(100, now, &|| false).unwrap().is_none());
        assert_eq!(r.source.calls, 1);
        assert!(
            r.step(100, now + Duration::from_millis(100), &|| false)
                .unwrap()
                .is_none()
        );
        assert_eq!(r.source.calls, 1);
    }
}

#[cfg(test)]
mod moving_tests {
    use super::*;
    use crate::{DeviceTransform, LedPosition, SpatialDevice, SpatialPlan};
    struct Moving {
        rgb: Option<[u8; 3]>,
        waiting: bool,
    }
    impl Source for Moving {
        fn sample_color(
            &mut self,
            level: u8,
            _: &impl Fn() -> bool,
        ) -> io::Result<Option<[u8; 3]>> {
            Ok(self
                .rgb
                .map(|c| c.map(|v| (u16::from(v) * u16::from(level) / 100) as u8)))
        }
        fn guard(&mut self, _: &impl Fn() -> bool) -> io::Result<()> {
            Ok(())
        }
        fn waiting_black(&self) -> bool {
            self.waiting
        }
    }
    #[test]
    fn uniform_moving_source_and_black_wait_no_stale_output() {
        let t = Instant::now();
        let mut r = Runtime::new(
            Moving {
                rgb: Some([255, 0, 0]),
                waiting: false,
            },
            t,
        );
        let first = r.step(100, t, &|| false).unwrap().unwrap();
        assert!(first[0] > 0 && first[2] == 0);
        let mut last = first;
        for i in 1..8 {
            last = r
                .step(100, t + Duration::from_millis(i * 200), &|| false)
                .unwrap()
                .unwrap();
        }
        r.source.rgb = None;
        r.source.waiting = true;
        assert!(
            r.step(100, t + Duration::from_millis(1600), &|| false)
                .unwrap()
                .is_none()
        );
        assert!(r.source.waiting_black());
        r.source.rgb = Some([0, 0, 255]);
        r.source.waiting = false;
        let next = r
            .step(100, t + Duration::from_millis(1800), &|| false)
            .unwrap()
            .unwrap();
        assert!(next[0] < last[0] && next[2] > 0 && next[0] > 0);
        assert!(
            r.step(100, t + Duration::from_millis(1801), &|| false)
                .unwrap()
                .is_none()
        );
    }
    struct MovingSpatial {
        flip: bool,
        waiting: bool,
    }
    impl SpatialSource for MovingSpatial {
        fn sample_vectors(
            &mut self,
            plan: &SpatialPlan,
            level: u8,
            cancelled: &impl Fn() -> bool,
        ) -> io::Result<Option<SpatialVectors>> {
            if self.waiting {
                return Ok(None);
            }
            let pixels: Vec<_> = (0..64 * 36)
                .map(|i| {
                    if (i % 64 < 32) ^ self.flip {
                        [255, 0, 0]
                    } else {
                        [0, 0, 255]
                    }
                })
                .collect();
            sample_spatial_pixels(plan, &pixels, 64, 36, level, cancelled).map(Some)
        }
        fn guard(&mut self, _: &impl Fn() -> bool) -> io::Result<()> {
            Ok(())
        }
        fn waiting_black(&self) -> bool {
            self.waiting
        }
    }
    #[test]
    fn spatial_moving_source_and_black_wait_preserves_smoothing() {
        let t = Instant::now();
        let plan = SpatialPlan {
            fps: 30,
            devices: vec![SpatialDevice {
                slot: 0,
                transform: DeviceTransform {
                    center_x: 0.5,
                    center_y: 0.5,
                    width: 1.,
                    height: 1.,
                    rotation_deg: 0.,
                },
                positions: vec![
                    LedPosition { x: 0.2, y: 0.5 },
                    LedPosition { x: 0.8, y: 0.5 },
                ],
                geometry_id: "fixture".into(),
                calibrated: true,
            }],
        };
        let mut r = SpatialRuntime::new(
            MovingSpatial {
                flip: false,
                waiting: false,
            },
            plan,
            t,
        );
        let first = r.step(100, t, &|| false).unwrap().unwrap()[0]
            .clone()
            .unwrap();
        assert!(first[0][0] > first[0][2] && first[1][2] > first[1][0]);
        r.source.waiting = true;
        assert!(
            r.step(100, t + Duration::from_millis(200), &|| false)
                .unwrap()
                .is_none()
        );
        r.source.waiting = false;
        r.source.flip = true;
        let next = r
            .step(100, t + Duration::from_millis(400), &|| false)
            .unwrap()
            .unwrap()[0]
            .clone()
            .unwrap();
        assert!(next[0][2] > 0 && next[1][0] > 0);
        assert_ne!(first, next);
    }
}
