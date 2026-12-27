//! Screen Ambience regression: approved synthetic RGB frames only.
//! No capture, desktop, controller, hardware, socket or private files.
use rustrgb::{DeviceTransform, LedPosition, SampleOptions, sample_leds};

const W: usize = 64;
const H: usize = 36;
const TRANSFORM: DeviceTransform = DeviceTransform {
    center_x: 0.5, center_y: 0.5, width: 0.8, height: 0.8, rotation_deg: 0.0,
};
const OPTIONS: SampleOptions = SampleOptions {
    brightness: 40, saturation: 100, black_bars: true, radius: 0.035,
};

fn split(swap: bool) -> Vec<[u8; 3]> {
    (0..W*H).map(|i| {
        if (i % W < W/2) ^ swap {[255,0,0]} else {[0,0,255]}
    }).collect()
}

#[test]
fn screen_motion_changes_mapped_leds_even_when_global_color_histogram_is_identical() {
    let a = split(false);
    let b = split(true);
    // Same full-frame RGB histogram: the uniform linear-light average is
    // necessarily unchanged. True spatial sampling must still move colors.
    let sum = |frame: &[[u8;3]]| {
        frame.iter().fold([0u32;3], |mut acc, rgb| {
            for i in 0..3 { acc[i] += rgb[i] as u32; }
            acc
        })
    };
    assert_eq!(sum(&a), sum(&b));
    let positions = [LedPosition{x:0.15,y:0.5}, LedPosition{x:0.85,y:0.5}];
    let left = sample_leds(&a,W,H,TRANSFORM,&positions,OPTIONS).unwrap();
    let right = sample_leds(&b,W,H,TRANSFORM,&positions,OPTIONS).unwrap();
    assert_eq!(left, vec![[102,0,0],[0,0,102]]);
    assert_eq!(right, vec![[0,0,102],[102,0,0]]);
    assert_ne!(left,right);
}

#[test]
fn screen_unchanged_vector_dedup_does_not_suppress_later_motion() {
    let a = split(false);
    let b = split(true);
    let positions: Vec<_> = (0..87).map(|i| LedPosition { x:(i as f32+0.5)/87.0, y:0.5 }).collect();
    let mut last = None;
    let mut writes = 0;
    for frame in [&a,&a,&b,&b,&a] {
        let colors=sample_leds(frame,W,H,TRANSFORM,&positions,OPTIONS).unwrap();
        assert_eq!(colors.len(),87);
        if last.as_ref()!=Some(&colors) {
            // Exactly the equality-based whole-vector dedup used at the
            // controller boundary. This is synthetic, not physical I/O.
            last=Some(colors);
            writes+=1;
        }
    }
    assert_eq!(writes,3);
}

#[test]
fn screen_moving_color_patch_changes_both_device_vectors_without_exceeding_brightness() {
    let msi: Vec<_> = (0..121).map(|i| LedPosition { x:(i as f32+0.5)/121.0, y:0.4 }).collect();
    let keyboard: Vec<_> = (0..87).map(|i| LedPosition { x:(i as f32+0.5)/87.0, y:0.7 }).collect();
    let mut previous=None;
    let mut changed=0;
    for x0 in (0..W-8).step_by(4) {
        let frame:Vec<_>=(0..W*H).map(|i| {
            let x=i%W;
            if (x0..x0+8).contains(&x){[245,175,0]}else{[0,20,190]}
        }).collect();
        let a=sample_leds(&frame,W,H,TRANSFORM,&msi,OPTIONS).unwrap();
        let b=sample_leds(&frame,W,H,TRANSFORM,&keyboard,OPTIONS).unwrap();
        assert_eq!((a.len(),b.len()),(121,87));
        assert!(a.iter().chain(b.iter()).flatten().all(|&c|c<=102));
        let frame=(a,b);
        if previous.as_ref()!=Some(&frame){changed+=1;}
        previous=Some(frame);
    }
    assert!(changed>=10,"spatial scene movement should not freeze vectors");
}
