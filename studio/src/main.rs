#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Native Studio UI. Preview never constructs a live controller or captures the screen.
use eframe::egui::{self, *};
use std::time::Instant;
mod live;
mod layout_ui;
use layout_ui::LayoutDraft;
use live::Live;
use rustrgb::{Command, Profile as CoreProfile};
#[cfg(feature="native-engine")] use rustrgb::native::{NativeGoveeController,NativeGoveeStatus};

const SHELL: Color32 = Color32::from_rgb(16,19,24);
const NAV: Color32 = Color32::from_rgb(21,26,33);
const SURFACE: Color32 = Color32::from_rgb(26,32,40);
const SOFT: Color32 = Color32::from_rgb(37,47,58);
const BORDER: Color32 = Color32::from_rgb(49,64,80);
const TEXT: Color32 = Color32::from_rgb(239,244,248);
const MUTED: Color32 = Color32::from_rgb(166,181,196);
const QUIET: Color32 = Color32::from_rgb(133,151,166);
const ACCENT: Color32 = Color32::from_rgb(126,189,239);
const ON_ACCENT: Color32 = Color32::from_rgb(11,32,46);
const PALETTE: [(Color32,&str);7] = [
    (Color32::from_rgb(126,189,239),"Frost"), (Color32::from_rgb(244,173,101),"Amber"),
    (Color32::from_rgb(238,119,130),"Coral"), (Color32::from_rgb(163,139,235),"Lavendel"),
    (Color32::from_rgb(108,200,170),"Mint"), (Color32::from_rgb(244,244,236),"Perle"),
    (Color32::from_rgb(56,91,152),"Midnatt"),
];
const DEVICES: [(&str,&str,Icon);5] = [
    ("Alle 3 enheter","Samlet · fast farge",Icon::Grid),
    ("MSI B760M","Gaming Plus WiFi · USB",Icon::Chip),
    ("HyperX Alloy Origins","Core · USB",Icon::Keyboard),
    ("Govee H6047","PC-lys · LAN",Icon::Lamp),
    ("Begge USB","MSI + HyperX",Icon::Grid)
];
#[derive(Clone, Copy, PartialEq)]
enum Effect { Solid, Breathe, Rainbow, Cycle, Ambience, Album }
impl Effect { fn label(self)->&'static str {match self{Self::Solid=>"Fast",Self::Breathe=>"Pust",Self::Rainbow=>"Regnbue",Self::Cycle=>"Skift",Self::Ambience=>"Screen Ambience",Self::Album=>"Album Ambience"}} }
#[derive(Clone, Copy)]
struct Draft {h:f32,s:f32,v:f32, brightness:f32,speed:f32,effect:Effect}
impl Draft {
    fn new(h:f32,s:f32,v:f32)->Self{Self{h,s,v,brightness:0.82,speed:0.45,effect:Effect::Solid}}
    fn color(self)->Color32{hsv(self.h,self.s,self.v)}
}
#[derive(Clone)]
struct Profile {name:String,draft:Draft,target:Option<usize>}
#[derive(Clone, Copy, PartialEq)]
enum Tab{Lighting,Devices,Profiles,Settings}
#[derive(Clone, Copy)]
enum Icon{Logo,Sun,Grid,Folder,Settings,Chip,Keyboard,Lamp,Chevron,Plus,Check,Play,Stop,Shield,Reset}
struct Studio {
    tab:Tab,target:usize,draft:Draft,hex:String,profile:usize,profiles:Vec<Profile>,
    profile_name:String,profile_menu:bool,preset_open:bool,profile_page:usize,live:Option<Live>,active:bool,started:Instant,reduced_motion:bool,
    status:String,capture_frame:Option<u8>,capture_name:&'static str,layout:LayoutDraft,album_layout:LayoutDraft,native_preview:bool,native_live:bool,native_notice:Option<String>,
    #[cfg(feature="native-engine")] native_controller:Option<NativeGoveeController>,
    #[cfg(feature="native-engine")] native_pending:Option<CoreProfile>,
    #[cfg(feature="native-engine")] native_closing:bool,
}
impl Default for Studio{
    fn default()->Self{
        let (h,s,v)=rgb_hsv(Color32::from_rgb(148,216,247));let mut draft=Draft::new(h,s,v);draft.brightness=0.65;draft.speed=(80.-25.)/175.;draft.effect=Effect::Breathe;
        Self {tab:Tab::Lighting,target:1,draft,hex:hex(draft.color()),profile:0,
            profiles:vec![
                Profile{name:"Studio".into(),draft,target:None},
                Profile{name:"Frost".into(),draft:Draft::new(0.54,0.37,1.0),target:None},
                Profile{name:"Amber".into(),draft:Draft::new(0.085,0.63,0.98),target:None},
                Profile{name:"Midnatt".into(),draft:Draft::new(0.65,0.68,0.72),target:None},
            ],profile_name:String::new(),profile_menu:false,preset_open:false,profile_page:0,live:None,active:false,started:Instant::now(),
            reduced_motion:false,status:"Klar til å forhåndsvise et utkast".into(),capture_frame:None,capture_name:"RustRGB-Studio-actual-preview.png",layout:LayoutDraft::default(),album_layout:LayoutDraft::default(),native_preview:false,native_live:false,native_notice:None, #[cfg(feature="native-engine")] native_controller:None, #[cfg(feature="native-engine")] native_pending:None, #[cfg(feature="native-engine")] native_closing:false,}
    }
}
// Conventional display/sRGB HSV. The canvas, marker, HEX and RGB share one mapping.
fn hsv(h:f32,s:f32,v:f32)->Color32{
    let h=h.rem_euclid(1.)*6.;let s=s.clamp(0.,1.);let v=v.clamp(0.,1.);
    let c=v*s;let x=c*(1.-(h.rem_euclid(2.)-1.).abs());let m=v-c;
    let (r,g,b)=match h.floor() as u32{0=>(c,x,0.),1=>(x,c,0.),2=>(0.,c,x),3=>(0.,x,c),4=>(x,0.,c),_=>(c,0.,x)};
    let to8=|z:f32|((z+m)*255.).round().clamp(0.,255.) as u8;
    Color32::from_rgb(to8(r),to8(g),to8(b))
}
fn rgb_hsv(c:Color32)->(f32,f32,f32){
    let [r,g,b]=[c.r(),c.g(),c.b()].map(|x|x as f32/255.);
    let hi=r.max(g).max(b);let lo=r.min(g).min(b);let d=hi-lo;
    let h=if d<=f32::EPSILON{0.}else if hi==r{((g-b)/d).rem_euclid(6.)/6.}else if hi==g{((b-r)/d+2.)/6.}else{((r-g)/d+4.)/6.};
    (h,if hi==0.{0.}else{d/hi},hi)
}
fn sv_point(r:Rect,s:f32,v:f32)->Pos2{pos2(r.left()+r.width()*s,r.top()+r.height()*(1.-v))}
fn point_sv(r:Rect,p:Pos2)->(f32,f32){(((p.x-r.left())/r.width()).clamp(0.,1.),(1.-(p.y-r.top())/r.height()).clamp(0.,1.))}

fn screen_supported(target:usize)->bool{matches!(target,1|2|4)}
fn native_static_target(target:usize,effect:Effect)->bool{target==3&&effect==Effect::Solid}
fn initial_screen_spatial(live:bool,calibrated:bool)->bool{!live||calibrated}
fn synthetic_screen(t:f32)->Color32 {
    // Pure illustration, not screen data. Slowly blend between sample hues.
    let samples=[[55.,128.,201.],[125.,198.,214.],[225.,157.,106.],[119.,101.,184.]];
    let phase=(t.max(0.)*0.30).rem_euclid(samples.len() as f32);
    let i=phase.floor() as usize;let f=phase.fract();let eased=f*f*(3.-2.*f);
    let a=samples[i];let b=samples[(i+1)%samples.len()];
    Color32::from_rgb((a[0]+(b[0]-a[0])*eased).round()as u8,(a[1]+(b[1]-a[1])*eased).round()as u8,(a[2]+(b[2]-a[2])*eased).round()as u8)
}
fn ui_target(core:usize)->usize{[1,2,3,0,4].get(core).copied().unwrap_or(0)}
fn core_target(ui:usize)->usize{[3,0,1,2,4].get(ui).copied().unwrap_or(3)}
impl Draft{
    fn core(self,target:usize)->CoreProfile{
        let c=self.color();CoreProfile{target:core_target(target),rgb:[c.r(),c.g(),c.b()],level:(self.brightness*100.).round().clamp(1.,if self.effect==Effect::Album{70.}else{100.}) as u8,
            effect:match self.effect{Effect::Solid=>0,Effect::Breathe=>1,Effect::Rainbow=>2,Effect::Cycle=>3,Effect::Ambience=>4,Effect::Album=>5},
            speed:if matches!(self.effect,Effect::Ambience|Effect::Album){100}else{(25.+self.speed.clamp(0.,1.)*175.).round() as u16}}
    }
    fn from_core(p:CoreProfile)->Self{
        let (h,s,v)=rgb_hsv(Color32::from_rgb(p.rgb[0],p.rgb[1],p.rgb[2]));
        Self{h,s,v,brightness:p.level as f32/100.,speed:(p.speed as f32-25.)/175.,effect:match p.effect{1=>Effect::Breathe,2=>Effect::Rainbow,3=>Effect::Cycle,4=>Effect::Ambience,5=>Effect::Album,_=>Effect::Solid}}
    }
}
fn hex(c:Color32)->String{format!("{:02X}{:02X}{:02X}",c.r(),c.g(),c.b())}
fn parse_hex(hex:&str)->Option<Color32>{
    let h=hex.trim().trim_start_matches('#');if h.len()!=6||!h.bytes().all(|b|b.is_ascii_hexdigit()){return None;}
    let [_,r,g,b]=u32::from_str_radix(h,16).ok()?.to_be_bytes();Some(Color32::from_rgb(r,g,b))
}
fn rect(x:f32,y:f32,w:f32,h:f32)->Rect{Rect::from_min_size(pos2(x,y),vec2(w.max(0.),h.max(0.)))}
fn fill(p:&Painter,r:Rect,rad:u8,c:Color32){p.rect_filled(r,rad,c);}
fn stroke(p:&Painter,r:Rect,rad:u8,c:Color32){p.rect_stroke(r,rad,Stroke::new(1_f32,c),StrokeKind::Inside);}
fn panel(p:&Painter,r:Rect){fill(p,r,12,SURFACE);stroke(p,r,12,BORDER);}
fn text(p:&Painter,x:f32,y:f32,s:impl ToString,size:f32,c:Color32){
    let family=if size>=18.{FontFamily::Name("StudioSemibold".into())}else{FontFamily::Proportional}; p.text(pos2(x,y),Align2::LEFT_TOP,s,FontId::new(size,family),c);
}
fn centered(p:&Painter,r:Rect,s:impl ToString,size:f32,c:Color32){
    p.text(r.center(),Align2::CENTER_CENTER,s,FontId::proportional(size),c);
}
fn line(p:&Painter,a:Pos2,b:Pos2,c:Color32){p.line_segment([a,b],Stroke::new(1_f32,c));}
fn icon(p:&Painter,c:Pos2,kind:Icon,color:Color32,size:f32){
    let s=size/20.;let pt=|x:f32,y:f32| c+vec2(x*s,y*s);
    let st=Stroke::new(1.65f32,color);
    let path=|points:&[(f32,f32)]|p.add(Shape::line(points.iter().map(|&(x,y)|pt(x,y)).collect(),st));
    let r=|a:(f32,f32),b:(f32,f32),rad:u8|p.rect_stroke(Rect::from_min_max(pt(a.0,a.1),pt(b.0,b.1)),rad,st,StrokeKind::Middle);
    match kind{
        Icon::Logo=>{p.circle_stroke(c,8.*s,st);path(&[(-3.,-5.),(4.,-5.),(-2.,1.),(4.,1.),(-3.,7.)]);}
        Icon::Sun=>{p.circle_stroke(c,4.*s,st);for i in 0..8{let t=i as f32*std::f32::consts::TAU/8.;p.line_segment([c+vec2(t.cos(),t.sin())*6.*s,c+vec2(t.cos(),t.sin())*9.*s],st);}}
        Icon::Grid=>{for x in [-7.,2.]{for y in [-7.,2.]{r((x,y),(x+5.,y+5.),1);}}}
        Icon::Folder=>{path(&[(-8.,-4.),(-4.,-4.),(-2.,-7.),(7.,-7.),(7.,6.),(-8.,6.),(-8.,-4.)]);path(&[(-5.,1.),(3.,1.)]);}
        Icon::Settings=>{p.circle_stroke(c,4.*s,st);p.circle_stroke(c,8.*s,st);for i in 0..8{let a=i as f32*std::f32::consts::TAU/8.;p.line_segment([c+vec2(a.cos(),a.sin())*8.*s,c+vec2(a.cos(),a.sin())*10.*s],st);}}
        Icon::Chip=>{r((-6.,-6.),(6.,6.),2);r((-2.,-2.),(2.,2.),1);for t in [-4.,0.,4.]{path(&[(t,-9.),(t,-6.)]);path(&[(t,6.),(t,9.)]);path(&[(-9.,t),(-6.,t)]);path(&[(6.,t),(9.,t)]);}}
        Icon::Keyboard=>{r((-9.,-5.),(9.,5.),2);for y in [-2.,1.]{for x in [-6.,-3.,0.,3.,6.]{p.circle_filled(pt(x,y),0.85*s,color);}}path(&[(-3.,3.),(3.,3.)]);}
        Icon::Lamp=>{path(&[(-5.,1.),(-7.,-3.),(-5.,-7.),(0.,-8.),(5.,-7.),(7.,-3.),(5.,1.),(3.,3.),(3.,6.),(-3.,6.),(-3.,3.),(-5.,1.)]);path(&[(-3.,9.),(3.,9.)]);}
        Icon::Chevron=>{path(&[(-4.,-2.),(0.,3.),(4.,-2.)]);}
        Icon::Plus=>{path(&[(-6.,0.),(6.,0.)]);path(&[(0.,-6.),(0.,6.)]);}
        Icon::Check=>{path(&[(-6.,0.),(-2.,4.),(6.,-5.)]);}
        Icon::Play=>{path(&[(-4.,-6.),(6.,0.),(-4.,6.),(-4.,-6.)]);}
        Icon::Stop=>{r((-5.,-5.),(5.,5.),1);}
        Icon::Shield=>{path(&[(-7.,-5.),(0.,-8.),(7.,-5.),(6.,2.),(0.,8.),(-6.,2.),(-7.,-5.)]);path(&[(-3.,0.),(-1.,3.),(4.,-3.)]);}
        Icon::Reset=>{p.circle_stroke(c,6.5*s,st);path(&[(-8.,-7.),(-8.,-1.),(-2.,-1.)]);}
    };
}
fn response(ui:&mut Ui,r:Rect,id:impl std::hash::Hash,label:&str,selected:bool,enabled:bool)->Response{
    let a=ui.interact(r,ui.id().with(id),if enabled{Sense::click()}else{Sense::hover()});
    a.widget_info(||WidgetInfo::selected(WidgetType::Button,enabled,selected,label));
    a
}
fn pressed(ui:&Ui,a:&Response)->bool{
    a.clicked() || (a.has_focus()&&ui.input(|i|i.key_pressed(Key::Enter)||i.key_pressed(Key::Space)))
}
fn button(ui:&mut Ui,r:Rect,id:impl std::hash::Hash,label:&str,kind:Option<Icon>,primary:bool,enabled:bool)->bool{
    let a=response(ui,r,id,label,false,enabled);
    let p=ui.painter();
    fill(p,r,8,if !enabled{SURFACE}else if primary{if a.hovered(){Color32::from_rgb(158,209,249)}else{ACCENT}}else if a.hovered(){SOFT}else{Color32::from_rgb(27,35,45)});
    stroke(p,r,8,if a.has_focus(){ACCENT}else if primary&&enabled{Color32::from_rgb(175,219,250)}else{BORDER});
    let c=if primary&&enabled{ON_ACCENT}else if enabled{TEXT}else{QUIET};
    if let Some(i)=kind{icon(p,pos2(r.left()+18.,r.center().y),i,c,16.);centered(p,r.translate(vec2(7.,0.)),label,13.5,c);}
    else{centered(p,r,label,13.5,c);}
    enabled&&pressed(ui,&a)
}
fn slider(ui:&mut Ui,r:Rect,id:&str,level:&mut f32,color:Color32)->bool{
    let a=ui.interact(r,ui.id().with(id),Sense::click_and_drag());
    a.widget_info(||WidgetInfo::slider(true,*level as f64,id));
    let track=rect(r.left(),r.center().y-2.,r.width(),4.);
    let mut change=false;
    if a.clicked()||a.dragged(){if let Some(pos)=a.interact_pointer_pos(){*level=((pos.x-r.left())/r.width()).clamp(0.,1.);change=true;}}
    if a.has_focus(){let delta=ui.input(|i|(i.key_pressed(Key::ArrowRight) as i32-i.key_pressed(Key::ArrowLeft) as i32) as f32*0.02);if delta!=0.{*level=(*level+delta).clamp(0.,1.);change=true;}}
    let p=ui.painter();fill(p,track,2,BORDER);fill(p,rect(track.left(),track.top(),track.width()**level,4.),2,color);
    let knob=pos2(track.left()+track.width()**level,track.center().y);
    p.circle_filled(knob,7.,TEXT);p.circle_stroke(knob,7.,Stroke::new(1_f32,color));
    if a.has_focus(){p.circle_stroke(knob,10.,Stroke::new(1_f32,ACCENT));}change
}
fn grad_mesh(p:&Painter,r:Rect,colors:[Color32;4]){
    let mut m=Mesh::default();
    for (pt,col) in [r.left_top(),r.right_top(),r.right_bottom(),r.left_bottom()].into_iter().zip(colors){m.colored_vertex(pt,col);}
    m.add_triangle(0,1,2);m.add_triangle(0,2,3);p.add(Shape::mesh(m));
}
fn hue_bar(ui:&mut Ui,r:Rect,h:&mut f32)->bool{
    let a=ui.interact(r,ui.id().with("hue"),Sense::click_and_drag());
    a.widget_info(||WidgetInfo::slider(true,*h as f64,"Fargetone"));
    let mut change=false;
    if a.clicked()||a.dragged(){if let Some(pos)=a.interact_pointer_pos(){*h=((pos.x-r.left())/r.width()).clamp(0.,0.9999);change=true;}}
    if a.has_focus(){let d=ui.input(|i|(i.key_pressed(Key::ArrowRight) as i32-i.key_pressed(Key::ArrowLeft) as i32) as f32*0.01);if d!=0.{*h=(*h+d).rem_euclid(1.);change=true;}}
    let p=ui.painter();let bar=rect(r.left(),r.center().y-4.,r.width(),8.);
    for i in 0..6{let s=i as f32/6.;let e=(i+1) as f32/6.;let col=hsv(s,1.,1.);let next=hsv(e,1.,1.);grad_mesh(p,rect(bar.left()+bar.width()*s,bar.top(),bar.width()/6.+0.1,8.),[col,next,next,col]);}
    let pos=pos2(bar.left()+bar.width()**h,bar.center().y);
    p.circle_filled(pos,8.,hsv(*h,0.95,1.));p.circle_stroke(pos,8.,Stroke::new(2_f32,TEXT));
    if a.has_focus(){p.circle_stroke(pos,11.,Stroke::new(1_f32,ACCENT));}change
}
fn saturation(ui:&mut Ui,r:Rect,h:f32,s:&mut f32,v:&mut f32)->bool{
    let a=ui.interact(r,ui.id().with("saturation"),Sense::click_and_drag());
    a.widget_info(||WidgetInfo::labeled(WidgetType::Slider,true,"Metning og lysverdi, bruk piltaster"));
    let mut change=false;
    if a.clicked()||a.dragged(){if let Some(pos)=a.interact_pointer_pos(){(*s,*v)=point_sv(r,pos);change=true;}}
    if a.has_focus(){let (dx,dy)=ui.input(|i|((i.key_pressed(Key::ArrowRight)as i32-i.key_pressed(Key::ArrowLeft)as i32)as f32*0.02,(i.key_pressed(Key::ArrowUp)as i32-i.key_pressed(Key::ArrowDown)as i32)as f32*0.02));if dx!=0.||dy!=0.{*s=(*s+dx).clamp(0.,1.);*v=(*v+dy).clamp(0.,1.);change=true;}}
    let p=ui.painter();let cols=24;let rows=16;
    let mut m=Mesh::default();
    for y in 0..=rows{for x in 0..=cols{let u=x as f32/cols as f32;let t=y as f32/rows as f32;m.colored_vertex(pos2(r.left()+r.width()*u,r.top()+r.height()*t),hsv(h,u,1.-t));}}
    for y in 0..rows{for x in 0..cols{let i=(y*(cols+1)+x)as u32;let j=i+(cols+1)as u32;m.add_triangle(i,i+1,j+1);m.add_triangle(i,j+1,j);}}
    p.add(Shape::mesh(m));stroke(p,r,2,BORDER);
    let at=sv_point(r,*s,*v);
    p.circle_stroke(at,8.,Stroke::new(4_f32,Color32::from_black_alpha(100)));
    p.circle_stroke(at,8.,Stroke::new(2_f32,TEXT));if a.has_focus(){stroke(p,r,2,ACCENT);}change
}
impl Studio {
    fn edit(&mut self){self.hex=hex(self.draft.color());self.status="Utkast endret · ikke sendt til maskinvare".into();}
    fn choose_target(&mut self,i:usize){if self.native_live&&i!=3{self.status="Native LIVE støtter bare Govee.".into();return;}self.target=i;self.layout.choose_target(core_target(i));self.album_layout.choose_target(core_target(i));self.active=false;if (self.target==0||self.target==3)&&!matches!(self.draft.effect,Effect::Ambience|Effect::Album){self.draft.effect=Effect::Solid;}self.status=format!("Utkast for {}",DEVICES[i].0);}
    fn load_profile(&mut self,i:usize){self.profile=i;self.draft=self.profiles[i].draft;if let Some(target)=self.profiles[i].target{if !self.native_live{self.target=target;}}self.layout.choose_target(core_target(self.target));self.album_layout.choose_target(core_target(self.target));if self.draft.effect==Effect::Ambience{self.layout.spatial=initial_screen_spatial(self.live.is_some(),self.live.as_ref().is_some_and(|l|self.layout.plan(core_target(self.target),&l.snapshot).is_some()));}if (self.target==0||self.target==3)&&!matches!(self.draft.effect,Effect::Ambience|Effect::Album){self.draft.effect=Effect::Solid;}self.edit();self.profile_menu=false;self.active=false;self.status=format!("Profilutkast «{}» valgt",self.profiles[i].name);}
    fn preview_color(&self)->Color32{ if self.draft.effect==Effect::Album{let t=if self.active&&self.live.is_none()&&!self.reduced_motion{self.started.elapsed().as_secs_f32()}else{0.}; return layout_ui::album_color(0.5,0.5,t,None);}
        if self.draft.effect==Effect::Ambience{
            let t=if self.active&&self.live.is_none()&&!self.reduced_motion{self.started.elapsed().as_secs_f32()}else{0.};
            let [r,g,b]=rustrgb::scale(synthetic_screen(t).to_array()[..3].try_into().unwrap(),self.draft.brightness);
            return Color32::from_rgb(r,g,b);
        }
        let p=self.draft.core(self.target);let t=if self.active&&!self.reduced_motion&&self.live.is_none(){self.started.elapsed().as_secs_f32()}else{0.};
        let [r,g,b]=if self.active&&!self.reduced_motion&&self.live.is_none(){rustrgb::scale(p.frame(t),p.level as f32/100.)}else{rustrgb::scale(p.rgb,p.level as f32/100.)};Color32::from_rgb(r,g,b)
    }
    fn select_screen_ambience(&mut self)->bool{if self.native_live{self.status="Native LIVE støtter kun fast Govee-farge.".into();return false;}
        if !screen_supported(self.target){self.status="Skjermstyring støttes foreløpig bare på USB-enheter.".into();return false;}
        match rustrgb::builtin_profile(20,core_target(self.target)){Ok(p)=>{self.draft=Draft::from_core(p);self.layout.spatial=initial_screen_spatial(self.live.is_some(),self.live.as_ref().is_some_and(|l|self.layout.plan(p.target,&l.snapshot).is_some()));self.layout.choose_target(core_target(self.target));self.active=false;self.preset_open=false;self.status="Screen Ambience valgt som utkast · ingen skjermlesing".into();true},Err(e)=>{self.status=e.to_string();false}}
    }
    fn select_album_ambience(&mut self)->bool{if self.native_live{self.status="Native LIVE støtter kun fast Govee-farge.".into();return false;}
        if !screen_supported(self.target){self.status="Album Ambience: kun MSI / HyperX / Begge USB.".into();return false;}
        match rustrgb::builtin_profile(21,core_target(self.target)){Ok(p)=>{
            self.draft=Draft::from_core(p);self.album_layout.spatial=true;self.album_layout.choose_target(core_target(self.target));
            self.active=false;self.preset_open=false;self.status="Album Ambience valgt - ingen medielesing".into();true
        },Err(e)=>{self.status=e.to_string();false}}
    }
    fn supports_animation(&self)->bool{
        if self.native_live||self.target==0||self.target==3{return false;}
        self.live.as_ref().map_or(true,|l|l.snapshot.target_capabilities(core_target(self.target)).2)
    }
    fn top_nav(&mut self,ui:&mut Ui,r:Rect){
        fill(ui.painter(),r,0,Color32::from_rgb(24,30,38));
        line(ui.painter(),pos2(r.left(),r.top()+1.),pos2(r.right(),r.top()+1.),Color32::from_rgb(42,54,66));
        line(ui.painter(),r.left_bottom(),r.right_bottom(),BORDER);
        let logo=rect(r.left()+16.,r.top()+10.,28.,28.);
        fill(ui.painter(),logo,7,Color32::from_rgb(43,65,81));stroke(ui.painter(),logo,7,Color32::from_rgb(72,99,120));icon(ui.painter(),logo.center(),Icon::Logo,ACCENT,19.);
        text(ui.painter(),logo.right()+9.,r.top()+15.,"RustRGB Studio",15.,TEXT);
        let tab_w=if r.width()<980.{99.}else{108.};let start=r.left()+201.;
        for (i,(tab,ic,label)) in [(Tab::Lighting,Icon::Sun,"Belysning"),(Tab::Devices,Icon::Grid,"Enheter"),(Tab::Profiles,Icon::Folder,"Profiler"),(Tab::Settings,Icon::Settings,"Innstillinger")].into_iter().enumerate(){
            let q=rect(start+i as f32*(tab_w+4.),r.top()+5.,tab_w,38.);let sel=self.tab==tab;
            let a=response(ui,q,("nav-tab",i),label,sel,true);
            if a.hovered()||sel{fill(ui.painter(),q,7,if sel{Color32::from_rgb(39,52,65)}else{SURFACE});}
            if sel{fill(ui.painter(),rect(q.left()+9.,q.bottom()-2.,q.width()-18.,2.),1,ACCENT);}
            if a.has_focus(){stroke(ui.painter(),q,7,ACCENT);}
            icon(ui.painter(),pos2(q.left()+15.,q.center().y),ic,if sel{ACCENT}else{MUTED},16.);
            text(ui.painter(),q.left()+29.,q.top()+10.,label,12.5,if sel{TEXT}else{MUTED});
            if pressed(ui,&a){self.tab=tab;self.profile_menu=false;}a.on_hover_text(label);
        }
        let badge=rect(r.right()-112.,r.top()+11.,96.,26.);
        fill(ui.painter(),badge,6,Color32::from_rgb(29,41,48));stroke(ui.painter(),badge,6,Color32::from_rgb(49,74,87));centered(ui.painter(),badge,if let Some(l)=&self.live{if l.available(){"LIVE"}else if l.already_running{"LUKK KOPI"}else{"UTILGJENGELIG"}}else if self.native_live{if self.native_controller_available(){"NATIVE LIVE"}else{"NATIVE LÅST"}}else if self.native_preview{"NATIVE TEST"}else{"UI PREVIEW"},10.5,ACCENT);
    }
    fn sidebar(&mut self,ui:&mut Ui,r:Rect){
        fill(ui.painter(),r,0,NAV);line(ui.painter(),r.right_top(),r.right_bottom(),BORDER);
        let x=r.left()+18.;
        text(ui.painter(),x,r.top()+21.,"Enheter",20.,TEXT);
        text(ui.painter(),x,r.top()+48.,"Velg mål for utkast",12.,QUIET);
        text(ui.painter(),x,r.top()+83.,if self.live.is_some(){"SISTE SØK"}else if self.native_live{"MODELLER"}else if self.native_preview{"MODELLPROFILER"}else{"ILLUSTRATIV LISTE"},10.8,QUIET);
        let count=rect(r.right()-44.,r.top()+78.,26.,22.);fill(ui.painter(),count,6,SOFT);let count_text=self.live.as_ref().map_or("3".into(),|l|l.snapshot.devices.iter().filter(|d|d.state==rustrgb::DeviceState::Connected).count().to_string());centered(ui.painter(),count,count_text,11.,MUTED);
        for (row,i) in [1usize,2,3,4,0].into_iter().enumerate(){let (name,sub,ic)=&DEVICES[i];
            let q=rect(x-5.,r.top()+105.+row as f32*55.,r.width()-26.,47.);
            let sel=self.target==i;
            let allowed=!self.native_live||i==3;let a=response(ui,q,("device",i),name,sel,allowed);
            if sel||a.hovered(){fill(ui.painter(),q,8,if sel{SOFT}else{SURFACE});if sel{stroke(ui.painter(),q,8,BORDER);fill(ui.painter(),rect(q.left(),q.top()+8.,3.,36.),1,ACCENT);}}
            icon(ui.painter(),pos2(q.left()+22.,q.center().y),*ic,if sel{ACCENT}else{MUTED},19.);
            text(ui.painter(),q.left()+40.,q.top()+7.,name,13.,if sel{TEXT}else{MUTED});
            let desc=self.live.as_ref().map_or_else(||if self.native_live{if i==3{self.native_status_text().into()}else{"Native låst".into()}}else if self.native_preview&&matches!(i,1|2|3){"Må valideres".into()}else{sub.to_string()},|l|if i==0{"Kun godkjente mål".into()}else if i==4{"MSI + HyperX".into()}else{l.state_text(i-1).into()});text(ui.painter(),q.left()+40.,q.top()+26.,desc,12.,QUIET);
            if allowed&&pressed(ui,&a){self.choose_target(i);self.tab=Tab::Lighting;}
        }
        let y=r.top()+397.;
        line(ui.painter(),pos2(x,y),pos2(r.right()-17.,y),BORDER);
        text(ui.painter(),x,y+18.,"PROFILER",11.,QUIET);
        for i in 0..self.profiles.len().min(4){
            let q=rect(x-3.,y+41.+i as f32*34.,r.width()-27.,30.);
            let name=self.profiles[i].name.clone();
            let a=response(ui,q,("profile-side",i),&name,self.profile==i,true);
            if a.hovered()||self.profile==i{fill(ui.painter(),q,6,SOFT);}
            ui.painter().circle_filled(pos2(q.left()+12.,q.center().y),5.,self.profiles[i].draft.color());
            text(ui.painter(),q.left()+25.,q.top()+5.,name,12.5,MUTED);
            if self.profile==i{icon(ui.painter(),pos2(q.right()-13.,q.center().y),Icon::Check,ACCENT,13.);}
            if pressed(ui,&a){self.load_profile(i);}
        }
        let bottom=rect(x-3.,r.bottom()-52.,r.width()-27.,34.);
        fill(ui.painter(),bottom,7,Color32::from_rgb(25,36,44));stroke(ui.painter(),bottom,7,BORDER);
        ui.painter().circle_filled(pos2(bottom.left()+14.,bottom.center().y),3.5,ACCENT);
        text(ui.painter(),bottom.left()+25.,bottom.top()+9.,if let Some(l)=&self.live{if l.snapshot.attached{"LOKAL KONTROLL"}else{"IKKE TILKOBLET"}}else if self.native_live{"NATIVE / GOVEE"}else if self.native_preview{"NATIVE / KUN DEMO"}else{"LOKAL UI-PROTOTYPE"},10.5,MUTED);
    }
    fn header(&mut self,ui:&mut Ui,r:Rect){
        let title=match self.tab{Tab::Lighting if self.target==1&&r.width()>720.=>"MSI B760M Gaming Plus WiFi",Tab::Lighting=>DEVICES[self.target].0,Tab::Devices=>"Enheter",Tab::Profiles=>"Profiler",Tab::Settings=>"Innstillinger"};
        text(ui.painter(),r.left(),r.top()+3.,if self.live.as_ref().is_some_and(|l|l.available()){if self.tab==Tab::Lighting{"BELYSNING  /  LIVE"}else{"STUDIO  /  LIVE"}}else if self.live.is_some(){"STUDIO  /  UTILGJENGELIG"}else if self.native_live{"NATIVE  /  GOVEE"}else if self.native_preview{"NATIVE  /  DEMO"}else if self.tab==Tab::Lighting{"BELYSNING  /  DEMO"}else{"STUDIO  /  DEMO"},10.5,QUIET);
        text(ui.painter(),r.left(),r.top()+21.,title,if r.width()>720.{23.5}else{22.},TEXT);
        let q=rect(r.right()-137.,r.top()+21.,137.,32.);
        let name=self.profiles[self.profile].name.clone();
        let a=response(ui,q,"top-profile",&format!("Profil {name}"),self.profile_menu,true);
        fill(ui.painter(),q,8,if a.hovered()||self.profile_menu{SOFT}else{SURFACE});stroke(ui.painter(),q,8,BORDER);
        ui.painter().circle_filled(pos2(q.left()+15.,q.center().y),5.,self.draft.color());
        text(ui.painter(),q.left()+27.,q.top()+10.,name,13.,TEXT);
        icon(ui.painter(),pos2(q.right()-16.,q.center().y),Icon::Chevron,MUTED,16.);
        if pressed(ui,&a){self.profile_menu=!self.profile_menu;}
        if let Some(l)=&self.live{
            if self.tab==Tab::Lighting&&!l.snapshot.busy&&!l.closing{
                let p=self.draft.core(self.target);
                let album=self.draft.effect==Effect::Album;let spatial=album||(self.draft.effect==Effect::Ambience&&self.layout.spatial);
                let plan=if album{self.album_layout.plan(p.target,&l.snapshot)}else if spatial{self.layout.plan(p.target,&l.snapshot)}else{None};
                let reason=l.apply_block_reason(p,plan.as_ref()).or_else(||(spatial&&plan.is_none()).then(||if album{"Album Ambience krever bekreftede LED-kart for USB-enhetene.".into()}else{"Velg LED-kart og bekreft hvert USB-kart, eller velg Én farge.".into()}));
                if let Some(reason)=reason{let rr=rect(r.left(),r.top()+57.,r.width(),16.);let painter=ui.painter().with_clip_rect(rr);text(&painter,rr.left(),rr.top(),reason.as_str(),11.5,MUTED);ui.interact(rr,ui.id().with("apply-block-inline"),Sense::hover()).on_hover_text(reason);}
            }
        }
    }
    fn profile_dropdown(&mut self,ui:&mut Ui,header:Rect){
        if !self.profile_menu{return;}
        let y=header.top()+64.;let x=header.right()-175.;
        let h=(self.profiles.len().min(6) as f32*36.+12.).max(48.);
        // Foreground area is independent from underlying controls.
        Area::new(Id::new("profile-dropdown")).order(Order::Foreground).fixed_pos(pos2(x,y)).show(ui.ctx(),|ui|{
            let (r,_)=ui.allocate_exact_size(vec2(175.,h),Sense::hover());
            panel(ui.painter(),r);
            for i in 0..self.profiles.len().min(6){
                let q=rect(r.left()+6.,r.top()+6.+i as f32*36.,163.,32.);
                let name=self.profiles[i].name.clone();
                if button(ui,q,("profile-menu",i),&name,None,self.profile==i,true){self.load_profile(i);}
            }
        });
    }
    fn ambience_editor(&mut self,ui:&mut Ui,r:Rect){
        let phase=if self.live.is_none()&&!self.native_live&&self.active&&!self.reduced_motion{self.started.elapsed().as_secs_f32()}else{0.};
        let snapshot=self.live.as_ref().map(|l|&l.snapshot);
        let album=self.draft.effect==Effect::Album;
        let layout=if album{&mut self.album_layout}else{&mut self.layout};
        if layout.editor_mode(ui,r,core_target(self.target),snapshot,&mut self.draft.brightness,phase,&mut self.preset_open,album){
            self.status="Oppsett endret – kun utkast, ingen skjermlesing startet".into();
        }
    }
    fn lighting(&mut self,ui:&mut Ui,r:Rect){
        if matches!(self.draft.effect,Effect::Ambience|Effect::Album){self.ambience_editor(ui,r);return;}
        let gap=18.;let effect_h=108.;
        let card=rect(r.center().x-r.width().min(775.)/2.,r.top(),r.width().min(775.),(r.height()-effect_h-gap).min(325.));
        let control=rect(card.left(),card.bottom()+gap,card.width(),effect_h);
        panel(ui.painter(),card);panel(ui.painter(),control);
        let pad=23.;let lx=card.left()+pad;let ly=card.top()+17.;
        line(ui.painter(),pos2(card.left()+14.,card.top()+2.),pos2(card.right()-14.,card.top()+2.),Color32::from_rgb(63,84,100));
        text(ui.painter(),lx,ly,"Fargestudio",19.,TEXT);
        text(ui.painter(),lx,ly+29.,format!("Farge · {}",DEVICES[self.target].0),12.,MUTED);
        let usable=card.width()-pad*2.;let sv_w=(usable*0.55-13.).min(350.);let sv_h=(card.height()-160.).clamp(118.,165.);
        let picker=rect(lx,ly+48.,sv_w,sv_h);
        let sx=picker.right()+28.;let sw=(card.right()-pad-sx).min(225.);
        let swatch=rect(sx,picker.top(),sw,(sv_h*0.48).clamp(60.,76.));
        let changed=saturation(ui,picker,self.draft.h,&mut self.draft.s,&mut self.draft.v);
        let hue=rect(lx,picker.bottom()+8.,picker.width(),22.);
        let hc=hue_bar(ui,hue,&mut self.draft.h);if changed||hc{self.edit();}
        let c=self.draft.color();let contrast=if (c.r() as u32*299+c.g()as u32*587+c.b()as u32*114)/1000>133{Color32::from_rgb(18,40,53)}else{TEXT};
        fill(ui.painter(),swatch,10,c);stroke(ui.painter(),swatch,10,Color32::from_white_alpha(70));
        text(ui.painter(),sx+13.,swatch.top()+11.,"Valgt farge",12.,contrast);
        text(ui.painter(),sx+13.,swatch.top()+31.,format!("#{}",hex(c)),21.,contrast);
        let field=rect(sx,swatch.bottom()+9.,sw,30.);
        fill(ui.painter(),field,6,Color32::from_rgb(22,30,40));stroke(ui.painter(),field,6,BORDER);
        text(ui.painter(),field.left()+9.,field.top()+8.,"HEX",10.5,MUTED);
        text(ui.painter(),field.left()+50.,field.top()+5.,"#",14.,MUTED);
        let input=rect(field.left()+60.,field.top()+3.,field.width()-65.,25.);
        let hex_edit=ui.put(input,TextEdit::singleline(&mut self.hex).font(FontId::monospace(13.5)).text_color(TEXT).frame(false).hint_text("RRGGBB").char_limit(7));
        if hex_edit.changed(){if let Some(color)=parse_hex(&self.hex){let (h,s,v)=rgb_hsv(color);self.draft.h=h;self.draft.s=s;self.draft.v=v;self.status="Utkast endret · ikke sendt til maskinvare".into();}}
        if hex_edit.lost_focus()&&parse_hex(&self.hex).is_none(){self.hex=hex(self.draft.color());}
        let channel_y=field.bottom()+8.;let cw=(sw-8.)/3.;
        for (i,(label,value)) in [("R",c.r()),("G",c.g()),("B",c.b())].into_iter().enumerate(){
            let q=rect(sx+i as f32*(cw+4.),channel_y,cw,29.);
            fill(ui.painter(),q,6,SOFT);stroke(ui.painter(),q,6,BORDER);
            text(ui.painter(),q.left()+7.,q.top()+8.,label,10.5,MUTED);
            ui.painter().text(pos2(q.right()-7.,q.center().y),Align2::RIGHT_CENTER,value,FontId::monospace(12.),TEXT);
        }
        let palette_y=card.bottom()-56.;
        let sep=palette_y-7.;line(ui.painter(),pos2(lx,sep),pos2(card.right()-pad,sep),BORDER);
        text(ui.painter(),lx,palette_y,"Hurtigpalett",12.5,TEXT);
        let spacing=((picker.width()-5.)/7.).clamp(30.,47.);
        let mut x=lx;
        for (i,(color,name)) in PALETTE.iter().enumerate(){
            let q=rect(x,palette_y+21.,28.,28.);let sel=self.draft.color()==*color;let a=response(ui,q,("palette",i),name,sel,true);
            ui.painter().circle_filled(q.center(),11.5,*color);
            if a.hovered()||sel||a.has_focus(){ui.painter().circle_stroke(q.center(),14.,Stroke::new(1.6f32,ACCENT));}
            if pressed(ui,&a){let (h,s,v)=rgb_hsv(*color);self.draft.h=h;self.draft.s=s;self.draft.v=v;self.edit();}
            a.on_hover_text(*name);x+=spacing;
        }
        text(ui.painter(),sx,palette_y,"Forhåndsinnstillinger",12.5,TEXT);
        let reset=rect(sx,palette_y+20.,sw,30.);
        if button(ui,reset,"open-presets","Velg preset",Some(Icon::Chevron),false,true){self.preset_open=true;}
        let cx=control.left()+18.;let cy=control.top()+13.;let cwr=control.width()-36.;
        let seg_w=cwr*0.53-9.;
        text(ui.painter(),cx,cy,"Effekt",15.,TEXT);
        let can_animate=self.supports_animation();
        let bw=(seg_w-18.)/4.;
        for (i,e) in [Effect::Solid,Effect::Breathe,Effect::Rainbow,Effect::Cycle].into_iter().enumerate(){
            let q=rect(cx+i as f32*(bw+6.),cy+25.,bw,32.);
            let enabled=e==Effect::Solid||can_animate;
            let a=response(ui,q,("effect",i),e.label(),self.draft.effect==e,enabled);
            fill(ui.painter(),q,7,if self.draft.effect==e{Color32::from_rgb(47,72,91)}else if a.hovered()&&enabled{SOFT}else{SURFACE});
            stroke(ui.painter(),q,7,if self.draft.effect==e{Color32::from_rgb(94,144,177)}else{BORDER});
            centered(ui.painter(),q,e.label(),13.,if !enabled{QUIET}else if self.draft.effect==e{TEXT}else{MUTED});
            if enabled&&pressed(ui,&a){self.draft.effect=e;self.active=false;self.status="Effekt valgt i utkast".into();}
        }
        text(ui.painter(),cx,cy+69.,if can_animate{"USB-effekter · kun utkast"}else if self.target==0||self.target==3{"Govee · kun fast farge"}else{"Søk på nytt for effekter"},11.,QUIET);
        let rx=cx+seg_w+23.;let rw=control.right()-18.-rx;
        line(ui.painter(),pos2(rx-12.,cy+4.),pos2(rx-12.,control.bottom()-16.),BORDER);
        text(ui.painter(),rx,cy,"Lysstyrke",12.5,TEXT);
        ui.painter().text(pos2(control.right()-18.,cy),Align2::RIGHT_TOP,format!("{}%",(self.draft.brightness*100.).round()as u32),FontId::proportional(12.),MUTED);
        if slider(ui,rect(rx,cy+19.,rw,18.),"Lysstyrke",&mut self.draft.brightness,ACCENT){self.draft.brightness=self.draft.brightness.max(0.01);self.status="Lysstyrke endret i utkast".into();}
        let yy=cy+48.;let speed_on=can_animate&&self.draft.effect!=Effect::Solid;
        text(ui.painter(),rx,yy,"Hastighet",12.5,if speed_on{TEXT}else{QUIET});
        if speed_on{ui.painter().text(pos2(control.right()-18.,yy),Align2::RIGHT_TOP,format!("{:.2}×",0.25+self.draft.speed*1.75),FontId::proportional(12.),MUTED);if slider(ui,rect(rx,yy+19.,rw,18.),"Hastighet",&mut self.draft.speed,ACCENT){self.status="Hastighet endret i utkast".into();}}
        else{fill(ui.painter(),rect(rx,yy+26.,rw,4.),2,BORDER);ui.painter().circle_filled(pos2(rx+rw*self.draft.speed,yy+28.),6.,QUIET);}
    }
    fn live_devices(&mut self,ui:&mut Ui,r:Rect){
        let Some(l)=self.live.as_mut() else{return;};
        let mut chosen=None;
        let setup=rect(r.left(),r.top(),r.width(),142.);panel(ui.painter(),setup);
        let ready=l.snapshot.attached&&l.snapshot.devices.iter().any(|d|d.state==rustrgb::DeviceState::Connected);
        text(ui.painter(),setup.left()+16.,setup.top()+12.,if ready{"Enheter funnet"}else{"Koble til RGB-enhetene"},17.,TEXT);
        let caption=if !l.available(){"En annen instans kan allerede kontrollere RGB."}else if l.snapshot.attached{"OpenRGB er tilkoblet. Søk er skrivebeskyttet."}else{"Bruk eksisterende OpenRGB. Ingen lys endres under søk."};
        text(ui.painter(),setup.left()+16.,setup.top()+45.,caption,12.,MUTED);
        let cta=rect(setup.right()-171.,setup.top()+12.,155.,32.);
        if button(ui,cta,"connect-scan",if l.snapshot.attached{"Søk på nytt"}else{"Koble til og søk"},Some(Icon::Reset),true,l.idle()){
            l.connect_and_scan();
        }
        let path=rect(setup.left()+16.,setup.top()+64.,setup.width()-122.,29.);
        fill(ui.painter(),path,6,SOFT);stroke(ui.painter(),path,6,BORDER);
        let editable=l.idle()&&!l.snapshot.attached;
        if l.snapshot.attached{let value=l.snapshot.backend_path.as_ref().map(|p|p.to_string_lossy().into_owned()).unwrap_or_else(||"Bekreftet lokal OpenRGB".to_owned());let clip=ui.painter().with_clip_rect(path.shrink(4.));text(&clip,path.left()+7.,path.top()+6.,&value,12.,MUTED);ui.interact(path,ui.id().with("verified-backend-path"),Sense::hover()).on_hover_text(value);}else{ui.put(path.shrink2(vec2(7.,4.)),TextEdit::singleline(&mut l.path).frame(false).text_color(TEXT).hint_text("Finn OpenRGB automatisk / velg fil").interactive(editable));}
        if button(ui,rect(path.right()+8.,path.top(),82.,29.),"browse-backend",if l.snapshot.attached{"Koble fra"}else{"Velg fil"},None,false,l.idle()){
            if l.snapshot.attached{l.submit(Command::Disconnect);}else if let Some(p)=live::choose_exe(){l.path=p;}
        }
        let step_text=if ready{"2. Velg en enhet nedenfor.  3. Velg farge og bekreft Bruk."}else{"1. Koble til og søk.  2. Velg en enhet.  3. Bekreft Bruk."};
        text(ui.painter(),setup.left()+16.,setup.top()+106.,step_text,12.,if ready{TEXT}else{QUIET});
        text(ui.painter(),r.left()+2.,setup.bottom()+8.,l.scan_age(),12.,QUIET);
        for i in 1..=3{
            let q=rect(r.left(),setup.bottom()+29.+(i-1)as f32*71.,r.width(),64.);panel(ui.painter(),q);
            let d=&l.snapshot.devices[i-1];
            let ic=rect(q.left()+12.,q.top()+14.,37.,37.);fill(ui.painter(),ic,8,SOFT);icon(ui.painter(),ic.center(),DEVICES[i].2,ACCENT,20.);
            text(ui.painter(),q.left()+61.,q.top()+10.,DEVICES[i].0,15.,TEXT);
            text(ui.painter(),q.left()+61.,q.top()+31.,format!("{} · {}",l.state_text(i-1),DEVICES[i].1),11.5,MUTED);
            let detail=match (d.zones,d.leds){(Some((a,b)),Some(n))=>format!("{a}/{b} soner · {n} logiske LED · {}",d.detail),_=>d.detail.clone()};
            let p=ui.painter().with_clip_rect(rect(q.left()+61.,q.top()+47.,q.width()-160.,18.));
            text(&p,q.left()+61.,q.top()+47.,detail,10.8,QUIET);
            if button(ui,rect(q.right()-88.,q.center().y-15.,75.,30.),("live-target",i),"Velg",None,false,true){chosen=Some(i);}
        }
        if let Some(i)=chosen{self.choose_target(i);self.tab=Tab::Lighting;}
    }
    fn native_controller_available(&self)->bool{
        #[cfg(feature="native-engine")] {return self.native_controller.is_some();}
        #[cfg(not(feature="native-engine"))] {false}
    }
    fn native_status_text(&self)->&'static str{
        #[cfg(feature="native-engine")]
        if let Some(c)=&self.native_controller{let sn=c.snapshot();if sn.busy{return "Arbeider...";}return match sn.status{NativeGoveeStatus::NotScanned=>"Ikke søkt",NativeGoveeStatus::Ready if sn.can_apply=>"Klar for Bruk",NativeGoveeStatus::Ready=>"Søk på nytt",NativeGoveeStatus::Locked=>"Låst / ikke godkjent",NativeGoveeStatus::Sent=>"Sendt - verifiser fysisk",NativeGoveeStatus::Incomplete=>"Ufullstendig sending",NativeGoveeStatus::Stopped=>"Stoppet"};}
        "Ikke tilgjengelig"
    }
    fn native_live_devices(&mut self,ui:&mut Ui,r:Rect){
        let setup=rect(r.left(),r.top(),r.width(),126.);panel(ui.painter(),setup);
        text(ui.painter(),setup.left()+16.,setup.top()+13.,"RustRGB Native",19.,TEXT);
        text(ui.painter(),setup.left()+16.,setup.top()+43.,"Kun godkjent Govee-skrivebordslys (H6047). Ingen OpenRGB.",12.5,MUTED);
        text(ui.painter(),setup.left()+16.,setup.top()+70.,"Søk leser lokal status. Bruk krever egen bekreftelse.",12.,QUIET);
        text(ui.painter(),setup.left()+16.,setup.top()+93.,"Lukk andre RGB-programmer før du bruker lysene.",12.,QUIET);
        #[cfg(feature="native-engine")]
        let sn=self.native_controller.as_ref().map(|c|c.snapshot());
        #[cfg(feature="native-engine")]
        let scan_enabled=sn.is_some_and(|s|!s.busy)&&!self.native_closing;
        #[cfg(not(feature="native-engine"))]
        let scan_enabled=false;
        if button(ui,rect(setup.right()-162.,setup.top()+13.,146.,32.),"native-scan","Søk etter lys",Some(Icon::Reset),true,scan_enabled){
            #[cfg(feature="native-engine")]
            if let Some(c)=&self.native_controller{self.native_pending=None;self.native_notice=c.scan().err().map(|e|format!("Søk kunne ikke starte: {e}"));}
        }
        let mut chosen=None;
        for i in 1..=3{
            let q=rect(r.left(),setup.bottom()+12.+(i-1)as f32*84.,r.width(),75.);panel(ui.painter(),q);
            let ic=rect(q.left()+13.,q.top()+16.,43.,43.);fill(ui.painter(),ic,8,SOFT);icon(ui.painter(),ic.center(),DEVICES[i].2,if i==3{ACCENT}else{QUIET},22.);
            text(ui.painter(),q.left()+68.,q.top()+10.,DEVICES[i].0,15.,TEXT);
            text(ui.painter(),q.left()+68.,q.top()+31.,if i==3{self.native_status_text()}else{"Native kontroll ikke verifisert"},12.,if i==3{MUTED}else{QUIET});
            let detail=if i==3{
                #[cfg(feature="native-engine")]
                {sn.and_then(|v|v.brightness.zip(v.rgb)).map_or_else(||"Fast farge - ingen power-on".into(),|(level,[rr,gg,bb])|format!("Siste leste status: #{rr:02X}{gg:02X}{bb:02X} / {level}%"))}
                #[cfg(not(feature="native-engine"))]
                {"Native-motor ikke inkludert".to_owned()}
            }else{"Ingen HID-sending - fysisk test gjenstår".into()};
            let cp=ui.painter().with_clip_rect(rect(q.left()+68.,q.top()+52.,q.width()-200.,18.));text(&cp,q.left()+68.,q.top()+52.,detail,11.5,QUIET);
            if button(ui,rect(q.right()-108.,q.center().y-16.,95.,32.),("native-actual-target",i),if i==3{"Velg"}else{"Låst"},None,false,i==3){chosen=Some(i);}
        }
        if let Some(i)=chosen{self.choose_target(i);self.tab=Tab::Lighting;}
    }
    fn native_footer(&mut self,ui:&mut Ui,r:Rect){
        fill(ui.painter(),r,0,Color32::from_rgb(25,34,43));line(ui.painter(),r.left_top(),r.right_top(),BORDER);
        let x=r.left()+22.;let y=r.top()+8.;let swatch=rect(x,y+1.,29.,29.);
        fill(ui.painter(),swatch,7,self.draft.color());stroke(ui.painter(),swatch,7,Color32::from_white_alpha(70));
        let p=self.draft.core(self.target);
        #[cfg(feature="native-engine")]
        let sn=self.native_controller.as_ref().map(|c|c.snapshot());
        #[cfg(feature="native-engine")]
        let enabled=native_static_target(self.target,self.draft.effect)&&sn.is_some_and(|s|s.can_apply&&!s.busy)&&!self.native_closing;
        #[cfg(not(feature="native-engine"))]
        let enabled=false;
        #[cfg(feature="native-engine")]
        let stop_enabled=sn.is_some_and(|s|s.busy||matches!(s.status,NativeGoveeStatus::Sent|NativeGoveeStatus::Incomplete|NativeGoveeStatus::Ready))&&!self.native_closing;
        #[cfg(not(feature="native-engine"))]
        let stop_enabled=false;
        let label=if !native_static_target(self.target,self.draft.effect){"Native LIVE: kun Govee / fast farge"}else{self.native_status_text()};
        text(ui.painter(),x+41.,y,label,12.5,TEXT);
        #[cfg(feature="native-engine")]
        let status=self.native_notice.as_deref().unwrap_or_else(||sn.map_or(self.status.as_str(),|s|s.message));
        #[cfg(not(feature="native-engine"))]
        let status=self.status.as_str();
        let sr=rect(x+41.,y+17.,r.width()-290.,18.);text(&ui.painter().with_clip_rect(sr),sr.left(),sr.top(),status,12.,QUIET);ui.interact(sr,ui.id().with("native-full-status"),Sense::hover()).on_hover_text(status);
        let stop=rect(r.right()-218.,r.top()+9.,80.,32.);let apply=rect(r.right()-130.,r.top()+9.,110.,32.);
        if button(ui,stop,"native-stop","Stopp",Some(Icon::Stop),false,stop_enabled){
            #[cfg(feature="native-engine")]
            if let Some(c)=&self.native_controller{self.native_pending=None;self.native_notice=None;c.stop();self.status="Stopp forespurt. Siste farge kan bli stående.".into();}
        }
        #[cfg(feature="native-engine")] let to_devices=!enabled&&native_static_target(self.target,self.draft.effect)&&sn.is_some_and(|s|!s.busy)&&!self.native_closing;
        #[cfg(not(feature="native-engine"))] let to_devices=false;
        if button(ui,apply,"native-apply",if to_devices{"Enheter"}else{"Bruk"},Some(if to_devices{Icon::Grid}else{Icon::Play}),true,enabled||to_devices){
            if to_devices{self.tab=Tab::Devices;}else{
                #[cfg(feature="native-engine")]
                {self.native_pending=Some(p);}
            }
        }
    }
    #[cfg(feature="native-engine")]
    fn native_apply_modal(&mut self,ctx:&Context){
        let Some(p)=self.native_pending else{return;};
        let Some(c)=&self.native_controller else{self.native_pending=None;return;};
        if self.native_closing||!c.snapshot().can_apply||p.target!=2||p.effect!=0||p.validate().is_err(){self.native_pending=None;self.status="Søk etter Govee på nytt før Bruk.".into();return;}
        let modal=Modal::new(Id::new("native-govee-confirm")).show(ctx,|ui|{
            ui.set_width(388.);ui.heading("Bruke fysisk Govee-lys?");
            ui.label(format!("Godkjent skrivebordslys - #{:02X}{:02X}{:02X} / {}%",p.rgb[0],p.rgb[1],p.rgb[2],p.level));
            ui.label("Lokal status kontrolleres på nytt. Kun fast farge og lysstyrke; lyset slås ikke på.");
            ui.label("Lukk andre RGB-programmer før bekreftelse. Sending er ikke en fysisk kvittering; kontroller fargen selv.");
            ui.label("Stopp avbryter videre sending. Siste eller delvis sendt farge kan bli stående.");
            ui.add_space(9.);
            ui.horizontal(|ui|{let cancel=ui.button("Avbryt").clicked();let apply=ui.add(Button::new(RichText::new("Bekreft bruk").color(ON_ACCENT)).fill(ACCENT)).clicked();(cancel,apply)}).inner
        });
        if modal.inner.0||modal.should_close(){self.native_pending=None;}else if modal.inner.1{self.native_pending=None;self.native_notice=c.apply(p.rgb,p.level,true).err().map(|e|format!("Bruk kunne ikke starte: {e}"));}
    }
    #[cfg(not(feature="native-engine"))]
    fn native_apply_modal(&mut self,_:&Context){}
    fn native_devices(&mut self,ui:&mut Ui,r:Rect){
        let setup=rect(r.left(),r.top(),r.width(),112.);panel(ui.painter(),setup);
        text(ui.painter(),setup.left()+18.,setup.top()+13.,"RustRGB Native",19.,TEXT);
        text(ui.painter(),setup.left()+18.,setup.top()+42.,"Egen motor - ingen OpenRGB brukt i denne demoen.",12.5,MUTED);
        text(ui.painter(),setup.left()+18.,setup.top()+72.,"Modellprofiler er illustrerende. Fysisk kontroll er ikke verifisert.",12.,QUIET);
        let badge=rect(setup.right()-143.,setup.top()+15.,125.,30.);fill(ui.painter(),badge,7,SOFT);stroke(ui.painter(),badge,7,BORDER);centered(ui.painter(),badge,"KUN DEMO",11.5,ACCENT);
        let mut chosen=None;
        #[cfg(feature="native-engine")]
        let inventory=rustrgb::native::native_inventory();
        for i in 1..=3{
            let q=rect(r.left(),setup.bottom()+15.+(i-1)as f32*88.,r.width(),78.);panel(ui.painter(),q);
            let ic=rect(q.left()+13.,q.top()+16.,43.,43.);fill(ui.painter(),ic,8,SOFT);icon(ui.painter(),ic.center(),DEVICES[i].2,ACCENT,22.);
            text(ui.painter(),q.left()+68.,q.top()+12.,DEVICES[i].0,15.,TEXT);
            text(ui.painter(),q.left()+68.,q.top()+35.,DEVICES[i].1,12.,MUTED);
            #[cfg(feature="native-engine")]
            let status=if inventory[i-1].physical_verified{"Protokoll verifisert".to_owned()}else{format!("Modellprofil: {} logiske LED - ikke verifisert",inventory[i-1].leds)};
            #[cfg(not(feature="native-engine"))]
            let status="Native-motor ikke inkludert";
            let clip=ui.painter().with_clip_rect(rect(q.left()+68.,q.top()+55.,q.width()-198.,17.));text(&clip,q.left()+68.,q.top()+55.,status,11.5,QUIET);
            if button(ui,rect(q.right()-115.,q.center().y-16.,102.,32.),("native-demo-target",i),"Se demo",None,false,true){chosen=Some(i);}
        }
        if let Some(i)=chosen{self.choose_target(i);self.tab=Tab::Lighting;}
    }
    fn device_view(&mut self,ui:&mut Ui,r:Rect){
        if self.native_live{self.native_live_devices(ui,r);return;}if self.native_preview{self.native_devices(ui,r);return;}
        if self.live.is_some(){self.live_devices(ui,r);return;}
        let p=ui.painter();text(p,r.left(),r.top(),"Velg mål for et lokalt utkast.",14.,MUTED);
        for i in 1..=3{
            let q=rect(r.left(),r.top()+39.+(i-1)as f32*113.,r.width(),98.);panel(ui.painter(),q);
            let ic=rect(q.left()+18.,q.top()+20.,51.,51.);fill(ui.painter(),ic,11,SOFT);icon(ui.painter(),ic.center(),DEVICES[i].2,ACCENT,26.);
            text(ui.painter(),q.left()+86.,q.top()+16.,DEVICES[i].0,19.,TEXT);
            text(ui.painter(),q.left()+86.,q.top()+42.,DEVICES[i].1,12.5,MUTED);
            text(ui.painter(),q.left()+86.,q.top()+64.,if i==3{"Kun fast farge · visuell demo"}else{"USB · visuell demo"},11.5,QUIET);
            let b=rect(q.right()-125.,q.center().y-18.,109.,36.);
            if button(ui,b,("edit-target",i),"Rediger",Some(Icon::Chevron),false,true){self.choose_target(i);self.tab=Tab::Lighting;}
        }
        let q=rect(r.left(),r.bottom()-50.,r.width(),50.);fill(ui.painter(),q,8,SOFT);
        icon(ui.painter(),pos2(q.left()+22.,q.center().y),Icon::Shield,MUTED,18.);
        text(ui.painter(),q.left()+40.,q.top()+16.,"Modellnavn fra prosjektet. Ingen live-status eller maskinvaretilkobling.",12.,MUTED);
    }
    fn profile_view(&mut self,ui:&mut Ui,r:Rect){
        let is_live=self.live.is_some();
        text(ui.painter(),r.left(),r.top(),if is_live{"Profiler er utkast. Bruk krever egen bekreftelse."}else{"Profiler lagres kun i minnet mens demoen kjører."},13.5,MUTED);
        if is_live{
            let enabled=self.live.as_ref().is_some_and(|l|l.idle());
            if button(ui,rect(r.right()-106.,r.top()-5.,106.,29.),"load-saved","Åpne lagrede",None,false,enabled){
                match rustrgb::load_profiles(){
                    Ok(list)=>{self.profiles.truncate(4);for(name,p)in list{self.profiles.push(Profile{name,draft:Draft::from_core(p),target:Some(ui_target(p.target))});}self.profile=0;self.profile_page=0;self.status="Lagrede profiler åpnet. Ingen lys sendt.".into();},
                    Err(e)=>self.status=e.to_string(),
                }
            }
        }
        let cols=2;let w=(r.width()-14.)/2.;let start=self.profile_page*6;
        for i in start..(start+6).min(self.profiles.len()){
            let j=i-start;let q=rect(r.left()+(j%cols)as f32*(w+14.),r.top()+38.+(j/cols)as f32*75.,w,64.);
            panel(ui.painter(),q);let a=response(ui,q,("profile-card",i),&self.profiles[i].name,self.profile==i,true);
            fill(ui.painter(),rect(q.left()+10.,q.top()+10.,43.,44.),7,self.profiles[i].draft.color());
            let p=ui.painter().with_clip_rect(rect(q.left()+65.,q.top()+8.,q.width()-74.,26.));text(&p,q.left()+65.,q.top()+12.,&self.profiles[i].name,15.,TEXT);
            text(ui.painter(),q.left()+65.,q.top()+37.,format!("#{}",hex(self.profiles[i].draft.color())),11.5,QUIET);
            if self.profile==i||a.hovered(){stroke(ui.painter(),q,10,ACCENT);}
            if pressed(ui,&a){self.load_profile(i);self.tab=Tab::Lighting;}
        }
        let pages=self.profiles.len().div_ceil(6).max(1);let y=r.bottom()-125.;
        if pages>1{
            if button(ui,rect(r.left(),y-33.,65.,26.),"prev","Forrige",None,false,self.profile_page>0){self.profile_page-=1;}
            text(ui.painter(),r.left()+76.,y-27.,format!("Side {} / {pages}",self.profile_page+1),11.5,MUTED);
            if button(ui,rect(r.right()-65.,y-33.,65.,26.),"next","Neste",None,false,self.profile_page+1<pages){self.profile_page+=1;}
        }
        let q=rect(r.left(),r.bottom()-105.,r.width(),105.);panel(ui.painter(),q);
        text(ui.painter(),q.left()+17.,q.top()+13.,"Nytt profilutkast",16.,TEXT);text(ui.painter(),q.left()+17.,q.top()+36.,if is_live{"Lagrer et nytt navn lokalt, uten lyskommando."}else{"Lagrer bare i demominnet."},12.,MUTED);
        let f=rect(q.left()+17.,q.top()+61.,q.width()-151.,31.);fill(ui.painter(),f,6,SOFT);stroke(ui.painter(),f,6,BORDER);
        ui.put(f.shrink2(vec2(8.,4.)),TextEdit::singleline(&mut self.profile_name).text_color(TEXT).frame(false).hint_text("Navn på profil").char_limit(32));
        let enabled=!self.profile_name.trim().is_empty()&&(!matches!(self.draft.effect,Effect::Ambience|Effect::Album)||screen_supported(self.target))&&if is_live{self.live.as_ref().is_some_and(|l|l.idle())}else{self.profiles.len()<32};
        if button(ui,rect(q.right()-122.,q.top()+61.,105.,31.),"save-profile","Lagre ny",Some(Icon::Plus),true,enabled){
            let name=self.profile_name.trim().to_owned();
            if is_live{
                let result=(||->std::io::Result<()>{
                    let name=rustrgb::profile_name(&name)?;let mut existing=rustrgb::load_profiles()?;
                    if rustrgb::profile_index(&existing,&name).is_some(){return Err(std::io::Error::other("Navnet finnes. Velg et nytt navn; ingen overskriving."));}
                    if existing.len()>=rustrgb::PROFILE_LIMIT{return Err(std::io::Error::other("Maks antall lagrede profiler."));}
                    let p=self.draft.core(self.target).validate()?;existing.push((name,p));rustrgb::save_profiles(&existing)?;
                    self.profiles.truncate(4);for(name,p)in existing{self.profiles.push(Profile{name,draft:Draft::from_core(p),target:Some(ui_target(p.target))});}
                    self.profile=self.profiles.len()-1;self.profile_page=self.profile/6;self.profile_name.clear();Ok(())
                })();
                self.status=result.map_or_else(|e|e.to_string(),|_|"Ny profil lagret lokalt · ingen lys sendt".into());
                if let Some(l)=self.live.as_mut(){l.feedback=self.status.clone();}
            }else{
                self.profiles.push(Profile{name:name.clone(),draft:self.draft,target:Some(self.target)});self.profile=self.profiles.len()-1;self.profile_page=self.profile/6;self.profile_name.clear();self.status=format!("«{name}» lagret i demominnet");
            }
        }
    }
    fn preset_modal(&mut self,ctx:&Context){
        if !self.preset_open{return;}
        let mut choice=None;let mut choose_screen=false;let mut choose_album=false;
        let can_animate=self.supports_animation();
        let modal=Modal::new(Id::new("preset-picker")).show(ctx,|ui|{
            ui.set_width(330.);ui.heading("Forhåndsinnstillinger");ui.label("Velg fargeutkast. Ingen enheter styres.");
            ui.add_space(8.);
            ScrollArea::vertical().max_height(340.).show(ui,|ui|{
                ui.label(RichText::new("AMBIENCE").size(11.).color(QUIET));
                let supported=!self.native_live&&screen_supported(self.target);
                let (r,_)=ui.allocate_exact_size(vec2(310.,39.),Sense::hover());
                let a=response(ui,r,"screen-ambience-preset","Screen Ambience",self.draft.effect==Effect::Ambience,supported);
                if a.hovered()&&supported{fill(ui.painter(),r,6,SOFT);}
                icon(ui.painter(),pos2(r.left()+15.,r.center().y),Icon::Sun,if supported{ACCENT}else{QUIET},17.);
                text(ui.painter(),r.left()+33.,r.top()+3.,"Screen Ambience",13.,if supported{TEXT}else{QUIET});
                text(ui.painter(),r.left()+33.,r.top()+20.,if supported{"En farge eller romlig LED-kart"}else if self.native_live{"Ikke støttet i native Govee"}else{"Kun MSI / HyperX / Begge USB"},11.,QUIET);
                if supported&&pressed(ui,&a){choose_screen=true;}
                let (r,_)=ui.allocate_exact_size(vec2(310.,39.),Sense::hover());
                let a=response(ui,r,"album-ambience-preset","Album Ambience",self.draft.effect==Effect::Album,supported);
                if a.hovered()&&supported{fill(ui.painter(),r,6,SOFT);}
                ui.painter().circle_filled(pos2(r.left()+15.,r.center().y),8.,Color32::from_rgb(192,121,188));
                text(ui.painter(),r.left()+33.,r.top()+3.,"Album Ambience",13.,if supported{TEXT}else{QUIET});
                text(ui.painter(),r.left()+33.,r.top()+20.,if supported{"Spotify - lokal coverpalett"}else if self.native_live{"Ikke støttet i native Govee"}else{"Kun MSI / HyperX / Begge USB"},11.,QUIET);
                if supported&&pressed(ui,&a){choose_album=true;}
                ui.separator();ui.label(RichText::new("FARGER OG EFFEKTER").size(11.).color(QUIET));
                for (i,(name,color,_,effect,_)) in rustrgb::BUILTIN.iter().enumerate(){if *effect>=4{continue;}
                    let enabled=(*effect==0||can_animate)&&(!self.native_live||self.target==3);
                    let (r,_)=ui.allocate_exact_size(vec2(310.,32.),Sense::hover());
                    let a=response(ui,r,("preset-option",i),name,false,enabled);
                    if a.hovered()&&enabled{fill(ui.painter(),r,6,SOFT);}
                    ui.painter().circle_filled(pos2(r.left()+15.,r.center().y),8.,Color32::from_rgb(color[0],color[1],color[2]));
                    text(ui.painter(),r.left()+34.,r.top()+7.,name,13.,if enabled{TEXT}else{QUIET});
                    if *effect!=0{text(ui.painter(),r.right()-76.,r.top()+8.,"USB-effekt",10.5,QUIET);}
                    if enabled&&pressed(ui,&a){choice=Some(i);}
                }
            });ui.add_space(8.);if ui.button("Lukk").clicked(){self.preset_open=false;}
        });
        if modal.should_close(){self.preset_open=false;}
        if choose_screen{self.select_screen_ambience();}if choose_album{self.select_album_ambience();}
        if let Some(i)=choice{match rustrgb::builtin_profile(i,core_target(self.target)){Ok(p)=>{self.draft=Draft::from_core(p);self.edit();self.active=false;self.status="Preset valgt · ingen lys sendt".into();},Err(e)=>self.status=e.to_string()}self.preset_open=false;}
    }
    fn settings_view(&mut self,ui:&mut Ui,r:Rect){
        let q=rect(r.left(),r.top(),r.width(),146.);panel(ui.painter(),q);
        text(ui.painter(),q.left()+20.,q.top()+15.,"Tilgjengelighet",19.,TEXT);
        text(ui.painter(),q.left()+20.,q.top()+52.,"Redusert bevegelse",14.5,TEXT);
        text(ui.painter(),q.left()+20.,q.top()+77.,"Viser statisk farge også når effekten er aktiv.",12.,MUTED);
        let t=rect(q.right()-72.,q.top()+47.,47.,27.);
        let a=response(ui,t,"reduced-motion","Redusert bevegelse",self.reduced_motion,true);
        fill(ui.painter(),t,13,if self.reduced_motion{ACCENT}else{SOFT});stroke(ui.painter(),t,13,BORDER);
        ui.painter().circle_filled(pos2(if self.reduced_motion{t.right()-14.}else{t.left()+14.},t.center().y),10.,TEXT);
        if pressed(ui,&a){self.reduced_motion=!self.reduced_motion;self.status="Tilgjengelighetsvalg oppdatert i demoen".into();}
        let b=rect(r.left(),q.bottom()+14.,r.width(),170.);panel(ui.painter(),b);
        text(ui.painter(),b.left()+20.,b.top()+17.,"Om RustRGB Studio",19.,TEXT);
        text(ui.painter(),b.left()+20.,b.top()+53.,"Native Rust · egui · Glow",13.5,MUTED);
        text(ui.painter(),b.left()+20.,b.top()+81.,if self.live.is_some(){"Ingen Electron eller WebView. Bruk krever bekreftelse og ny kontroll."}else if self.native_live{"Lokal Govee-kontroll. Ingen OpenRGB, HID, skjerm- eller medielesing."}else if self.native_preview{"Ingen ekstern RGB-motor, nettverk eller maskinvaretilgang i native-demo."}else{"Ingen Electron, WebView, backend, filprofil eller maskinvaretilgang."},12.5,MUTED);
        text(ui.painter(),b.left()+20.,b.top()+110.,if self.live.is_some(){"Kildekode: MIT. Ekstern OpenRGB må startes manuelt."}else if self.native_live{"Bare godkjent skrivebordslampe. Lukk andre RGB-kontrollere manuelt."}else if self.native_preview{"Fysiske enheter forblir låst frem til verifisert driver og eksplisitt Bruk."}else{"Kildekode: MIT. Dette er en interaktiv designprototype."},12.5,QUIET);
    }
    fn footer(&mut self,ui:&mut Ui,r:Rect){if self.native_live{self.native_footer(ui,r);return;}
        fill(ui.painter(),r,0,Color32::from_rgb(25,34,43));line(ui.painter(),r.left_top(),r.right_top(),BORDER);
        line(ui.painter(),pos2(r.left()+10.,r.top()+2.),pos2(r.right()-10.,r.top()+2.),Color32::from_rgb(49,64,79));
        let x=r.left()+22.;let y=r.top()+8.;
        let swatch=rect(x,y+1.,29.,29.);
        if let Some(colors)=self.live.as_ref().filter(|l|l.snapshot.album_ambience_active).and_then(|l|l.snapshot.album_palette){ for (i,c) in colors.into_iter().enumerate(){fill(ui.painter(),rect(swatch.left()+i as f32*10.,swatch.top(),9.,29.),3,Color32::from_rgb(c[0],c[1],c[2]));} }else if self.live.as_ref().is_some_and(|l|l.snapshot.spatial_active){
            fill(ui.painter(),swatch,7,SOFT);stroke(ui.painter(),swatch,7,BORDER);icon(ui.painter(),swatch.center(),Icon::Grid,ACCENT,18.);
        }else{
            let c=self.live.as_ref().filter(|l|l.snapshot.screen_ambience_active).and_then(|l|l.snapshot.screen_ambience_last_rgb).map_or_else(||self.preview_color(),|[r,g,b]|Color32::from_rgb(r,g,b));
            fill(ui.painter(),swatch,7,c);stroke(ui.painter(),swatch,7,Color32::from_white_alpha(70));
        }
        let p=self.draft.core(self.target);
        let album=self.draft.effect==Effect::Album;let spatial=album||(self.draft.effect==Effect::Ambience&&self.layout.spatial);
        let plan=self.live.as_ref().and_then(|l|if album{self.album_layout.plan(p.target,&l.snapshot)}else if spatial{self.layout.plan(p.target,&l.snapshot)}else{None});
        let (label,status,stop_enabled,apply_enabled,apply_label)=if let Some(l)=&self.live{
            let apply=if album{plan.as_ref().is_some_and(|p2|l.can_apply_album(p,p2))}else if spatial{plan.as_ref().is_some_and(|p2|l.can_apply_spatial(p,p2))}else{l.can_apply(p)};
            let label=if l.closing{"Avslutter trygt"}else if l.snapshot.busy{"Arbeider..."}else if l.snapshot.album_ambience_active{if l.snapshot.album_waiting{"Venter pa nytt cover - lysutgang pauset"}else if l.snapshot.album_palette.is_some(){"Albumpalett aktiv - Stopp avslutter"}else{"Venter pa albumpalett - Stopp avslutter"}}else if l.snapshot.screen_waiting_black{"Venter på skjermbilde - lysutgang pauset"}else if l.snapshot.spatial_active{"Romlig skjermlesing aktiv - Stopp avslutter"}else if l.snapshot.screen_ambience_active&&l.snapshot.screen_ambience_target!=Some(core_target(self.target)){"Skjermlesing aktiv – annet mål"}else if l.snapshot.screen_ambience_active{if l.snapshot.screen_ambience_last_rgb.is_some(){"Skjermlesing aktiv - Stopp avslutter"}else{"Skjermlesing startet - venter på første farge"}}else if l.snapshot.active{"Effekt sendes – utkast vises"}else if l.snapshot.last_error.is_some(){"Stoppet - se feilmelding"}else if !l.available(){"Ikke tilgjengelig"}else if !l.snapshot.attached&&matches!(p.target,0|1|3|4){"Ikke tilkoblet"}else if apply{"Klar til Bruk"}else{"Bruk er ikke klar"};
            let runtime_feedback=l.snapshot.last_error.as_deref().unwrap_or(&l.feedback);let detail=if l.snapshot.screen_waiting_black{"Venter på nytt bilde (opptil 2 s); ingen nye farger sendes.".to_owned()}else if l.snapshot.album_ambience_active{format!("Spotify lokalt - maks {} Hz - {}",l.snapshot.spatial_rate_cap,l.feedback)}else if l.snapshot.spatial_active{format!("Primærskjerm · maks {} Hz · {}",l.snapshot.spatial_rate_cap,l.snapshot.spatial_sent_fps.map_or("ingen målt sendetakt ennå".into(),|n|format!("sendt ca. {n:.1} FPS")))}else if l.snapshot.screen_ambience_active{format!("{} oppdateringer sendt - {}",l.snapshot.screen_frames_sent,runtime_feedback)}else if !apply&&!l.snapshot.active{let reason=if spatial&&plan.is_none(){Some("Velg LED-kart og bekreft kartet for hvert USB-mal.".to_owned())}else{l.apply_block_reason(p,plan.as_ref())};match reason{Some(reason) if reason!=runtime_feedback=>format!("{} | {}",runtime_feedback,reason),_=>runtime_feedback.to_owned()}}else{runtime_feedback.to_owned()};
            (label,detail,l.available()&&!l.closing&&(l.snapshot.active||l.snapshot.busy||l.snapshot.screen_ambience_active||l.snapshot.spatial_active||l.snapshot.album_ambience_active),apply,"Bruk")
        }else{(if self.native_preview&&self.active{"Native-demo aktiv - ingen lys sendt"}else if self.native_preview{"Native-demo - maskinvare låst"}else if self.active&&matches!(self.draft.effect,Effect::Ambience|Effect::Album){"Eksempelfarger aktiv"}else if self.active{"Visuell demo aktiv"}else{"Utkast"},self.status.clone(),self.active,!matches!(self.draft.effect,Effect::Ambience|Effect::Album)||screen_supported(self.target),"Forhåndsvis")};
        text(ui.painter(),x+41.,y,label,12.5,TEXT);
        let sr=rect(x+41.,y+17.,r.width()-290.,18.);
        let clip=ui.painter().with_clip_rect(sr);text(&clip,sr.left(),sr.top(),&status,12.,QUIET);
        ui.interact(sr,ui.id().with("full-status"),Sense::hover()).on_hover_text(status);
        let stop=rect(r.right()-218.,r.top()+9.,80.,32.);let apply=rect(r.right()-130.,r.top()+9.,110.,32.);
        let a=button(ui,stop,"stop","Stopp",Some(Icon::Stop),false,stop_enabled);
        let needs_setup=self.live.as_ref().is_some_and(|l|l.available()&&!l.snapshot.busy&&!l.closing&&!apply_enabled&&(!l.snapshot.attached&&matches!(p.target,0|1|3|4)||l.snapshot.last_scan.is_none()||!l.snapshot.target_capabilities(p.target).0));let b=button(ui,apply,"apply",if needs_setup{"Enheter"}else{apply_label},Some(if needs_setup{Icon::Grid}else{Icon::Play}),true,apply_enabled||needs_setup);
        if a{if let Some(l)=self.live.as_mut(){l.stop();}else{self.active=false;self.status="Visuell demo stoppet".into();}}
        if b&&needs_setup{self.tab=Tab::Devices;}else if b{
            if let Some(l)=self.live.as_mut(){if album{if let Some(plan)=plan{l.ask_album_apply(p,plan);}}else if spatial{if let Some(plan)=plan{l.ask_spatial_apply(p,plan);}}else{l.ask_apply(p);}}
            else{self.active=true;self.started=Instant::now();self.status=if self.draft.effect==Effect::Album{"Syntetisk albumpalett - ingen medielesing".into()}else if self.draft.effect==Effect::Ambience{"Eksempelfarger – ingen skjermlesing".into()}else{"Kun skjermvisning – ingen enhetskommando".into()};}
        }
    }
    fn apply_modal(&mut self,ctx:&Context){
        let Some(l)=self.live.as_mut()else{return;};let Some(p)=l.pending else{return;};
        let spatial=l.pending_spatial.clone();
        let valid=spatial.as_ref().map_or_else(||l.can_apply(p),|plan|if p.effect==5{l.can_apply_album(p,plan)}else{l.can_apply_spatial(p,plan)});
        if l.closing||!valid{l.pending=None;l.pending_spatial=None;return;}
        let mut ok=false;let mut cancel=false;
        let modal=Modal::new(Id::new("confirm-live-apply")).show(ctx,|ui|{
            ui.set_width(390.);ui.heading("Bruke fysisk belysning?");
            ui.label(format!("Mål: {} · Intensitet {}%",DEVICES[ui_target(p.target)].0,p.level));
            if p.effect==5{
                ui.label(RichText::new("Bruk leser coverfargene fra Spotify som spiller lokalt i Windows.").strong());
                ui.label("Kun fargene brukes. Ingen coverbilder lagres eller vises; ingen lyd, tekst, konto eller nettverkskall.");
                ui.label("Stopp avslutter lesing og sending. Pause, manglende cover, sesjonsfeil eller skjermlas stanser effekten uten automatisk gjenopptak.");
                ui.label("Nytt cover i samme aktive Spotify-sesjon kan gi en rolig overgang pa 4 s. Lysutgang pauses mens vi venter. Endret avspillingsstatus kan kreve ny bekreftelse.");ui.label("Rolig fargedrift 45 s. Intensitet maks 70 prosent.");
                if let Some(plan)=&spatial{
                    ui.label(format!("Sikker sendetakt: maks {} FPS",l.snapshot.spatial_rate_cap));
                    for device in &plan.devices{
                        ui.label(format!("{} - {} bekreftede LED-posisjoner",if device.slot==0{"MSI"}else{"HyperX"},device.positions.len()));
                    }
                    ui.label("Utkastet fryses ved bekreftelse. Fysiske farger og LED-rekkefolge skal verifiseres.");
                }
            }else if p.effect==4{
                ui.label(RichText::new("Bruk starter lokal skjermlesing av primærskjermen.").strong());
                ui.label("Ingen bilder lagres eller sendes. Stopp stanser skjermlesing og videre sending."); ui.label("Hvis spill i fullskjerm blir svart, bruk kantløs/vindusmodus på primærskjermen og bekreft Bruk igjen. Skjermbytte kan kreve nytt søk.");
                if let Some(plan)=&spatial{
                    ui.label(format!("Romlig Screen Ambience · ønsket {} FPS · sikker grense {} FPS",plan.fps,l.snapshot.spatial_rate_cap));
                    for device in &plan.devices{
                        ui.label(format!("{} · {} bekreftede LED-posisjoner",if device.slot==0{"MSI"}else{"HyperX"},device.positions.len()));
                    }
                    ui.label("Fysiske farger og LED-rekkefølge må verifiseres. Utkastet fryses ved bekreftelse.");
                }else{
                    ui.label("Én farge på valgte USB-enheter, maks 5 Hz.");
                }
            }else{
                ui.label(format!("Farge #{} · {}",rustrgb::hex(p.rgb),rustrgb::EFFECT_NAMES.get(p.effect).copied().unwrap_or("Ukjent")));
                if p.effect!=0{ui.label(format!("Hastighet {:.2}x",p.speed as f32/100.));}
            }
            ui.add_space(9.);
            ui.label("Bekreft at SignalRGB og alle andre lysprogrammer er lukket. Bare godkjente enheter kan motta kommandoer.");
            ui.label("Fargen må verifiseres fysisk. Stopp stanser videre sending, ikke strømmen.");
            ui.add_space(12.);
            ui.horizontal(|ui|{cancel=ui.button("Avbryt").clicked();ok=ui.add(Button::new(RichText::new("Bekreft bruk").color(ON_ACCENT)).fill(ACCENT)).clicked();});
        });
        if cancel||modal.should_close(){l.pending=None;l.pending_spatial=None;}else if ok{l.confirm_apply();}
    }

}
impl eframe::App for Studio {
    fn update(&mut self,ctx:&Context,_:&mut eframe::Frame){
        #[cfg(feature="native-engine")]
        if let Some(c)=&self.native_controller{
            let sn=c.snapshot();if ctx.input(|i|i.viewport().close_requested())&&!self.native_closing{ctx.send_viewport_cmd(ViewportCommand::CancelClose);self.native_closing=true;self.native_pending=None;c.stop();}
            if self.native_closing&&!sn.busy{ctx.send_viewport_cmd(ViewportCommand::Close);}
            if sn.busy||self.native_closing{ctx.request_repaint_after(std::time::Duration::from_millis(100));}else{ctx.request_repaint_after(std::time::Duration::from_secs(1));}
        }
        if let Some(l)=self.live.as_mut(){
            l.poll();if !l.available(){ctx.send_viewport_cmd(ViewportCommand::Title(if l.already_running{"RustRGB Studio - Ekstra vindu".into()}else{"RustRGB Studio - Ikke tilgjengelig".into()}));}
            if ctx.input(|i|i.viewport().close_requested())&&!l.close_ready{ctx.send_viewport_cmd(ViewportCommand::CancelClose);l.begin_close();}
            if l.closing&&l.close_ready{ctx.send_viewport_cmd(ViewportCommand::Close);}
            if l.snapshot.busy||l.snapshot.active||l.snapshot.screen_ambience_active||l.closing{ctx.request_repaint_after(std::time::Duration::from_millis(100));}
            else if l.snapshot.attached||l.snapshot.last_scan.is_some(){ctx.request_repaint_after(std::time::Duration::from_secs(1));}
        }
        CentralPanel::default().frame(Frame::new().fill(SHELL)).show(ctx,|ui|{
            let a=ui.max_rect();let top=rect(a.left(),a.top(),a.width(),48.);self.top_nav(ui,top);let nav_w=if a.width()<980.{194.}else{208.};
            let nav=rect(a.left(),top.bottom(),nav_w,a.bottom()-top.bottom());self.sidebar(ui,nav);
            let main=rect(nav.right(),top.bottom(),a.right()-nav.right(),a.bottom()-top.bottom());
            let content=rect(main.left()+30.,main.top()+22.,main.width()-60.,main.height()-44.);
            let hw=content.width().min(775.);let header=rect(content.center().x-hw/2.,content.top(),hw,77.);
            self.header(ui,header);
            let foot=rect(main.left(),main.bottom()-52.,main.width(),52.);
            let body=rect(content.left(),header.bottom()+7.,content.width(),foot.top()-header.bottom()-22.);
            match self.tab{Tab::Lighting=>self.lighting(ui,body),Tab::Devices=>self.device_view(ui,body),Tab::Profiles=>self.profile_view(ui,body),Tab::Settings=>self.settings_view(ui,body)}
            self.footer(ui,foot);self.profile_dropdown(ui,header);
        });
        if self.live.as_ref().is_some_and(|l|l.already_running){let dialog=Modal::new(Id::new("duplicate-studio")).show(ctx,|ui|{ui.set_width(330.);ui.heading("RustRGB er allerede åpent");ui.label("Bruk vinduet som allerede styrer enhetene. Dette ekstra vinduet har ingen tilkobling og vil lukkes.");ui.add_space(8.);ui.button("Lukk dette vinduet").clicked()});if dialog.inner||dialog.should_close(){ctx.send_viewport_cmd(ViewportCommand::Close);}} self.preset_modal(ctx);if self.draft.effect==Effect::Album{self.album_layout.mapping_modal(ctx,self.live.as_ref().map(|l|&l.snapshot));}else{self.layout.mapping_modal(ctx,self.live.as_ref().map(|l|&l.snapshot));}self.apply_modal(ctx);if self.native_live{self.native_apply_modal(ctx);}
        if self.live.is_none()&&!self.native_live&&self.active&&!self.reduced_motion&&self.draft.effect!=Effect::Solid{ctx.request_repaint_after(std::time::Duration::from_millis(50));}
        // Explicit QA option captures only this application's own rendered framebuffer.
        // Default mode has no filesystem writes; no desktop or other window is captured.
        if let Some(frame)=self.capture_frame {
            if frame<4 { self.capture_frame=Some(frame+1);ctx.request_repaint_after(std::time::Duration::from_millis(120)); }
            else if frame==4 {self.capture_frame=Some(5);ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));ctx.request_repaint();}
            else {
                let screenshot=ctx.input(|i|i.events.iter().find_map(|e|if let Event::Screenshot{image,..}=e{Some(image.clone())}else{None}));
                if let Some(im)=screenshot {
                    use ::image::ImageEncoder;
                    let pixels:Vec<u8>=im.pixels.iter().flat_map(|p|p.to_array()).collect();
                    let result=std::fs::OpenOptions::new().write(true).create_new(true).open(self.capture_name).map_err(|e|e.to_string()).and_then(|f|::image::codecs::png::PngEncoder::new(f).write_image(&pixels,im.size[0] as u32,im.size[1] as u32,::image::ExtendedColorType::Rgba8).map_err(|e|e.to_string()));
                    self.capture_frame=None;if result.is_err(){self.status="Kunne ikke lagre QA-skjermbilde".into();}
                    if matches!(self.capture_name,"RustRGB-Studio-spatial-preview.png"|"RustRGB-Studio-album-preview.png"){ctx.send_viewport_cmd(ViewportCommand::Close);}
                }
            }
        }
    }
}
fn native_demo_requested(args:&[String])->bool{args.iter().any(|a|a=="--native-preview")}
fn native_live_requested(args:&[String])->bool{args.iter().any(|a|a=="--native-live")&&!args.iter().any(|a|matches!(a.as_str(),"--native-preview"|"--ambience-preview"|"--album-preview"|"--capture-preview"|"--capture-preview-final"|"--capture-ambience-preview"|"--capture-album-preview"))}
fn real_live_requested(args:&[String])->bool{args.iter().any(|a|a=="--live")&&!args.iter().any(|a|matches!(a.as_str(),"--native-live"|"--native-preview"|"--ambience-preview"|"--album-preview"|"--capture-preview"|"--capture-preview-final"|"--capture-ambience-preview"|"--capture-album-preview"))}
fn main()->eframe::Result<()>{
    let args:Vec<String>=std::env::args().collect();let compact=args.iter().any(|a|a=="--compact");let final_capture=args.iter().any(|a|a=="--capture-preview-final");let capture=final_capture||args.iter().any(|a|a=="--capture-preview"||a=="--capture-ambience-preview"||a=="--capture-album-preview");let ambience_preview=args.iter().any(|a|a=="--ambience-preview"||a=="--capture-ambience-preview");let album_preview=args.iter().any(|a|a=="--album-preview"||a=="--capture-album-preview");let native_preview=native_demo_requested(&args);let native_live=native_live_requested(&args);let live_requested=real_live_requested(&args);
    let opts=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_title(if live_requested{"RustRGB Studio - LIVE"}else if native_live{"RustRGB Studio - Native Govee"}else if native_preview{"RustRGB Studio - Native Engine Demo"}else{"RustRGB Studio - UI Preview"}).with_inner_size(if compact{[900.,680.]}else{[1120.,720.]}).with_min_inner_size([900.,680.]),renderer:eframe::Renderer::Glow,vsync:true,multisampling:0,depth_buffer:0,stencil_buffer:0,..Default::default()};
    eframe::run_native(if live_requested{"RustRGB Studio - LIVE"}else if native_live{"RustRGB Studio - Native Govee"}else if native_preview{"RustRGB Studio - Native Engine Demo"}else{"RustRGB Studio - UI Preview"},opts,Box::new(move |cc|{
        let mut style=(*cc.egui_ctx.style()).clone();style.visuals=Visuals::dark();style.visuals.panel_fill=SHELL;style.visuals.window_fill=SURFACE;style.visuals.override_text_color=Some(TEXT);style.visuals.extreme_bg_color=SOFT;style.visuals.selection.bg_fill=Color32::from_rgb(63,94,119);
        style.text_styles.insert(TextStyle::Body,FontId::proportional(14.));
        cc.egui_ctx.set_style(style);
        let mut fonts=FontDefinitions::default();
        fonts.font_data.insert("StudioRegular".into(),FontData::from_static(include_bytes!("../assets/Studio-Regular.ttf")).into());
        fonts.font_data.insert("StudioSemibold".into(),FontData::from_static(include_bytes!("../assets/Studio-Semibold.ttf")).into());
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0,"StudioRegular".into());
        fonts.families.insert(FontFamily::Name("StudioSemibold".into()),vec!["StudioSemibold".into(),"StudioRegular".into()]);
        cc.egui_ctx.set_fonts(fonts);
        let mut studio=Studio::default();if native_live{studio.native_live=true;studio.tab=Tab::Devices;studio.choose_target(3);studio.draft.effect=Effect::Solid;studio.status="Velg Søk etter Govee. Ingen lys endres.".into();#[cfg(not(feature="native-engine"))] {studio.status="Native-motor er ikke inkludert i denne versjonen.".into();}#[cfg(feature="native-engine")] match NativeGoveeController::new(){Ok(c)=>studio.native_controller=Some(c),Err(e)=>studio.status=format!("Native Govee utilgjengelig: {e}. Lukk andre RustRGB-vinduer manuelt.")}}if native_preview{studio.native_preview=true;studio.tab=Tab::Devices;studio.draft.effect=Effect::Solid;studio.status="Native-demo: fysisk kontroll krever validering.".into();}if live_requested{studio.tab=Tab::Devices;studio.draft.effect=Effect::Solid;studio.live=Some(Live::new());}if album_preview{studio.choose_target(4);studio.select_album_ambience();}else if ambience_preview{studio.choose_target(4);studio.select_screen_ambience();}if capture{studio.capture_frame=Some(0);studio.capture_name=if album_preview{"RustRGB-Studio-album-preview.png"}else if ambience_preview{"RustRGB-Studio-spatial-preview.png"}else if compact{"RustRGB-Studio-compact-preview.png"}else if final_capture{"RustRGB-Studio-final-preview.png"}else{"RustRGB-Studio-actual-preview.png"};}Ok(Box::new(studio))
    }))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn hex_and_hsv_roundtrip(){let c=Color32::from_rgb(126,189,239);assert_eq!(parse_hex("7EBDEF"),Some(c));assert_eq!(parse_hex("#7ebdef"),Some(c));assert_eq!(hex(c),"7EBDEF");assert!(parse_hex("xx1122").is_none());let (h,s,v)=rgb_hsv(c);let b=hsv(h,s,v);assert!((i16::from(c.r())-i16::from(b.r())).abs()<=1);}
    #[test]fn marker_matches_display_rgb(){let color=Color32::from_rgb(148,216,247);let (h,s,v)=rgb_hsv(color);assert!((h-0.5522).abs()<0.003);assert!((s-0.4008).abs()<0.002);assert!((v-0.9686).abs()<0.002);assert_eq!(hsv(h,s,v),color);let r=rect(261.,220.,350.,165.);let p=sv_point(r,s,v);assert!((p.x-401.3).abs()<1.);assert!((p.y-225.2).abs()<1.);let (s2,v2)=point_sv(r,p);assert_eq!(hsv(h,s2,v2),color);for (color,_) in PALETTE {let(h,s,v)=rgb_hsv(color);assert_eq!(hsv(h,s,v),color);}}
    #[test]fn screen_preset_is_pure_draft_and_usb_only(){
        let mut s=Studio::default();assert!(s.live.is_none());s.choose_target(1);assert!(s.select_screen_ambience());assert!(s.draft.effect==Effect::Ambience);assert!(!s.active);
        let p=s.draft.core(s.target);assert_eq!(p.effect,4);assert_eq!(p.target,0);assert_eq!(p.speed,100);assert_eq!(p.level,40);
        assert_ne!(synthetic_screen(0.),synthetic_screen(3.));assert_eq!(synthetic_screen(0.),synthetic_screen(0.));
        s.choose_target(3);assert!(s.draft.effect==Effect::Ambience);assert!(!screen_supported(s.target));assert!(!s.select_screen_ambience());assert!(!s.active);
        s.choose_target(0);assert!(s.draft.effect==Effect::Ambience);assert!(!s.select_screen_ambience());assert!(s.live.is_none());
        s.choose_target(2);assert!(s.select_screen_ambience());assert_eq!(s.draft.core(s.target).target,1);assert!(!s.active);s.choose_target(4);assert!(s.select_screen_ambience());assert_eq!(s.draft.core(s.target).target,4);assert!(s.live.is_none());
    }
    #[test]fn album_is_usb_only_and_draft_only(){
        let mut s=Studio::default();s.choose_target(4);assert!(s.select_album_ambience());assert!(s.draft.effect==Effect::Album);assert!(s.live.is_none());assert!(!s.active);
        let p=s.draft.core(s.target);assert_eq!(p.effect,5);assert_eq!(p.target,4);assert_eq!(p.speed,100);
        s.draft.brightness=1.;assert_eq!(s.draft.core(s.target).level,70);
        s.choose_target(3);assert!(!s.select_album_ambience());assert!(!s.active);
        s.choose_target(0);assert!(!s.select_album_ambience());assert!(s.live.is_none());
    }
    #[test]fn guided_setup_and_uniform_preview_render_without_controller(){
        let mut s=Studio::default();s.live=Some(Live::mock_for_preview());s.tab=Tab::Devices;
        assert!(!s.live.as_ref().unwrap().available());
        let ctx=Context::default();let mut fonts=FontDefinitions::default();let aliases=fonts.families[&FontFamily::Proportional].clone();fonts.families.insert(FontFamily::Name("StudioSemibold".into()),aliases);ctx.set_fonts(fonts);
        let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,900.,680.)),..RawInput::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{
            s.header(ui,rect(225.,70.,648.,77.));s.live_devices(ui,rect(225.,154.,648.,414.));
        });});
        s.choose_target(1);assert!(s.select_screen_ambience());assert!(!s.layout.spatial);
        let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,900.,680.)),..RawInput::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{
            s.ambience_editor(ui,rect(225.,154.,648.,414.));s.footer(ui,rect(194.,628.,706.,52.));
        });});
        assert!(!s.active);assert!(!s.live.as_ref().unwrap().available());
    }
    #[test]fn native_live_only_govee_static_and_preview_overrides(){
        assert!(native_live_requested(&["--native-live".into()]));assert!(!real_live_requested(&["--native-live".into(),"--live".into()]));assert!(!native_live_requested(&["--native-live".into(),"--native-preview".into()]));
        for target in 0..5{assert_eq!(native_static_target(target,Effect::Solid),target==3);assert!(!native_static_target(target,Effect::Album));assert!(!native_static_target(target,Effect::Ambience));assert!(!native_static_target(target,Effect::Rainbow));}
        let mut studio=Studio::default();studio.native_live=true;studio.choose_target(3);assert!(!studio.select_screen_ambience());assert!(!studio.select_album_ambience());assert!(studio.live.is_none());
        #[cfg(feature="native-engine")]
        assert!(studio.native_controller.is_none());
        let ctx=Context::default();let mut fonts=FontDefinitions::default();let aliases=fonts.families[&FontFamily::Proportional].clone();fonts.families.insert(FontFamily::Name("StudioSemibold".into()),aliases);ctx.set_fonts(fonts);let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,900.,680.)),..RawInput::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{studio.native_live_devices(ui,rect(225.,154.,648.,414.));studio.native_footer(ui,rect(194.,628.,706.,52.));});});assert!(studio.live.is_none());
    }
    #[test]fn native_preview_cannot_access_hardware(){
        let contradictory=["--native-preview".to_owned(),"--live".to_owned()];assert!(native_demo_requested(&contradictory));assert!(!real_live_requested(&contradictory));assert!(!real_live_requested(&["--capture-album-preview".into(),"--live".into()]));let mut s=Studio::default();s.native_preview=true;s.tab=Tab::Devices;
        assert!(s.live.is_none());s.choose_target(2);assert!(s.select_screen_ambience());assert!(s.live.is_none());
        #[cfg(feature="native-engine")]
        assert!(rustrgb::native::native_inventory().iter().all(|d|!d.physical_verified));
        let ctx=Context::default();let mut fonts=FontDefinitions::default();let aliases=fonts.families[&FontFamily::Proportional].clone();fonts.families.insert(FontFamily::Name("StudioSemibold".into()),aliases);ctx.set_fonts(fonts);
        let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,900.,680.)),..RawInput::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{s.native_devices(ui,rect(225.,154.,648.,414.));});});assert!(s.live.is_none());
    }
    #[test]fn first_run_screen_uses_uniform_until_calibrated(){assert!(!initial_screen_spatial(true,false));assert!(initial_screen_spatial(true,true));assert!(initial_screen_spatial(false,false));}
    #[test]fn preview_guard(){let mut a=Studio::default();a.choose_target(1);a.draft.effect=Effect::Rainbow;a.choose_target(3);assert!(a.draft.effect==Effect::Solid);a.choose_target(0);assert!(a.draft.effect==Effect::Solid);assert!(!a.active);}
    #[test]fn real_pointer_changes_hsv_and_slider(){
        let ctx=Context::default();let mut sat=0.1;let mut val=0.9;let mut level=0.2;
        let screen=rect(0.,0.,400.,250.);
        let mut frame=|events:Vec<Event>| {let raw=RawInput{screen_rect:Some(screen),events,..RawInput::default()};let _=ctx.run(raw,|ctx|{CentralPanel::default().show(ctx,|ui|{saturation(ui,rect(20.,20.,200.,100.),0.5,&mut sat,&mut val);slider(ui,rect(20.,155.,200.,24.),"Test",&mut level,ACCENT);});});};
        frame(vec![]);let at=pos2(170.,95.);frame(vec![Event::PointerMoved(at),Event::PointerButton{pos:at,button:PointerButton::Primary,pressed:true,modifiers:Modifiers::NONE}]);
        frame(vec![Event::PointerButton{pos:at,button:PointerButton::Primary,pressed:false,modifiers:Modifiers::NONE}]);
        let at=pos2(180.,167.);frame(vec![Event::PointerMoved(at),Event::PointerButton{pos:at,button:PointerButton::Primary,pressed:true,modifiers:Modifiers::NONE}]);
        frame(vec![Event::PointerButton{pos:at,button:PointerButton::Primary,pressed:false,modifiers:Modifiers::NONE}]);
        assert!((sat-0.75).abs()<0.01,"sat {sat}");assert!((val-0.25).abs()<0.01,"val {val}");assert!((level-0.8).abs()<0.01,"level {level}");
    }
    #[test]fn preview_routes_only_drafts(){
        let mut s=Studio::default();assert!(s.live.is_none());assert_eq!(core_target(0),3);assert_eq!(core_target(1),0);assert_eq!(core_target(2),1);assert_eq!(core_target(3),2);assert_eq!(core_target(4),4);
        for i in 0..rustrgb::BUILTIN.len(){let p=rustrgb::builtin_profile(i,0).unwrap();let d=Draft::from_core(p);assert_eq!(d.core(1).rgb,p.rgb);assert_eq!(d.core(1).effect,p.effect);}
        assert_eq!(rustrgb::BUILTIN.len(),22);assert!(rustrgb::builtin_profile(21,2).is_err());assert!(rustrgb::builtin_profile(19,2).is_err());
        s.choose_target(3);assert!(!s.supports_animation());assert!(s.draft.effect==Effect::Solid);
        s.profiles.push(Profile{name:"Mock profile".into(),draft:Draft::new(0.2,0.3,0.4),target:Some(2)});s.load_profile(4);assert_eq!(s.target,2);assert!(s.live.is_none());
    }
    #[test]fn actual_nav_and_mock_profile_clicks(){
        let ctx=Context::default();let mut studio=Studio::default();
        let screen=rect(0.,0.,1120.,720.);
        let run=|studio:&mut Studio,events:Vec<Event>,profile:bool|{let _=ctx.run(RawInput{screen_rect:Some(screen),events,..RawInput::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{if profile{studio.profile_view(ui,rect(230.,100.,710.,480.));}else{studio.top_nav(ui,rect(0.,0.,1120.,48.));}});});};
        let click=|studio:&mut Studio,p:Pos2,profile:bool|{
            run(studio,vec![Event::PointerMoved(p),Event::PointerButton{pos:p,button:PointerButton::Primary,pressed:true,modifiers:Modifiers::NONE}],profile);
            run(studio,vec![Event::PointerButton{pos:p,button:PointerButton::Primary,pressed:false,modifiers:Modifiers::NONE}],profile);
        };
        run(&mut studio,vec![],false);click(&mut studio,pos2(350.,24.),false);assert!(studio.tab==Tab::Devices);
        click(&mut studio,pos2(460.,24.),false);assert!(studio.tab==Tab::Profiles);
        click(&mut studio,pos2(570.,24.),false);assert!(studio.tab==Tab::Settings);
        click(&mut studio,pos2(238.,24.),false);assert!(studio.tab==Tab::Lighting);
        studio.profile_name="Mock saved".into();run(&mut studio,vec![],true);
        click(&mut studio,pos2(890.,551.),true);assert_eq!(studio.profiles.last().unwrap().name,"Mock saved");assert!(studio.live.is_none());
    }
    #[test]fn draft_profile(){let mut a=Studio::default();a.load_profile(2);assert_eq!(a.profile,2);assert_eq!(a.hex,hex(a.draft.color()));assert!(!a.active);}
}


























