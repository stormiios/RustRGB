//! Pure bounded RGB24 analysis. No capture, device I/O, or stored frame.
use std::sync::OnceLock;
use std::time::Duration;

const NX: usize = 80;
const NY: usize = 54;
const BLACK: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region { Global, Left, Right, Top, Bottom, Center }

/// Percentages (0..=100); out-of-range values are clamped.
#[derive(Clone, Copy, Debug)]
pub struct Options { pub brightness: u8, pub saturation: u8 }
impl Default for Options {
    fn default() -> Self { Self { brightness: 65, saturation: 100 } }
}

fn linear_table() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| {
        let s = i as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    }))
}

fn srgb(l: f32) -> f32 {
    if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
}

fn center_sample(i: usize, n: usize, len: usize) -> usize {
    (((2 * i + 1) as u128 * len as u128) / (2 * n) as u128) as usize
}

fn dark(p: [u8; 3]) -> bool { p.iter().all(|&c| c <= BLACK) }

/// Tightly packed RGB24, row-major top to bottom, no stride/padding.
/// Invalid/empty input returns None (caller should not send a hardware frame).
/// At most 80*54 source pixels, independent of capture resolution.
pub fn analyze_rgb(rgb: &[u8], width: usize, height: usize, region: Region, opts: Options) -> Option<[u8;3]> {
    if width == 0 || height == 0 || rgb.len() != width.checked_mul(height)?.checked_mul(3)? {
        return None;
    }
    Some(analyze(width,height,region,opts, |i| {
        let p = i*3;
        [rgb[p],rgb[p+1],rgb[p+2]]
    }))
}

/// Native RGB triplets, row-major, no allocation or packed-byte conversion.
pub fn analyze_pixels(rgb: &[[u8;3]], width: usize, height: usize, region: Region, opts: Options) -> Option<[u8;3]> {
    if width == 0 || height == 0 || rgb.len() != width.checked_mul(height)? { return None; }
    Some(analyze(width,height,region,opts, |i| rgb[i]))
}

fn analyze(width: usize, height: usize, region: Region, opts: Options, pixel: impl Fn(usize)->[u8;3]) -> [u8;3] {
    let (w,h) = (width.min(NX), height.min(NY));
    let mut sample = [[0u8;3]; NX*NY];
    let xs: [usize; NX] = std::array::from_fn(|i| if i < w { center_sample(i,w,width) } else { 0 });
    for y in 0..h {
        let base = center_sample(y,h,height) * width;
        for x in 0..w {
            sample[y*w+x] = pixel(base+xs[x]);
        }
    }
    let (mut l,mut r,mut t,mut b) = (0,w,0,h);
    // ponytail: trim consecutive uniformly near-black outer rows/columns, at most
    // one quarter at each edge. This catches common bars, not arbitrary masks.
    while t < h/4 && (l..r).all(|x| dark(sample[t*w+x])) { t += 1; }
    while b > h-h/4 && (l..r).all(|x| dark(sample[(b-1)*w+x])) { b -= 1; }
    while l < w/4 && (t..b).all(|y| dark(sample[y*w+l])) { l += 1; }
    while r > w-w/4 && (t..b).all(|y| dark(sample[y*w+r-1])) { r -= 1; }
    // Regions are relative to the cropped image, not physical LED positions.
    match region {
        Region::Global => (),
        Region::Left => r = l+(r-l).div_ceil(2),
        Region::Right => l += (r-l)/2,
        Region::Top => b = t+(b-t).div_ceil(2),
        Region::Bottom => t += (b-t)/2,
        Region::Center => {
            let (qw,qh) = ((r-l)/4,(b-t)/4);
            l+=qw; r-=qw; t+=qh; b-=qh;
        }
    }
    let table = linear_table();
    let mut sum = [0f32;3];
    for y in t..b {
        for x in l..r {
            for k in 0..3 { sum[k] += table[sample[y*w+x][k] as usize]; }
        }
    }
    let count = ((r-l)*(b-t)) as f32; // Bounds above ensure at least one sample.
    let s = sum.map(|v| srgb((v/count).clamp(0.0,1.0)));
    let hi = s[0].max(s[1]).max(s[2]);
    let lo = s[0].min(s[1]).min(s[2]);
    let sat_cap = opts.saturation.min(100) as f32 / 100.0;
    // HSV saturation ceiling, retaining the measured hue and value.
    let actual = if hi > 0.0 { (hi-lo)/hi } else { 0.0 };
    let retain = if actual > sat_cap { sat_cap/actual } else { 1.0 };
    let power = opts.brightness.min(100) as f32 / 100.0;
    s.map(|v| ((hi+(v-hi)*retain)*power*255.0).round().clamp(0.0,255.0) as u8)
}

/// Smooths in display/sRGB space. Starts black; keep one instance for the
/// selected region. No per-frame instant jumps, including after a long stall.
/// This is an ambience comfort heuristic, not a photosensitivity guarantee.
#[derive(Default, Debug)]
pub struct Smoother { value: [f32;3] }

impl Smoother {
    pub fn update(&mut self, target: [u8;3], elapsed: Duration) -> [u8;3] {
        let dt = elapsed.as_secs_f32().min(0.25);
        let alpha = 1.0-(-dt/0.42).exp();
        let max_step = 240.0*dt;
        for (v,goal) in self.value.iter_mut().zip(target) {
            let step = ((goal as f32-*v)*alpha).clamp(-max_step,max_step);
            *v = (*v+step).clamp(0.0,255.0);
        }
        self.value.map(|v| v.round() as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FULL: Options = Options { brightness:100, saturation:100 };
    fn global(p: &[u8], w:usize,h:usize) -> Option<[u8;3]> {
        analyze_rgb(p,w,h,Region::Global,FULL)
    }
    #[test] fn solid_red_blue_black() {
        for c in [[255,0,0],[0,0,255],[0,0,0],[11,9,4],[1,2,3]] {
            assert_eq!(global(&c.repeat(23*19),23,19),Some(c));
        }
    }
    #[test] fn letterbox_and_pillarbox() {
        let mut p = vec![0;32*20*3];
        for y in 4..16 { for x in 6..26 {
            p[(y*32+x)*3..(y*32+x)*3+3].copy_from_slice(&[16,44,200]);
        }}
        assert_eq!(global(&p,32,20),Some([16,44,200]));
    }
    #[test] fn linear_mixed() {
        let c=global(&[255,0,0,0,0,255],2,1).unwrap();
        assert!(c[0].abs_diff(188)<=1 && c[2].abs_diff(188)<=1 && c[1]==0);
        // Interior black remains part of average.
        assert_eq!(global(&[255,255,255,0,0,0,255,255,255],3,1),Some([213;3]));
    }
    #[test] fn regions() {
        let p=[255,0,0,0,0,255].repeat(4);
        for (r,c) in [(Region::Left,[255,0,0]),(Region::Right,[0,0,255])] {
            assert_eq!(analyze_rgb(&p,2,4,r,FULL),Some(c));
        }
        for r in [Region::Global,Region::Left,Region::Right,Region::Top,Region::Bottom,Region::Center] {
            assert_eq!(analyze_rgb(&[12,30,44],1,1,r,FULL),Some([12,30,44]));
        }
        let p=[[0,100,0].repeat(4),[0,0,200].repeat(4)].concat();
        assert_eq!(analyze_rgb(&p,4,2,Region::Top,FULL),Some([0,100,0]));
        assert_eq!(analyze_rgb(&p,4,2,Region::Bottom,FULL),Some([0,0,200]));
    }
    #[test] fn bounds_invalid_and_caps() {
        assert_eq!(global(&[],0,1),None);
        assert_eq!(global(&[],usize::MAX,2),None);
        assert_eq!(global(&[0;13],2,2),None);
        assert_eq!(global(&[0;11],2,2),None);
        assert_eq!(analyze_rgb(&[255,0,0],1,1,Region::Global,Options{brightness:40,saturation:50}),Some([102,51,51]));
        assert_eq!(analyze_rgb(&[255,0,0],1,1,Region::Global,Options{brightness:40,saturation:0}),Some([102;3]));
        assert_eq!(analyze_rgb(&[20,30,40],1,1,Region::Global,Options{brightness:255,saturation:255}),Some([20,30,40]));
    }
    #[test] fn native_rgb_triplets() {
        let p=[[255,0,0],[0,0,255]];
        assert_eq!(analyze_pixels(&p,2,1,Region::Global,FULL),global(&[255,0,0,0,0,255],2,1));
        assert_eq!(analyze_pixels(&p,2,2,Region::Global,FULL),None);
        assert_eq!(analyze_pixels(&p,usize::MAX,2,Region::Global,FULL),None);
    }
    #[test] fn smoothing_is_monotone_and_slew_bounded() {
        let mut s=Smoother::default();
        let mut prev=[0;3];
        for _ in 0..40 {
            let next=s.update([255,30,0],Duration::from_millis(100));
            assert!(next[0]>=prev[0] && next[0]-prev[0]<=24 && next[2]==0);
            prev=next;
        }
        assert!(prev[0]>=250 && prev[1].abs_diff(30)<=1);
        assert_eq!(s.update([0,0,255],Duration::ZERO),prev);
        let next=s.update([0,0,255],Duration::from_secs(60));
        assert!(next[0]<prev[0] && prev[0]-next[0]<=60 && next[2]<=60);
        for _ in 0..100 { prev=s.update([0;3],Duration::from_millis(200)); }
        assert_eq!(prev,[0;3]);
    }
    #[test] fn synthetic_benchmark() {
        let (w,h)=(1920usize,1080usize);
        let mut p=vec![0;w*h*3];
        for (i,v) in p.iter_mut().enumerate() { *v=(i.wrapping_mul(71)%256) as u8; }
        let _=global(&p,w,h);
        let now=std::time::Instant::now();
        for _ in 0..1000 { std::hint::black_box(global(std::hint::black_box(&p),w,h)); }
        println!("1000 synthetic 1080p analyses: {:?}; source sampling 4320 pixels/frame; capture excluded",now.elapsed());
    }
}

 
/// A physical-layout input is presentation data, never a device identifier.
/// Coordinates are normalized to [0,1], y increases down the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LedPosition {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceTransform {
    pub center_x: f32,
    pub center_y: f32,
    pub width: f32,
    pub height: f32,
    /// Clockwise degrees in the normalized screen square, not pixel-space.
    pub rotation_deg: f32,
}

impl Default for DeviceTransform {
    fn default() -> Self {
        Self {
            center_x: 0.5,
            center_y: 0.5,
            width: 0.8,
            height: 0.75,
            rotation_deg: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleOptions {
    pub brightness: u8,
    pub saturation: u8,
    pub black_bars: bool,
    /// Half-width/half-height of each axis-aligned sample zone, relative to
    /// the sampled content dimensions. Zero is nearest-cell sampling.
    pub radius: f32,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            brightness: 65,
            saturation: 100,
            black_bars: true,
            radius: 0.035,
        }
    }
}

pub const MAX_LED_POSITIONS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpatialError {
    InvalidFrame,
    InvalidTransform,
    InvalidPosition,
    InvalidOptions,
    InvalidLedCount,
}

impl std::fmt::Display for SpatialError {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.write_str(match self {
            Self::InvalidFrame => "Invalid packed RGB frame",
            Self::InvalidTransform => "Device layout must fit within the normalized canvas",
            Self::InvalidPosition => "LED positions must be finite and normalized to [0,1]",
            Self::InvalidOptions => "Spatial sampling settings are out of range",
            Self::InvalidLedCount => "Layout needs 1 to 4096 verified LED positions",
        })
    }
}

impl std::error::Error for SpatialError {}

fn normalized(v: f32) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

impl LedPosition {
    pub fn validate(&self) -> Result<(), SpatialError> {
        if normalized(self.x) && normalized(self.y) {
            Ok(())
        } else {
            Err(SpatialError::InvalidPosition)
        }
    }
}

impl DeviceTransform {
    fn rotation(&self) -> (f32, f32) {
        self.rotation_deg.to_radians().sin_cos()
    }

    fn raw_map(&self, pos: LedPosition, (sin, cos): (f32, f32)) -> LedPosition {
        let x = (pos.x - 0.5) * self.width;
        let y = (pos.y - 0.5) * self.height;
        LedPosition {
            x: self.center_x + x * cos - y * sin,
            y: self.center_y + x * sin + y * cos,
        }
    }

    pub fn validate(&self) -> Result<(), SpatialError> {
        if !normalized(self.center_x)
            || !normalized(self.center_y)
            || !normalized(self.width)
            || !normalized(self.height)
            || self.width == 0.0
            || self.height == 0.0
            || !self.rotation_deg.is_finite()
            || !(-360.0..=360.0).contains(&self.rotation_deg)
        {
            return Err(SpatialError::InvalidTransform);
        }
        let rotation = self.rotation();
        // The box is convex: if four corners fit, every local LED does too.
        // Permit only tiny trigonometric roundoff (e.g. a 90-degree turn).
        const EPS: f32 = 1e-5;
        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                let p = self.raw_map(LedPosition { x, y }, rotation);
                if !(-EPS..=1.0 + EPS).contains(&p.x)
                    || !(-EPS..=1.0 + EPS).contains(&p.y)
                {
                    return Err(SpatialError::InvalidTransform);
                }
            }
        }
        Ok(())
    }

    /// Useful for rendering the same layout geometry in the UI. Validation
    /// must not be bypassed to make an off-canvas rectangle appear on-screen.
    pub fn map(&self, pos: LedPosition) -> Result<LedPosition, SpatialError> {
        self.validate()?;
        pos.validate()?;
        Ok(clamp_roundoff(self.raw_map(pos, self.rotation())))
    }
}

fn clamp_roundoff(p: LedPosition) -> LedPosition {
    LedPosition {
        x: p.x.clamp(0.0, 1.0),
        y: p.y.clamp(0.0, 1.0),
    }
}

pub fn validate_transform(transform: DeviceTransform) -> Result<(), SpatialError> {
    transform.validate()
}

impl SampleOptions {
    pub fn validate(&self) -> Result<(), SpatialError> {
        if self.brightness > 100
            || self.saturation > 100
            || !self.radius.is_finite()
            || !(0.0..=0.25).contains(&self.radius)
        {
            return Err(SpatialError::InvalidOptions);
        }
        Ok(())
    }
}

/// Compute a discrete sample zone. A nearest-cell case intentionally has
/// exactly one sample, including the final pixel at normalized edge 1.
fn spatial_span(center: f32, radius: f32, len: usize) -> (usize, usize) {
    let nearest = ((center * len as f32).floor() as usize).min(len - 1);
    if radius == 0.0 {
        return (nearest, nearest + 1);
    }
    let lo = (((center - radius).max(0.0) * len as f32).floor() as usize).min(len - 1);
    let hi = (((center + radius).min(1.0) * len as f32).ceil() as usize)
        .max(lo + 1)
        .min(len);
    (lo, hi)
}

fn spatial_output(sum: [f64; 3], count: usize, opts: SampleOptions) -> [u8; 3] {
    let s = sum.map(|v| srgb(((v / count as f64).clamp(0.0, 1.0)) as f32));
    let hi = s[0].max(s[1]).max(s[2]);
    let lo = s[0].min(s[1]).min(s[2]);
    let sat_cap = opts.saturation as f32 / 100.0;
    let actual = if hi > 0.0 { (hi - lo) / hi } else { 0.0 };
    let retain = if actual > sat_cap { sat_cap / actual } else { 1.0 };
    let level = opts.brightness as f32 / 100.0;
    s.map(|v| ((hi + (v - hi) * retain) * level * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Pure spatial RGB analysis. Exactly one output per caller-supplied,
/// verified LED position, preserving order; never guesses any physical map.
/// Bounds: at most 80*54 source RGB triplets, 4096 LEDs, and one summed-area
/// table (<=81*55 RGB f64 entries) per call. No hardware or frame retention.
/// With black_bars enabled, normalized positions refer to detected content
/// (outer uniformly near-black edges trimmed by at most one quarter per side).
/// With it disabled, positions refer to the entire source frame.
/// The box and rotation use a normalized square, so render transformed
/// corners in that space before scaling to the actual display aspect ratio.
pub fn sample_leds(
    rgb: &[[u8; 3]],
    width: usize,
    height: usize,
    transform: DeviceTransform,
    positions: &[LedPosition],
    options: SampleOptions,
) -> Result<Vec<[u8; 3]>, SpatialError> {
    if width == 0 || height == 0 || width.checked_mul(height) != Some(rgb.len()) {
        return Err(SpatialError::InvalidFrame);
    }
    transform.validate()?;
    options.validate()?;
    if positions.is_empty() || positions.len() > MAX_LED_POSITIONS {
        return Err(SpatialError::InvalidLedCount);
    }
    for p in positions {
        p.validate()?;
    }

    let (w, h) = (width.min(NX), height.min(NY));
    let mut sample = [[0u8; 3]; NX * NY];
    let xs: [usize; NX] =
        std::array::from_fn(|i| if i < w { center_sample(i, w, width) } else { 0 });
    for y in 0..h {
        let base = center_sample(y, h, height) * width;
        for x in 0..w {
            sample[y * w + x] = rgb[base + xs[x]];
        }
    }

    let (mut l, mut r, mut t, mut b) = (0, w, 0, h);
    if options.black_bars {
        // Near-black letterbox/pillarbox heuristic, deliberately bounded.
        while t < h / 4 && (l..r).all(|x| dark(sample[t * w + x])) { t += 1; }
        while b > h - h / 4 && (l..r).all(|x| dark(sample[(b - 1) * w + x])) { b -= 1; }
        while l < w / 4 && (t..b).all(|y| dark(sample[y * w + l])) { l += 1; }
        while r > w - w / 4 && (t..b).all(|y| dark(sample[y * w + r - 1])) { r -= 1; }
    }

    // Linear-light summed-area table: bounded work independent of window
    // radius and LED count, and f64 avoids quantization/cancellation on dark cells.
    let stride = w + 1;
    let mut prefix = vec![[0.0f64; 3]; stride * (h + 1)];
    let table = linear_table();
    for y in 0..h {
        let mut row = [0.0; 3];
        for x in 0..w {
            let index = (y + 1) * stride + x + 1;
            let above = prefix[index - stride];
            for c in 0..3 {
                row[c] += f64::from(table[sample[y * w + x][c] as usize]);
                prefix[index][c] = above[c] + row[c];
            }
        }
    }

    let rotation = transform.rotation();
    let mut colors = Vec::with_capacity(positions.len());
    for &position in positions {
        let mapped = clamp_roundoff(transform.raw_map(position, rotation));
        let (xl, xr) = spatial_span(mapped.x, options.radius, r - l);
        let (yt, yb) = spatial_span(mapped.y, options.radius, b - t);
        let (xl, xr, yt, yb) = (xl + l, xr + l, yt + t, yb + t);
        let sum = std::array::from_fn(|c| {
            prefix[yb * stride + xr][c] - prefix[yt * stride + xr][c]
                - prefix[yb * stride + xl][c] + prefix[yt * stride + xl][c]
        });
        colors.push(spatial_output(sum, (xr - xl) * (yb - yt), options));
    }
    Ok(colors)
}

#[cfg(test)]
mod spatial_tests {
    use super::*;
    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const FULL: SampleOptions = SampleOptions {
        brightness: 100, saturation: 100, black_bars: false, radius: 0.0,
    };
    const WHOLE: DeviceTransform = DeviceTransform {
        center_x: 0.5, center_y: 0.5, width: 1.0, height: 1.0, rotation_deg: 0.0,
    };
    const LEFT: LedPosition = LedPosition { x: 0.1, y: 0.5 };
    const RIGHT: LedPosition = LedPosition { x: 0.9, y: 0.5 };
    const CENTER: LedPosition = LedPosition { x: 0.5, y: 0.5 };

    fn split(w: usize, h: usize) -> Vec<[u8; 3]> {
        (0..w*h).map(|i| if i%w < w/2 { RED } else { BLUE }).collect()
    }

    #[test]
    fn split_order_translation_resize_rotation() {
        let p = split(64, 36);
        let normal = DeviceTransform { width: 0.8, height: 0.8, ..WHOLE };
        let leds = [LEFT, RIGHT, LEFT];
        assert_eq!(sample_leds(&p, 64, 36, normal, &leds, FULL).unwrap(), [RED, BLUE, RED]);
        let rotated = DeviceTransform { rotation_deg: 180.0, ..normal };
        assert_eq!(sample_leds(&p, 64, 36, rotated, &leds, FULL).unwrap(), [BLUE, RED, BLUE]);
        let moved = DeviceTransform { center_x: 0.25, width: 0.4, ..normal };
        assert_eq!(sample_leds(&p, 64, 36, moved, &leds, FULL).unwrap(), [RED; 3]);

        let top_bottom: Vec<_> = (0..64*36).map(|i| if i/64 < 18 { RED } else { BLUE }).collect();
        let turn = DeviceTransform { rotation_deg: 90.0, ..normal };
        assert_eq!(sample_leds(&top_bottom, 64, 36, turn, &[LEFT, RIGHT], FULL).unwrap(), [RED, BLUE]);
        let pt = turn.map(LEFT).unwrap();
        assert!((pt.x - 0.5).abs() < 1e-5 && pt.y < 0.5);
    }

    #[test]
    fn spatial_zone_linear_light_and_color_caps() {
        let options = SampleOptions { radius: 0.25, ..FULL };
        let mixed = sample_leds(&[RED, BLUE], 2, 1, WHOLE, &[CENTER], options).unwrap()[0];
        assert!(mixed[0].abs_diff(188) <= 1 && mixed[2].abs_diff(188) <= 1 && mixed[1] == 0);
        let cap = SampleOptions { brightness: 40, saturation: 50, ..FULL };
        assert_eq!(sample_leds(&[RED], 1, 1, WHOLE, &[CENTER], cap).unwrap(), [[102, 51, 51]]);
        let off = SampleOptions { brightness: 0, ..FULL };
        assert_eq!(sample_leds(&[RED], 1, 1, WHOLE, &[CENTER], off).unwrap(), [[0; 3]]);
        assert_eq!(sample_leds(&[RED, BLUE], 2, 1, WHOLE, &[LedPosition{x:1.0,y:1.0}], FULL).unwrap(), [BLUE]);
    }

    #[test]
    fn black_bars_are_optional_content_mapping() {
        let mut p=vec![[0;3];16*12];
        for y in 3..9 {
            for x in 4..12 { p[y*16+x]=if x<8 { RED } else { BLUE }; }
        }
        let top = LedPosition {x:0.05,y:0.05};
        assert_eq!(sample_leds(&p,16,12,WHOLE,&[top],FULL).unwrap(),[[0;3]]);
        let options=SampleOptions{black_bars:true,..FULL};
        assert_eq!(sample_leds(&p,16,12,WHOLE,&[top],options).unwrap(),[RED]);
        assert_eq!(sample_leds(&[[0;3];16],4,4,WHOLE,&[CENTER],options).unwrap(),[[0;3]]);
        assert_eq!(sample_leds(&[BLUE],1,1,WHOLE,&[CENTER],options).unwrap(),[BLUE]);
    }

    #[test]
    fn rejects_bad_layout_or_frame_before_sampling() {
        assert_eq!(sample_leds(&[],usize::MAX,2,WHOLE,&[CENTER],FULL),Err(SpatialError::InvalidFrame));
        assert_eq!(sample_leds(&[RED],1,2,WHOLE,&[CENTER],FULL),Err(SpatialError::InvalidFrame));
        assert_eq!(sample_leds(&[RED],1,1,WHOLE,&[],FULL),Err(SpatialError::InvalidLedCount));
        let many=vec![CENTER;MAX_LED_POSITIONS+1];
        assert_eq!(sample_leds(&[RED],1,1,WHOLE,&many,FULL),Err(SpatialError::InvalidLedCount));
        for invalid in [
            DeviceTransform {width:0.0,..WHOLE},
            DeviceTransform {height:f32::NAN,..WHOLE},
            DeviceTransform {rotation_deg:361.0,..WHOLE},
            DeviceTransform {rotation_deg:45.0,..WHOLE},
            DeviceTransform {center_x:0.1,..WHOLE},
            DeviceTransform {center_y:f32::INFINITY,..WHOLE},
        ] {
            assert_eq!(validate_transform(invalid), Err(SpatialError::InvalidTransform));
            assert_eq!(sample_leds(&[RED],1,1,invalid,&[CENTER],FULL),Err(SpatialError::InvalidTransform));
        }
        for p in [LedPosition{x:f32::NAN,y:0.0}, LedPosition{x:0.0,y:-0.001}] {
            assert_eq!(sample_leds(&[RED],1,1,WHOLE,&[p],FULL),Err(SpatialError::InvalidPosition));
        }
        for opts in [
            SampleOptions{radius:f32::NAN,..FULL},
            SampleOptions{radius:0.26,..FULL},
            SampleOptions{brightness:101,..FULL},
            SampleOptions{saturation:101,..FULL},
        ] {
            assert_eq!(sample_leds(&[RED],1,1,WHOLE,&[CENTER],opts),Err(SpatialError::InvalidOptions));
        }
    }

    #[test]
    fn independent_led_smoothing_and_bounded_output() {
        let p=split(64,36);
        let results=sample_leds(&p,64,36,WHOLE,&[LEFT,RIGHT],FULL).unwrap();
        let mut smoothers=[Smoother::default(),Smoother::default()];
        let first:Vec<_>=smoothers.iter_mut().zip(&results).map(|(s,&c)|s.update(c,Duration::from_millis(100))).collect();
        assert!(first[0][0]>0 && first[0][0]<=24 && first[0][2]==0);
        assert!(first[1][2]>0 && first[1][2]<=24 && first[1][0]==0);
        let points=vec![CENTER;MAX_LED_POSITIONS];
        let all=sample_leds(&p,64,36,WHOLE,&points,FULL).unwrap();
        assert_eq!(all.len(),MAX_LED_POSITIONS);
        assert!(all.iter().all(|&c|c==BLUE));
    }
}


#[cfg(test)]
mod gaming_motion_tests {
    use super::*;

    const W: usize = 64;
    const H: usize = 36;
    const FRAME_TIME: Duration = Duration::from_millis(200); // 5 Hz writes
    const RED: [u8;3] = [255,0,0];
    const BLUE: [u8;3] = [0,0,255];
    const WHOLE: DeviceTransform = DeviceTransform {
        center_x:0.5, center_y:0.5, width:1.0, height:1.0, rotation_deg:0.0,
    };
    const POSITIONS: [LedPosition;2] = [
        LedPosition{x:0.15,y:0.5}, LedPosition{x:0.85,y:0.5},
    ];
    const SPATIAL: SampleOptions = SampleOptions {
        brightness:65, saturation:100, black_bars:true, radius:0.035,
    };
    const UNIFORM: Options = Options {brightness:65,saturation:100};

    fn frame_split(boundary:usize, left:[u8;3], right:[u8;3]) -> Vec<[u8;3]> {
        (0..W*H).map(|i| if i%W<boundary {left} else {right}).collect()
    }

    fn cap_change(old:[u8;3], next:[u8;3]) {
        // 240 units/s * .2s, with one byte of rounding tolerance.
        for (a,b) in old.into_iter().zip(next) {
            assert!(a.abs_diff(b)<=49, "{old:?} to {next:?}");
        }
    }

    #[test]
    fn equal_palette_motion_requires_spatial_sampling_not_uniform() {
        let left_red = frame_split(W/2,RED,BLUE);
        let left_blue = frame_split(W/2,BLUE,RED);
        // Same global color histogram, different distribution. This is an
        // intentional limitation of uniform fallback, not a frozen mapper.
        let uniform_a = analyze_pixels(&left_red,W,H,Region::Global,UNIFORM).unwrap();
        let uniform_b = analyze_pixels(&left_blue,W,H,Region::Global,UNIFORM).unwrap();
        assert_eq!(uniform_a,uniform_b);
        let targets_a=sample_leds(&left_red,W,H,WHOLE,&POSITIONS,SPATIAL).unwrap();
        let targets_b=sample_leds(&left_blue,W,H,WHOLE,&POSITIONS,SPATIAL).unwrap();
        assert_eq!(targets_a,[[166,0,0],[0,0,166]]);
        assert_eq!(targets_b,[[0,0,166],[166,0,0]]);
        let mut smooth=[Smoother::default(),Smoother::default()];
        let first=[smooth[0].update(targets_a[0],FRAME_TIME),smooth[1].update(targets_a[1],FRAME_TIME)];
        assert!(first[0][0]>0 && first[1][2]>0); // no zero-time black preframe
        let mut before=first;
        for _ in 0..8 {
            before=[smooth[0].update(targets_a[0],FRAME_TIME),smooth[1].update(targets_a[1],FRAME_TIME)];
        }
        let after=[smooth[0].update(targets_b[0],FRAME_TIME),smooth[1].update(targets_b[1],FRAME_TIME)];
        assert!(after[0][2]>=25 && after[1][0]>=25);
        assert!(after[0][0].abs_diff(before[0][0])>=25 && after[1][2].abs_diff(before[1][2])>=25);
        for i in 0..2 {cap_change(before[i],after[i]);}
        println!("Same palette motion: uniform={uniform_a:?}; spatial 5Hz {before:?} -> {after:?}");
    }

    #[test]
    fn uniform_tracks_scene_color_proportions_without_calibration() {
        let a=frame_split(8, RED, BLUE);
        let b=frame_split(56, RED, BLUE);
        let from = analyze_pixels(&a,W,H,Region::Global,UNIFORM).unwrap();
        let to = analyze_pixels(&b,W,H,Region::Global,UNIFORM).unwrap();
        assert!(from[2]>from[0] && to[0]>to[2]);
        let mut smooth=Smoother::default();
        let mut before=[0;3];
        for _ in 0..8 {before=smooth.update(from,FRAME_TIME);}
        let after=smooth.update(to,FRAME_TIME);
        cap_change(before,after);
        assert!(after[0]>before[0]+10 && after[2]+10<before[2]);
        println!("Uniform scene shift 5Hz {before:?} -> {after:?}");
    }

    #[test]
    fn muted_dark_letterbox_and_single_black_frame_are_bounded() {
        let mut smoother=Smoother::default();
        let opts=SampleOptions {brightness:80,saturation:35,..SPATIAL};
        let a=vec![[80,100,120];W*H];
        let b=vec![[120,75,98];W*H];
        let dark=vec![[5,8,12];W*H];
        let mut bars=vec![[0;3];W*H];
        for y in 9..27 {
            for x in 16..48 { bars[y*W+x]=[55,75,200]; }
        }
        let full=vec![[55,75,200];W*H];
        let mut previous=[0;3];
        let center=[LedPosition{x:0.5,y:0.5}];
        let scenes=[a,b,dark,bars.clone()];
        for (index,scene) in scenes.iter().enumerate() {
            let target=sample_leds(scene,W,H,WHOLE,&center,opts).unwrap()[0];
            let next=smoother.update(target,FRAME_TIME);
            cap_change(previous,next);
            assert_ne!(next,previous,"scene {index} should react");
            assert!(next.iter().all(|&c|c<=204));
            previous=next;
            for _ in 0..6 {
                let next=smoother.update(target,FRAME_TIME);
                cap_change(previous,next);
                previous=next;
            }
        }
        // Ignore bars maps to content consistently, independently of geometry.
        let bar_target=sample_leds(&bars,W,H,WHOLE,&POSITIONS,opts).unwrap();
        let full_target=sample_leds(&full,W,H,WHOLE,&POSITIONS,opts).unwrap();
        assert_eq!(bar_target,full_target);
        // A transient black frame is legitimate sample data; smoothing fades
        // instead of instantly flashing off, then smoothly recovers.
        let black=sample_leds(&vec![[0;3];W*H],W,H,WHOLE,&center,opts).unwrap()[0];
        let after_black=smoother.update(black,FRAME_TIME);
        cap_change(previous,after_black);
        assert_ne!(after_black,[0;3]);
        let recovered=smoother.update(full_target[0],FRAME_TIME);
        cap_change(after_black,recovered);
        assert_ne!(recovered,[0;3]);
        println!("Transient black 5Hz {previous:?} -> {after_black:?} -> {recovered:?}");
        // A very dim real scene can eventually become dark. Do not invent
        // screen colors or disable valid black, and keep the output bounded.
    }
}
