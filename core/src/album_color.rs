//! Original, pure album-art color analysis and slow gradient motion.
//! No artwork contents retained, audio, metadata access, hardware, capture or I/O.
use std::{sync::OnceLock, time::Duration};

pub const MAX_ALBUM_EDGE: usize = 2048;
pub const MAX_ALBUM_PIXELS: usize = MAX_ALBUM_EDGE * MAX_ALBUM_EDGE;
pub const MAX_ALBUM_LEDS: usize = 4096;
/// Hard display-space brightness ceiling. UI must show the cap.
pub const ALBUM_BRIGHTNESS_CAP: u8 = 70;

const SAMPLE_EDGE: usize = 64;
const BINS: usize = 4096;
const TRANSITION_SECONDS: f32 = 4.0;
const DRIFT_SECONDS: f32 = 45.0;
const MAX_STEP_PER_SECOND: f32 = 120.0;
const BLACK: Palette = Palette {
    colors: [[0; 3]; 3],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub colors: [[u8; 3]; 3],
}
impl Default for Palette {
    fn default() -> Self {
        BLACK
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlbumPosition {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumError {
    InvalidImage,
    InvalidPosition,
    InvalidLedCount,
    InvalidBrightness,
    LayoutChanged,
}

impl std::fmt::Display for AlbumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidImage => "Invalid or oversized RGB album image",
            Self::InvalidPosition => "Album effect positions must be normalized to [0,1]",
            Self::InvalidLedCount => "Album effect requires 1 to 4096 confirmed positions",
            Self::InvalidBrightness => "Album brightness must be within 0 to 100 percent",
            Self::LayoutChanged => "LED layout changed; restart the approved album effect",
        })
    }
}
impl std::error::Error for AlbumError {}

fn linear_table() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}
fn linear(color: [u8; 3]) -> [f32; 3] {
    color.map(|c| linear_table()[c as usize])
}
fn srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn average_pair(a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    mix(linear(a), linear(b), 0.5).map(|v| (srgb(v) * 255.0).round() as u8)
}

#[derive(Clone, Copy, Default)]
struct Bin {
    count: u32,
    sums: [u32; 3],
}

#[derive(Clone, Copy)]
struct Candidate {
    color: [u8; 3],
    count: u32,
    chromatic: bool,
    weight: f32,
}

fn extent(color: [u8; 3]) -> (u8, u8) {
    let hi = color[0].max(color[1]).max(color[2]);
    let lo = color[0].min(color[1]).min(color[2]);
    (hi, hi - lo)
}
fn chromatic(color: [u8; 3]) -> bool {
    let (hi, chroma) = extent(color);
    hi >= 24 && chroma >= 24
}
fn sample_index(i: usize, count: usize, extent: usize) -> usize {
    ((2 * i + 1) * extent) / (2 * count)
}
fn rgb_distance_squared(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| {
            let d = i32::from(x) - i32::from(y);
            (d * d) as u32
        })
        .sum()
}

/// Select diverse, representative colors from the supplied RGB pixels. The
/// histogram is bounded to 4,096 bins and at most 64x64 source samples;
/// no image is stored or returned. Tiny sparse outliers are deprioritized,
/// but meaningful colored areas compete separately from neutral borders.
/// Monochrome/near-black input is never artificially saturated or brightened.
pub fn extract_palette(
    pixels: &[[u8; 3]],
    width: usize,
    height: usize,
) -> Result<Palette, AlbumError> {
    if width == 0
        || height == 0
        || width > MAX_ALBUM_EDGE
        || height > MAX_ALBUM_EDGE
        || pixels.len() > MAX_ALBUM_PIXELS
        || width.checked_mul(height) != Some(pixels.len())
    {
        return Err(AlbumError::InvalidImage);
    }

    let w = width.min(SAMPLE_EDGE);
    let h = height.min(SAMPLE_EDGE);
    let samples = (w * h) as u32;
    let mut chromatic_samples = 0u32;
    let mut bins = vec![Bin::default(); BINS];
    for y in 0..h {
        let base = sample_index(y, h, height) * width;
        for x in 0..w {
            let color = pixels[base + sample_index(x, w, width)];
            chromatic_samples += u32::from(chromatic(color));
            let key = ((color[0] as usize >> 4) << 8)
                | ((color[1] as usize >> 4) << 4)
                | (color[2] as usize >> 4);
            let bin = &mut bins[key];
            bin.count += 1;
            for (sum, component) in bin.sums.iter_mut().zip(color) {
                *sum += u32::from(component);
            }
        }
    }

    let candidates: Vec<_> = bins
        .into_iter()
        .filter(|bin| bin.count != 0)
        .map(|bin| {
            let color = bin
                .sums
                .map(|sum| ((sum + bin.count / 2) / bin.count) as u8);
            let (hi, chroma) = extent(color);
            let weight = bin.count as f32
                * (1.0 + 1.3 * f32::from(chroma) / 255.0)
                * (0.50 + 0.50 * f32::from(hi) / 255.0);
            Candidate {
                color,
                count: bin.count,
                chromatic: chromatic(color),
                weight,
            }
        })
        .collect();

    // When there is a meaningful amount of color, do not let black or white
    // background dominate. This threshold is a heuristic, not semantic vision.
    let colorful = chromatic_samples >= (samples * 4).div_ceil(100).max(2)
        && candidates.iter().any(|candidate| candidate.chromatic);
    let supported = (samples / 256).max(1);
    let has_supported = candidates
        .iter()
        .any(|candidate| (!colorful || candidate.chromatic) && candidate.count >= supported);
    let eligible = |candidate: &&Candidate| {
        (!colorful || candidate.chromatic) && (!has_supported || candidate.count >= supported)
    };
    // At least one occupied bin always survives these predicates.
    let first = candidates
        .iter()
        .filter(eligible)
        .max_by(|a, b| a.weight.total_cmp(&b.weight))
        .ok_or(AlbumError::InvalidImage)?
        .color;
    let mut colors = [first; 3];
    let mut used = 1;
    while used < colors.len() {
        let distance = |c: [u8; 3]| {
            colors[..used]
                .iter()
                .map(|&selected| rgb_distance_squared(selected, c))
                .min()
                .unwrap_or(0)
        };
        let next = candidates
            .iter()
            .filter(eligible)
            .filter_map(|candidate| {
                let d = distance(candidate.color);
                // Avoid choosing near-duplicates from adjacent quantization bins.
                (d >= 24 * 24).then_some((candidate.color, candidate.weight * (d as f32).sqrt()))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0);
        let Some(next) = next else { break };
        colors[used] = next;
        used += 1;
    }
    if used == 2 {
        colors[2] = average_pair(colors[0], colors[1]);
    }
    Ok(Palette { colors })
}

fn valid_position(p: AlbumPosition) -> bool {
    p.x.is_finite() && p.y.is_finite() && (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)
}

fn gradient(palette: [[f32; 3]; 3], p: AlbumPosition, drift: f32) -> [f32; 3] {
    // One original diagonal, continuously looping gradient. Adjacent stops
    // share exact endpoints; a smoothstep keeps motion gentle at each stop.
    let pos = (0.72 * p.x + 0.28 * p.y + drift).rem_euclid(1.0) * 3.0;
    let i = (pos.floor() as usize).min(2);
    mix(palette[i], palette[(i + 1) % 3], smoothstep(pos - i as f32))
}

/// Stateful color-only effect. A caller must use a fixed, verified LED
/// ordering; it is not an authorization or hardware mapping.
/// Starts black, fades between album palettes over four seconds, drifts
/// slowly, and caps per-LED display-space slew/elapsed. This reduces abrupt
/// changes but is not a guarantee of photosensitivity safety.
#[derive(Debug)]
pub struct AlbumEffect {
    from: [[f32; 3]; 3],
    to: [[f32; 3]; 3],
    target: Palette,
    transition_seconds: f32,
    drift: f32,
    positions: Vec<AlbumPosition>,
    values: Vec<[f32; 3]>,
}

impl Default for AlbumEffect {
    fn default() -> Self {
        Self {
            from: [[0.0; 3]; 3],
            to: [[0.0; 3]; 3],
            target: BLACK,
            transition_seconds: TRANSITION_SECONDS,
            drift: 0.0,
            positions: Vec::new(),
            values: Vec::new(),
        }
    }
}

impl AlbumEffect {
    pub fn new() -> Self {
        Self::default()
    }

    fn current_palette(&self) -> [[f32; 3]; 3] {
        let t = smoothstep(self.transition_seconds / TRANSITION_SECONDS);
        std::array::from_fn(|i| mix(self.from[i], self.to[i], t))
    }

    /// A repeated palette does not restart its fade. If an actual change
    /// arrives mid-fade, start from the current mixed palette, not its old goal.
    pub fn set_palette(&mut self, palette: Palette) {
        if self.target == palette {
            return;
        }
        self.from = self.current_palette();
        self.to = palette.colors.map(linear);
        self.target = palette;
        self.transition_seconds = 0.0;
    }

    /// A caller losing its approved media source can explicitly fade to black.
    pub fn clear_palette(&mut self) {
        self.set_palette(BLACK)
    }

    /// Output exactly one RGB color per supplied coordinate, in input order.
    /// One instance per fixed layout; layout edits require restarting the
    /// effect instead of inheriting an arbitrary LED's smoothing history.
    /// Elapsed is a delta since the last call, not total time. Long stalls
    /// advance at most 250 ms, avoiding abrupt resumption jumps. Brightness
    /// is capped at 70% even if the caller asks for more. Explicit lowering
    /// of brightness immediately tightens the maximum, without brightening.
    pub fn colors(
        &mut self,
        positions: &[AlbumPosition],
        brightness: u8,
        elapsed: Duration,
    ) -> Result<Vec<[u8; 3]>, AlbumError> {
        if brightness > 100 {
            return Err(AlbumError::InvalidBrightness);
        }
        if positions.is_empty() || positions.len() > MAX_ALBUM_LEDS {
            return Err(AlbumError::InvalidLedCount);
        }
        if positions.iter().copied().any(|p| !valid_position(p)) {
            return Err(AlbumError::InvalidPosition);
        }
        if self.positions.is_empty() {
            self.positions.extend_from_slice(positions);
            self.values.resize(positions.len(), [0.0; 3]);
        } else if self.positions != positions {
            return Err(AlbumError::LayoutChanged);
        }

        let dt = elapsed.as_secs_f32().min(0.25);
        self.transition_seconds = (self.transition_seconds + dt).min(TRANSITION_SECONDS);
        self.drift = (self.drift + dt / DRIFT_SECONDS).rem_euclid(1.0);
        let palette = self.current_palette();
        // Round the limit down so even the represented byte does not exceed it.
        let limit = (u16::from(brightness.min(ALBUM_BRIGHTNESS_CAP)) * 255 / 100) as f32;
        let alpha = 1.0 - (-dt / 0.42).exp();
        let step_limit = MAX_STEP_PER_SECOND * dt;
        for (&position, value) in positions.iter().zip(&mut self.values) {
            let target = gradient(palette, position, self.drift).map(|v| srgb(v) * limit);
            for (component, goal) in value.iter_mut().zip(target) {
                let delta = ((goal - *component) * alpha).clamp(-step_limit, step_limit);
                *component = (*component + delta).clamp(0.0, limit);
            }
        }
        Ok(self
            .values
            .iter()
            .map(|v| v.map(|c| c.round() as u8))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BLUE: [u8; 3] = [12, 42, 232];
    const PINK: [u8; 3] = [228, 16, 174];
    const RED: [u8; 3] = [255, 0, 0];
    const POINTS: [AlbumPosition; 3] = [
        AlbumPosition { x: 0.02, y: 0.12 },
        AlbumPosition { x: 0.49, y: 0.35 },
        AlbumPosition { x: 0.91, y: 0.81 },
    ];
    const STEP: Duration = Duration::from_millis(100);

    #[test]
    fn salient_blue_and_pink_not_neutral_border() {
        let mut image = vec![[0; 3]; 32 * 32];
        for y in 4..28 {
            for x in 4..28 {
                image[y * 32 + x] = if x < 19 { BLUE } else { PINK };
            }
        }
        for x in 0..32 {
            image[x] = [255; 3];
        }
        image[5] = [255, 255, 0]; // tiny irrelevant outlier
        let p = extract_palette(&image, 32, 32).unwrap();
        assert!(
            p.colors.contains(&BLUE) && p.colors.contains(&PINK),
            "{p:?}"
        );
        assert!(!p.colors.contains(&[0; 3]));
        assert!(!p.colors.contains(&[255; 3]));
        assert!(!p.colors.contains(&[255, 255, 0]));
    }

    #[test]
    fn monochrome_dark_black_and_grayscale() {
        for color in [[0; 3], [13, 2, 8], BLUE, [42; 3]] {
            assert_eq!(extract_palette(&[color], 1, 1).unwrap().colors, [color; 3]);
            assert_eq!(
                extract_palette(&vec![color; 41 * 19], 41, 19)
                    .unwrap()
                    .colors,
                [color; 3]
            );
        }
        let gray = [[0; 3], [24; 3], [105; 3], [255; 3]];
        let p = extract_palette(&gray, 4, 1).unwrap();
        assert!(p.colors.iter().all(|c| c[0] == c[1] && c[1] == c[2]));
        let dark = extract_palette(&[[2, 0, 6], [4, 9, 3]], 2, 1).unwrap();
        assert!(dark.colors.iter().flatten().all(|&channel| channel <= 9));
    }

    #[test]
    fn maximum_image_and_invalid_inputs() {
        assert_eq!(extract_palette(&[], 0, 1), Err(AlbumError::InvalidImage));
        assert_eq!(
            extract_palette(&[], usize::MAX, 2),
            Err(AlbumError::InvalidImage)
        );
        assert_eq!(
            extract_palette(&[BLUE], 2, 1),
            Err(AlbumError::InvalidImage)
        );
        assert_eq!(
            extract_palette(&[], MAX_ALBUM_EDGE + 1, 1),
            Err(AlbumError::InvalidImage)
        );
        let image = vec![BLUE; MAX_ALBUM_PIXELS];
        assert_eq!(
            extract_palette(&image, MAX_ALBUM_EDGE, MAX_ALBUM_EDGE)
                .unwrap()
                .colors,
            [BLUE; 3]
        );
    }

    fn bounded(old: &[[u8; 3]], next: &[[u8; 3]], max: u8) {
        for (a, b) in old.iter().zip(next) {
            for (&x, &y) in a.iter().zip(b) {
                assert!(x.abs_diff(y) <= max, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn gentle_spatial_gradient_and_brightness_cap() {
        let mut effect = AlbumEffect::new();
        effect.set_palette(Palette {
            colors: [BLUE, PINK, [75, 20, 205]],
        });
        let mut last = effect.colors(&POINTS, 100, Duration::ZERO).unwrap();
        assert_eq!(last, vec![[0; 3]; POINTS.len()]);
        for _ in 0..100 {
            let next = effect.colors(&POINTS, 100, STEP).unwrap();
            bounded(&last, &next, 13); // one byte of rounding tolerance
            assert!(next.iter().flatten().all(|&c| c <= 178));
            last = next;
        }
        assert_ne!(last[0], last[1]);
        let before = last.clone();
        for _ in 0..20 {
            let next = effect.colors(&POINTS, 100, STEP).unwrap();
            bounded(&last, &next, 13);
            last = next;
        }
        assert_ne!(last, before);
        assert_eq!(effect.colors(&POINTS, 100, Duration::ZERO).unwrap(), last);
        let stalled = effect
            .colors(&POINTS, 100, Duration::from_secs(60))
            .unwrap();
        bounded(&last, &stalled, 31);
        let lower = effect.colors(&POINTS, 15, STEP).unwrap();
        assert!(lower.iter().flatten().all(|&c| c <= 38));
        assert_eq!(
            effect.colors(&POINTS, 0, STEP).unwrap(),
            vec![[0; 3]; POINTS.len()]
        );
    }

    #[test]
    fn palette_change_and_mid_transition_are_continuous() {
        let mut effect = AlbumEffect::default();
        let blue = Palette { colors: [BLUE; 3] };
        effect.set_palette(blue);
        let point = [POINTS[0]];
        let mut last = vec![[0; 3]];
        for _ in 0..100 {
            let next = effect.colors(&point, 65, STEP).unwrap();
            bounded(&last, &next, 13);
            last = next;
        }
        assert!(last[0][2] > 140);
        let pink = Palette { colors: [PINK; 3] };
        effect.set_palette(pink);
        assert_eq!(effect.colors(&point, 65, Duration::ZERO).unwrap(), last);
        for _ in 0..10 {
            let next = effect.colors(&point, 65, STEP).unwrap();
            bounded(&last, &next, 13);
            last = next;
        }
        // A change after one second has not already reached its final target.
        assert!(last[0][0] < 145 && last[0][2] > 100);
        let elapsed = effect.transition_seconds;
        effect.set_palette(pink);
        assert_eq!(effect.transition_seconds, elapsed);
        effect.set_palette(Palette { colors: [RED; 3] });
        assert_eq!(effect.colors(&point, 65, Duration::ZERO).unwrap(), last);
        for _ in 0..50 {
            let next = effect.colors(&point, 65, STEP).unwrap();
            bounded(&last, &next, 13);
            last = next;
        }
        assert!(last[0][0] > 150);
        effect.clear_palette();
        assert_eq!(effect.colors(&point, 65, Duration::ZERO).unwrap(), last);
        for _ in 0..80 {
            let next = effect.colors(&point, 65, STEP).unwrap();
            bounded(&last, &next, 13);
            last = next;
        }
        assert_eq!(last, vec![[0; 3]]);
    }

    #[test]
    fn invalid_positions_and_layout_change_fail_closed() {
        let mut effect = AlbumEffect::default();
        assert_eq!(
            effect.colors(&[], 65, STEP),
            Err(AlbumError::InvalidLedCount)
        );
        assert_eq!(
            effect.colors(
                &[AlbumPosition {
                    x: f32::NAN,
                    y: 0.0
                }],
                65,
                STEP
            ),
            Err(AlbumError::InvalidPosition)
        );
        assert_eq!(
            effect.colors(&[AlbumPosition { x: 1.01, y: 0.0 }], 65, STEP),
            Err(AlbumError::InvalidPosition)
        );
        assert_eq!(
            effect.colors(&POINTS, 101, STEP),
            Err(AlbumError::InvalidBrightness)
        );
        let many = vec![POINTS[0]; MAX_ALBUM_LEDS + 1];
        assert_eq!(
            effect.colors(&many, 65, STEP),
            Err(AlbumError::InvalidLedCount)
        );

        effect.set_palette(Palette { colors: [BLUE; 3] });
        let first = effect.colors(&POINTS, 65, STEP).unwrap();
        let changed = [POINTS[2], POINTS[0], POINTS[1]];
        assert_eq!(
            effect.colors(&changed, 65, STEP),
            Err(AlbumError::LayoutChanged)
        );
        assert_eq!(effect.colors(&POINTS, 65, Duration::ZERO).unwrap(), first);

        let mut max_effect = AlbumEffect::new();
        let valid_max = vec![POINTS[0]; MAX_ALBUM_LEDS];
        assert_eq!(
            max_effect.colors(&valid_max, 65, STEP).unwrap().len(),
            MAX_ALBUM_LEDS
        );
    }
}
