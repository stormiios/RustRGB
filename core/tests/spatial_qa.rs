//! Independent CPU-only spatial ambience acceptance tests.
//! No Controller, capture, sockets, devices, or private configuration.
use rustrgb::{
    DeviceTransform, LedPosition, Profile, SCREEN_AMBIENCE, SampleOptions,
    SpatialDevice, SpatialGeometry, SpatialPlan, SpatialZone, SPATIAL_SAFE_RATE_CAP, sample_leds,
};
use std::{hint::black_box, time::Instant};

fn transform() -> DeviceTransform {
    DeviceTransform { center_x: 0.5, center_y: 0.5, width: 0.8, height: 0.8, rotation_deg: 0.0 }
}
fn opts() -> SampleOptions {
    SampleOptions { brightness: 100, saturation: 100, black_bars: false, radius: 0.0 }
}
const LEFT: LedPosition = LedPosition { x: 0.1, y: 0.5 };
const RIGHT: LedPosition = LedPosition { x: 0.9, y: 0.5 };
fn split(w: usize, h: usize) -> Vec<[u8; 3]> {
    (0..w*h).map(|i| if i%w < w/2 { [255,0,0] } else { [0,0,255] }).collect()
}

#[test]
fn split_and_rotation_follow_layout_not_global_average() {
    let pixels = split(64,36);
    let actual = sample_leds(&pixels,64,36,transform(),&[LEFT,RIGHT],opts()).unwrap();
    assert_eq!(actual, vec![[255,0,0],[0,0,255]]);
    let flipped = DeviceTransform { rotation_deg: 180.0, ..transform() };
    assert_eq!(sample_leds(&pixels,64,36,flipped,&[LEFT,RIGHT],opts()).unwrap(),
               vec![[0,0,255],[255,0,0]]);
    let bounded = SampleOptions { brightness: 60, ..opts() };
    assert_eq!(sample_leds(&pixels,64,36,transform(),&[LEFT,RIGHT],bounded).unwrap(),
               vec![[153,0,0],[0,0,153]]);
}

#[test]
fn box_filter_mixes_light_and_black_bar_crop_is_explicit() {
    let center = LedPosition { x: 0.5, y: 0.5 };
    let mixed = sample_leds(&[[255,0,0],[0,0,255]],2,1,transform(),&[center],
        SampleOptions { radius: 0.25, ..opts() }).unwrap()[0];
    assert!(mixed[0].abs_diff(188)<=1 && mixed[1]==0 && mixed[2].abs_diff(188)<=1);
    let mut pixels = vec![[0;3];64*36];
    for y in 8..28 {
        for x in 0..64 { pixels[y*64+x] = [20,200,40]; }
    }
    let full = DeviceTransform { width: 1.0,height: 1.0,..transform() };
    let p = LedPosition{x:0.5,y:0.1};
    assert_eq!(sample_leds(&pixels,64,36,full,&[p],opts()).unwrap(),vec![[0;3]]);
    assert_eq!(sample_leds(&pixels,64,36,full,&[p],SampleOptions{black_bars:true,..opts()}).unwrap(),
               vec![[20,200,40]]);
}

#[test]
fn malformed_color_geometry_is_rejected_without_allocating_unbounded_frames() {
    let p = split(64,36);
    for invalid in [
        DeviceTransform{width:0.0,..transform()},
        DeviceTransform{center_x:f32::NAN,..transform()},
        DeviceTransform{center_x:0.0,..transform()},
        DeviceTransform{rotation_deg:f32::INFINITY,..transform()},
        DeviceTransform{rotation_deg:45.0,..transform()},
    ] {
        assert!(sample_leds(&p,64,36,invalid,&[LEFT],opts()).is_err());
    }
    assert!(sample_leds(&p,64,35,transform(),&[LEFT],opts()).is_err());
    assert!(sample_leds(&p,usize::MAX,usize::MAX,transform(),&[LEFT],opts()).is_err());
    assert!(sample_leds(&p,64,36,transform(),&[LedPosition{x:1.01,y:0.5}],opts()).is_err());
    assert!(sample_leds(&p,64,36,transform(),&[LedPosition{x:f32::NAN,y:0.5}],opts()).is_err());
    assert!(sample_leds(&p,64,36,transform(),&[],opts()).is_err());
    assert!(sample_leds(&p,64,36,transform(),&vec![LEFT;4097],opts()).is_err());
    assert!(sample_leds(&p,64,36,transform(),&[LEFT],SampleOptions{radius:f32::NAN,..opts()}).is_err());
}

fn pos(n: usize) -> Vec<LedPosition> {
    (0..n).map(|i| LedPosition{x:(i as f32+0.5)/n as f32,y:0.5}).collect()
}
fn geometry(slot: usize) -> SpatialGeometry {
    let (id,n,zones) = if slot == 0 {
        ("a".repeat(64),121,vec![
            SpatialZone{name:"JRGB1".into(),start:0,count:1},
            SpatialZone{name:"JRAINBOW1".into(),start:1,count:60},
            SpatialZone{name:"JRAINBOW2".into(),start:61,count:60},
        ])
    } else {
        ("b".repeat(64),87,vec![SpatialZone{name:"Keyboard".into(),start:0,count:87}])
    };
    SpatialGeometry{id,slot,led_names:(0..n).map(|i|format!("Fixture {i}")).collect(),
                    zones,suggested_positions:None}
}
fn device(g:&SpatialGeometry) -> SpatialDevice {
    SpatialDevice{slot:g.slot,transform:transform(),positions:pos(g.led_names.len()),
                  geometry_id:g.id.clone(),calibrated:true}
}
fn profile(target:usize) -> Profile {
    Profile{target,rgb:[0;3],level:40,effect:SCREEN_AMBIENCE,speed:100}
}
#[test]
fn calibrated_plan_and_usb_membership_fail_closed() {
    let a=geometry(0); let b=geometry(1);
    let plan=SpatialPlan{devices:vec![device(&a),device(&b)],fps:15};
    let gs=[Some(a.clone()),Some(b.clone())];
    assert!(plan.validate(profile(4),&gs).is_ok());
    assert_eq!(SPATIAL_SAFE_RATE_CAP,5);
    assert!(SpatialPlan{devices:vec![device(&a)],fps:30}.validate(profile(0),&gs).is_ok());
    assert!(SpatialPlan{devices:vec![device(&b)],fps:30}.validate(profile(1),&gs).is_ok());
    for target in [0,1,2,3] { assert!(plan.validate(profile(target),&gs).is_err()); }
    let mut bad=plan.clone();
    bad.devices[0].calibrated=false; assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.devices[1].slot=2; assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.devices[1].slot=0; assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.devices[1].positions.pop(); assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.devices[0].geometry_id="stale".into(); assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.devices[0].transform.center_x=f32::NAN;
    assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.fps=0; assert!(bad.validate(profile(4),&gs).is_err());
    bad=plan.clone(); bad.fps=31; assert!(bad.validate(profile(4),&gs).is_err());
    assert!(plan.validate(Profile{effect:0,..profile(4)},&gs).is_err());
    assert!(plan.validate(profile(4),&[Some(a),None]).is_err());
}

#[test]
fn synthetic_spatial_math_benchmark() {
    let (w,h)=(64,36);
    let pixels = split(w,h);
    let a=pos(121); let b=pos(87);
    let options=SampleOptions{brightness:40, radius:0.05, ..opts()};
    let now=Instant::now();
    for _ in 0..1000 {
        let m=sample_leds(black_box(&pixels),w,h,transform(),black_box(&a),options).unwrap();
        let k=sample_leds(black_box(&pixels),w,h,transform(),black_box(&b),options).unwrap();
        assert_eq!((m.len(),k.len()),(121,87));
        black_box((m,k));
    }
    let elapsed=now.elapsed();
    println!("1000 synthetic two-device 64x36 spatial analyses, 208 LEDs/frame: {:?} ({:.3} ms/frame). No capture, SDK or hardware.",elapsed,elapsed.as_secs_f64());
}
