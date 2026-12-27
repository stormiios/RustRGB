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
