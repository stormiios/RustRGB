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
    pub(crate) fn guard_write(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        self.0.guard(cancelled)
    }
}
impl Drop for Ambience {
    fn drop(&mut self) {
        self.0.source.stop();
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
