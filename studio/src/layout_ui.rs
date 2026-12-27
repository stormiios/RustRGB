// Screen Ambience layout editor. All state is draft-only; no screen or hardware access.
use super::{button, centered, fill, grad_mesh, line, panel, rect, response, pressed, slider, stroke, text, Icon, ACCENT, BORDER, MUTED, QUIET, SOFT, SURFACE, TEXT};
use eframe::egui::*;
use rustrgb::{DeviceTransform, LedPosition, Snapshot, SpatialDevice, SpatialGeometry, SpatialPlan, SPATIAL_SAFE_RATE_CAP};

const NAMES: [&str; 2] = ["MSI", "HyperX"];
fn target_includes(target: usize, slot: usize) -> bool { target == 4 || target == slot }
fn initial(slot: usize) -> DeviceTransform {
    if slot == 0 {
        DeviceTransform { center_x: 0.73, center_y: 0.42, width: 0.37, height: 0.66, rotation_deg: 0. }
    } else {
        DeviceTransform { center_x: 0.46, center_y: 0.84, width: 0.70, height: 0.21, rotation_deg: 0. }
    }
}
fn fit(mut t: DeviceTransform) -> DeviceTransform {
    if ![t.center_x,t.center_y,t.width,t.height,t.rotation_deg].into_iter().all(f32::is_finite){return t;}
    t.width = t.width.clamp(0.05, 1.);
    t.height = t.height.clamp(0.05, 1.);
    t.rotation_deg = t.rotation_deg.clamp(-180., 180.);
    let (s, c) = t.rotation_deg.to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    let (mut ex, mut ey) = ((c*t.width+s*t.height)/2., (s*t.width+c*t.height)/2.);
    let shrink = (0.4999 / ex).min(0.4999 / ey).min(1.);
    t.width *= shrink; t.height *= shrink; ex *= shrink; ey *= shrink;
    t.center_x = t.center_x.clamp(ex+0.00001, 1.-ex-0.00001);
    t.center_y = t.center_y.clamp(ey+0.00001, 1.-ey-0.00001);
    t
}
fn local(t: DeviceTransform, screen: LedPosition) -> LedPosition {
    let (s,c) = t.rotation_deg.to_radians().sin_cos();
    let (x,y) = (screen.x-t.center_x, screen.y-t.center_y);
    LedPosition { x:(c*x+s*y)/t.width+0.5, y:(-s*x+c*y)/t.height+0.5 }
}
fn in_box(p: LedPosition) -> bool {
    p.x.is_finite() && p.y.is_finite() && (0. ..=1.).contains(&p.x) && (0. ..=1.).contains(&p.y)
}
fn screen_to_point(r: Rect, p: LedPosition) -> Pos2 { pos2(r.left()+p.x*r.width(), r.top()+p.y*r.height()) }
fn point_to_screen(r: Rect, p: Pos2) -> LedPosition { LedPosition { x:(p.x-r.left())/r.width(), y:(p.y-r.top())/r.height() } }
fn canvas_corners(r: Rect, t: DeviceTransform) -> Option<[Pos2;4]> {
    let corners = [LedPosition{x:0.,y:0.},LedPosition{x:1.,y:0.},LedPosition{x:1.,y:1.},LedPosition{x:0.,y:1.}];
    let mut out = [r.center();4];
    for (i,corner) in corners.into_iter().enumerate() { out[i]=screen_to_point(r,t.map(corner).ok()?); }
    Some(out)
}
fn synthetic(x: f32, y: f32, phase: f32) -> Color32 {
    // A clearly artificial multi-colour field, not a screenshot or captured display data.
    let shift=(phase*0.23).sin()*0.10;
    let x=(x+shift).clamp(0.,1.); let y=y.clamp(0.,1.);
    let tl=[43.,93.,165.];let tr=[211.,139.,92.];let bl=[80.,171.,157.];let br=[143.,91.,170.];
    let channel=|i:usize| ((tl[i]*(1.-x)+tr[i]*x)*(1.-y)+(bl[i]*(1.-x)+br[i]*x)*y).round() as u8;
    Color32::from_rgb(channel(0),channel(1),channel(2))
}
pub(crate) fn album_color(x:f32,y:f32,phase:f32,palette:Option<[[u8;3];3]>)->Color32 {
    let colors=palette.unwrap_or([[202,119,167],[88,123,200],[62,48,109]]);
    let angle=phase.rem_euclid(45.)/45.*std::f32::consts::TAU;
    let t=(x*0.75+y*0.25+angle.sin()*0.10).clamp(0.,1.)*2.;
    let k=(t.floor() as usize).min(1);let f=t-k as f32;
    let c=[0,1,2].map(|i|(colors[k][i] as f32*(1.-f)+colors[k+1][i] as f32*f).round() as u8);
    Color32::from_rgb(c[0],c[1],c[2])
}
fn draw_field(p:&Painter,r:Rect,phase:f32,album:bool,palette:Option<[[u8;3];3]>) {
    let color=|x,y|if album{album_color(x,y,phase,palette)}else{synthetic(x,y,phase)};
    for iy in 0..6 { for ix in 0..10 {
        let (x,y)=(ix as f32/10.,iy as f32/6.);let (xx,yy)=((ix+1)as f32/10.,(iy+1)as f32/6.);
        let a=screen_to_point(r,LedPosition{x,y});let b=screen_to_point(r,LedPosition{x:xx,y:yy});
        grad_mesh(p,Rect::from_min_max(a,b),[color(x,y),color(xx,y),color(xx,yy),color(x,yy)]);
    }}
}
fn number_field(ui:&mut Ui,r:Rect,widget:DragValue<'_>)->Response {
    // Keep actual egui keyboard/text editing while matching the Studio dark material.
    let before=ui.style().clone();
    {
        let visuals=ui.visuals_mut();
        visuals.extreme_bg_color=Color32::from_rgb(22,30,40);
        visuals.override_text_color=Some(TEXT);
        for (w,fill_color,edge) in [
            (&mut visuals.widgets.inactive,SURFACE,BORDER),
            (&mut visuals.widgets.hovered,SOFT,ACCENT),
            (&mut visuals.widgets.active,SOFT,ACCENT),
            (&mut visuals.widgets.open,SOFT,ACCENT)
        ]{
            w.bg_fill=fill_color;w.weak_bg_fill=fill_color;w.bg_stroke=Stroke::new(1_f32,edge);
            w.fg_stroke=Stroke::new(1_f32,TEXT);w.corner_radius=CornerRadius::same(6);w.expansion=0.;
        }
    }
    let result=ui.put(r,widget);ui.set_style(before);result
}
struct Placement {
    transform: DeviceTransform, geometry: Option<String>, positions: Vec<Option<LedPosition>>,
    calibrated: bool, led: usize, zone: usize, group: bool, cursor: LedPosition,
}
impl Placement {
    fn new(slot:usize)->Self{Self{transform:initial(slot),geometry:None,positions:Vec::new(),calibrated:false,led:0,zone:0,group:false,cursor:LedPosition{x:0.5,y:0.5}}}
    fn sync(&mut self,g:Option<&SpatialGeometry>) {
        let id=g.map(|g|g.id.as_str()); let len=g.map_or(0,|g|g.led_names.len());
        if self.geometry.as_deref()!=id||self.positions.len()!=len {
            self.geometry=id.map(str::to_owned);self.positions=vec![None;len];self.calibrated=false;self.led=0;self.zone=0;self.group=false;
        }
    }
    fn complete(&self)->bool{!self.positions.is_empty()&&self.positions.iter().all(|p|p.is_some_and(in_box))}
    fn count(&self)->usize{self.positions.iter().filter(|p|p.is_some()).count()}
    fn assign(&mut self,g:&SpatialGeometry)->bool {
        if !in_box(self.cursor)||self.geometry.as_deref()!=Some(g.id.as_str()) {return false;}
        if self.group {
            let Some(zone)=g.zones.get(self.zone)else{return false;};
            let Some(end)=zone.start.checked_add(zone.count)else{return false;};
            let Some(positions)=self.positions.get_mut(zone.start..end)else{return false;};
            if positions.is_empty(){return false;}
            positions.fill(Some(self.cursor));
        } else {
            let Some(p)=self.positions.get_mut(self.led)else{return false;};*p=Some(self.cursor);
            self.led=(self.led+1).min(self.positions.len()-1);
        }
        self.calibrated=false;true
    }
    fn load_suggested(&mut self,g:&SpatialGeometry)->bool{
        let Some(points)=g.suggested_positions.as_ref()else{return false;};
        if points.len()!=self.positions.len()||!points.iter().copied().all(in_box)||self.geometry.as_deref()!=Some(g.id.as_str()){return false;}
        self.positions=points.iter().copied().map(Some).collect(); self.calibrated=false;true
    }
}
#[derive(Clone,Copy)]
struct Drag { slot:usize, from:DeviceTransform, origin:LedPosition, resize:bool }
pub struct LayoutDraft {
    pub spatial:bool, pub fps:u8, selected:usize, devices:[Placement;2],
    drag:Option<Drag>, mapping_open:Option<usize>,
}
impl Default for LayoutDraft {
    fn default()->Self{Self{spatial:true,fps:15,selected:0,devices:[Placement::new(0),Placement::new(1)],drag:None,mapping_open:None}}
}
impl LayoutDraft {
    pub fn sync(&mut self,snapshot:Option<&Snapshot>){
        for (i,p) in self.devices.iter_mut().enumerate(){p.sync(snapshot.and_then(|s|s.spatial_geometry[i].as_ref()));}
        if let Some(slot)=self.mapping_open {if snapshot.and_then(|s|s.spatial_geometry[slot].as_ref()).is_none(){self.mapping_open=None;}}
    }
    pub fn plan(&self,target:usize,snapshot:&Snapshot)->Option<SpatialPlan>{
        if !matches!(target,0|1|4)||!(15..=30).contains(&self.fps){return None;}
        let mut devices=Vec::new();
        for (slot,p) in self.devices.iter().enumerate(){
            if !target_includes(target,slot){continue;}
            let g=snapshot.spatial_geometry[slot].as_ref()?;
            if !p.calibrated||!p.complete()||p.positions.len()!=g.led_names.len()||p.geometry.as_deref()!=Some(g.id.as_str())||p.transform.validate().is_err(){return None;}
            let positions=p.positions.iter().copied().collect::<Option<Vec<_>>>()?;
            devices.push(SpatialDevice{slot,transform:p.transform,positions,geometry_id:g.id.clone(),calibrated:true});
        }
        (!devices.is_empty()).then_some(SpatialPlan{devices,fps:self.fps})
    }
    pub fn choose_target(&mut self,target:usize){if target==0||target==1{self.selected=target;} self.drag=None;}
    #[cfg(test)]
    fn canvas(&mut self,ui:&mut Ui,r:Rect,target:usize,phase:f32)->bool {self.canvas_mode(ui,r,target,phase,false,None)}
    fn canvas_mode(&mut self,ui:&mut Ui,r:Rect,target:usize,phase:f32,album:bool,palette:Option<[[u8;3];3]>)->bool {
        let a=ui.interact(r,ui.id().with("layout-canvas"),Sense::click_and_drag());
        a.widget_info(||WidgetInfo::labeled(WidgetType::Other,true,"Skjermoppsett. Dra område, dra hjørnet for å endre størrelse."));
        let mut changed=false;
        if let Some(pos)=a.interact_pointer_pos(){
            let click=point_to_screen(r,pos);
            if a.drag_started() {
                let origin_pos=ui.input(|i|i.pointer.press_origin()).unwrap_or(pos);
                let origin=point_to_screen(r,origin_pos);
                let resize=canvas_corners(r,self.devices[self.selected].transform).is_some_and(|corners|corners[2].distance(origin_pos)<=13.);
                let hit=if resize{Some(self.selected)}else{[self.selected,1-self.selected].into_iter().find(|&i|in_box(local(self.devices[i].transform,origin)))};
                if let Some(slot)=hit{self.selected=slot;self.drag=Some(Drag{slot,from:self.devices[slot].transform,origin,resize});}
            }
            if a.clicked(){if let Some(i)=[self.selected,1-self.selected].into_iter().find(|&i|in_box(local(self.devices[i].transform,click))){self.selected=i;}}
            if a.dragged(){
                if let Some(d)=self.drag{
                    let mut t=d.from;
                    if d.resize{let q=local(d.from,click);t.width=(q.x-0.5).abs()*2.*d.from.width;t.height=(q.y-0.5).abs()*2.*d.from.height;}
                    else{t.center_x+=click.x-d.origin.x;t.center_y+=click.y-d.origin.y;}
                    let t=fit(t);if t.validate().is_ok(){self.devices[d.slot].transform=t;changed=true;}
                }
            }
        }
        if a.drag_stopped(){self.drag=None;}
        if a.has_focus(){
            let(dx,dy)=ui.input(|i|((i.key_pressed(Key::ArrowRight)as i32-i.key_pressed(Key::ArrowLeft)as i32)as f32*0.02,(i.key_pressed(Key::ArrowDown)as i32-i.key_pressed(Key::ArrowUp)as i32)as f32*0.02));
            if dx!=0.||dy!=0.{let mut t=self.devices[self.selected].transform;t.center_x+=dx;t.center_y+=dy;let t=fit(t);if t.validate().is_ok(){self.devices[self.selected].transform=t;changed=true;}}
        }
        let p=ui.painter().with_clip_rect(r);
        draw_field(&p,r,phase,album,palette);stroke(&p,r,4,if a.has_focus(){ACCENT}else{BORDER});
        for i in [1-self.selected,self.selected] {
            let place=&self.devices[i];let Some(corners)=canvas_corners(r,place.transform)else{continue;};
            let sel=self.selected==i;let used=target_includes(target,i);
            let edge=if sel{Color32::WHITE}else if used {Color32::from_rgb(180,213,237)}else{Color32::from_white_alpha(105)};
            p.add(Shape::convex_polygon(corners.to_vec(),Color32::from_black_alpha(if sel{45}else{85}),Stroke::new(if sel{2_f32}else{1_f32},edge)));
            // Only real SDK/user-mapped LED positions are displayed. No fabricated hardware map.
            if place.geometry.is_some(){for led in place.positions.iter().flatten(){if let Ok(mapped)=place.transform.map(*led){let at=screen_to_point(r,mapped);p.circle_filled(at,2.4,if album{album_color(mapped.x,mapped.y,phase,palette)}else{synthetic(mapped.x,mapped.y,phase)});p.circle_stroke(at,2.4,Stroke::new(0.7_f32,Color32::from_black_alpha(150)));}}}
            let center=screen_to_point(r,LedPosition{x:place.transform.center_x,y:place.transform.center_y});
            let label=rect(center.x-33.,center.y-10.,66.,20.);
            fill(&p,label,5,Color32::from_black_alpha(175));centered(&p,label,NAMES[i],11.5,Color32::WHITE);
            if sel{p.circle_filled(corners[2],5.5,ACCENT);p.circle_stroke(corners[2],5.5,Stroke::new(1.5_f32,Color32::WHITE));}
        }
        a.on_hover_text("Dra et område. Hjørnet endrer størrelse. Piltaster flytter valgt område.");
        changed
    }
    fn transform_controls(&mut self,ui:&mut Ui,r:Rect,snapshot:Option<&Snapshot>)->bool{
        let x=r.left();let y=r.top();let w=r.width();
        text(ui.painter(),x,y,"Valgt område",12.,MUTED);
        for (i,label) in NAMES.iter().enumerate(){let q=rect(x+i as f32*(w/2.+2.),y+20.,w/2.-2.,27.);let a=response(ui,q,("layout-device",i),label,i==self.selected,true);fill(ui.painter(),q,6,if i==self.selected{SOFT}else{SURFACE});stroke(ui.painter(),q,6,if i==self.selected{ACCENT}else{BORDER});centered(ui.painter(),q,*label,12.,TEXT);if pressed(ui,&a){self.selected=i;}}
        let selected=self.selected;let t0=self.devices[selected].transform;let mut t=t0;
        let mut vals=[100.*t.center_x,100.*t.center_y,100.*t.width,100.*t.height,t.rotation_deg];
        let labels=["X","Y","B","H","Vinkel"];
        for i in 0..5{
            let row=(i/2)as f32;let col=(i%2)as f32;
            let xx=x+col*(w/2.+2.);let yy=y+56.+row*31.;let label_w=if i==4{43.}else{20.};
            text(ui.painter(),xx,yy+6.,labels[i],11.5,MUTED);
            let size=if i==4{w-label_w}else{w/2.-label_w-6.};
            let range=if i==4{-180. ..=180.}else if i==2||i==3{5. ..=100.}else{0. ..=100.};
            number_field(ui,rect(xx+label_w,yy,size,25.),DragValue::new(&mut vals[i]).range(range).speed(1.).max_decimals(0).suffix(if i==4{"°"}else{"%"}));
        }
        (t.center_x,t.center_y,t.width,t.height,t.rotation_deg)=(vals[0]/100.,vals[1]/100.,vals[2]/100.,vals[3]/100.,vals[4]);
        let mut changed=t!=t0;
        if changed{let t=fit(t);if t.validate().is_ok(){self.devices[selected].transform=t;}}
        let gy=y+153.;let place=&self.devices[selected];let geometry=snapshot.and_then(|s|s.spatial_geometry[selected].as_ref());
        let ready=geometry.is_some_and(|g|place.geometry.as_deref()==Some(g.id.as_str()));
        let detail=if ready{format!("LED-kart: {}/{}{}",place.count(),place.positions.len(),if place.calibrated{" · bekreftet"}else{""})}else{"LED-kart: ikke lest".into()};
        let p=ui.painter().with_clip_rect(rect(x,gy,w,19.));text(&p,x,gy,detail,11.5,if place.calibrated{TEXT}else{MUTED});
        if button(ui,rect(x,gy+20.,w-70.,26.),"map-editor","LED-kart",Some(Icon::Grid),false,ready){self.mapping_open=Some(selected);}
        if button(ui,rect(x+w-64.,gy+20.,64.,26.),"reset-transform","Nullstill",None,false,true){self.devices[selected].transform=initial(selected);changed=true;}
        changed
    }
    pub fn editor_mode(&mut self,ui:&mut Ui,r:Rect,target:usize,snapshot:Option<&Snapshot>,brightness:&mut f32,phase:f32,preset_open:&mut bool,album:bool)->bool{
        self.sync(snapshot);if album{self.spatial=true;*brightness=brightness.clamp(0.01,0.70);}
        let card=rect(r.center().x-r.width().min(775.)/2.,r.top(),r.width().min(775.),(r.height()-111.).min(365.));
        let controls=rect(card.left(),card.bottom()+14.,card.width(),94.);
        panel(ui.painter(),card);panel(ui.painter(),controls);
        let x=card.left()+20.;let y=card.top()+13.;let w=card.width()-40.;
        text(ui.painter(),x,y,if album{"Album Ambience"}else{"Screen Ambience"},19.,TEXT);
        text(ui.painter(),x,y+25.,if album{"Rolige coverfarger - lokal Spotify"}else{"Farger fra skjermen - lokal kontroll"},12.,MUTED);
        if button(ui,rect(card.right()-20.-if album{108.}else{280.},y+3.,108.,29.),"ambience-preset","Velg preset",Some(Icon::Chevron),false,true){*preset_open=true;}
        let old_mode=self.spatial;
        if !album{for(i,(spatial,label))in[(true,"Romlig"),(false,"Én farge")].into_iter().enumerate(){
            let q=rect(card.right()-20.-164.+i as f32*84.,y+3.,80.,29.);
            let a=response(ui,q,("ambience-mode",i),label,self.spatial==spatial,true);
            fill(ui.painter(),q,6,if self.spatial==spatial{SOFT}else{SURFACE});stroke(ui.painter(),q,6,if self.spatial==spatial{ACCENT}else{BORDER});centered(ui.painter(),q,label,12.,TEXT);
            if pressed(ui,&a){self.spatial=spatial;self.drag=None;}a.on_hover_text(if spatial{"Romlig: krev bekreftet LED-kart for hver enhet."}else{"En farge: enkel skjermstyring uten romlig kart."});
        }
        }let source_y=y+52.;
        let uniform_sample=if !album&&!self.spatial{snapshot.filter(|s|s.screen_ambience_active&&!s.screen_waiting_black&&s.screen_ambience_target==Some(target)).and_then(|s|s.screen_ambience_last_rgb)}else{None};let palette=if album{snapshot.filter(|s|s.album_ambience_active).and_then(|s|s.album_palette)}else{None};let source_label=if album{if snapshot.is_some_and(|s|s.album_waiting){"Venter pa nytt cover - lysutgang pauset"}else if palette.is_some(){"Spotify - aktiv lokal fargepalett (ikke coverbildet)"}else if snapshot.is_some_and(|s|s.album_ambience_active){"Venter pa Spotify-palett - eksempelfarger"}else{"Eksempelpalett - ingen cover lest"}}else if snapshot.is_some_and(|s|s.screen_waiting_black){"Venter på skjermbilde - ingen nye lysfarger"}else if uniform_sample.is_some(){"Primærskjerm - faktisk analysert farge (ikke fysisk måling)"}else if snapshot.is_some_and(|s|s.screen_ambience_active){"Primærskjerm · lesing aktiv · kun eksempelfarger her"}else{"Primærskjerm · eksempelfarger (ingen skjerm lest)"};
        text(ui.painter(),x,source_y,source_label,11.5,QUIET);
        let canvas_w=if self.spatial{(w*0.53).min(385.)}else{w};
        let canvas=rect(x,source_y+23.,canvas_w,(card.bottom()-47.-(source_y+23.)).max(120.));
        let mut changed=old_mode!=self.spatial;
        if self.spatial{
            changed|=self.canvas_mode(ui,canvas,target,phase,album,palette);
            changed|=self.transform_controls(ui,rect(canvas.right()+19.,canvas.top(),w-canvas.width()-19.,canvas.height()),snapshot);
        }else{
            let p=ui.painter();let c=uniform_sample.map_or_else(||synthetic(0.5,0.5,phase),|[r,g,b]|Color32::from_rgb(r,g,b));fill(p,canvas,8,c);let label=if uniform_sample.is_some(){"ANALYSERT FARGE"}else{"EKSEMPELFARGE"};let caption=rect(canvas.center().x-105.,canvas.center().y-14.,210.,28.);fill(p,caption,6,Color32::from_black_alpha(160));centered(p,caption,label,13.,TEXT);
        }
        line(ui.painter(),pos2(x,card.bottom()-36.),pos2(card.right()-20.,card.bottom()-36.),BORDER);
        let label=if album&&!matches!(target,0|1|4){"Album Ambience: kun MSI / HyperX. Govee forblir statisk."}else if matches!(target,0|1|4){if self.spatial{"Dra område og hjørne · bekreft hvert LED-kart før Bruk."}else{"En farge per USB-mal. Velg Romlig for individuelt LED-kart."}}else{"Screen Ambience støttes bare på MSI / HyperX; Govee forblir statisk."};
        text(ui.painter(),x,card.bottom()-25.,label,12.,MUTED);
        let cx=controls.left()+18.;let cy=controls.top()+11.;let left=(controls.width()-36.)*0.51-9.;
        text(ui.painter(),cx,cy,"Intensitet",13.,TEXT);
        ui.painter().text(pos2(cx+left,cy),Align2::RIGHT_TOP,format!("{}%",(*brightness*100.).round() as u32),FontId::proportional(12.),MUTED);
        let mut intensity=if album{*brightness/0.70}else{*brightness};if slider(ui,rect(cx,cy+22.,left,21.),"Intensitet",&mut intensity,ACCENT){*brightness=(intensity*if album{0.70}else{1.}).max(0.01);changed=true;}
        text(ui.painter(),cx,cy+57.,if album{"Maks 70% - 45 s drift / 4 s overgang"}else{"Fast, rolig utjevning - lokal analyse"},11.5,QUIET);
        let rx=cx+left+30.;let rw=controls.right()-18.-rx;
        line(ui.painter(),pos2(rx-15.,cy+2.),pos2(rx-15.,controls.bottom()-11.),BORDER);
        let cap=snapshot.map_or(SPATIAL_SAFE_RATE_CAP,|s|s.spatial_rate_cap);
        text(ui.painter(),rx,cy,if album{"Oppdatering"}else if self.spatial{"Ønsket oppdatering"}else{"Oppdatering"},13.,TEXT);
        if album{text(ui.painter(),rx,cy+24.,format!("Maks {cap} FPS - rolig overgang"),12.,MUTED);text(ui.painter(),rx,cy+57.,"Fysisk test gjenstar",11.5,QUIET);}else if self.spatial{ let old=self.fps;
            number_field(ui,rect(rx,cy+20.,rw.min(143.),27.),DragValue::new(&mut self.fps).range(15..=30).speed(1).suffix(" FPS"));
            if self.fps!=old{changed=true;}
            let p=ui.painter().with_clip_rect(rect(rx,cy+55.,rw,20.));text(&p,rx,cy+55.,format!("Sikker grense: {cap} FPS · fysisk test gjenstår"),11.5,QUIET);
        }else{text(ui.painter(),rx,cy+24.,"Maks 5 Hz · fast utjevning",12.,MUTED);}
        changed
    }
    pub fn mapping_modal(&mut self,ctx:&Context,snapshot:Option<&Snapshot>){
        let Some(slot)=self.mapping_open else{return;};
        let Some(g)=snapshot.and_then(|s|s.spatial_geometry[slot].as_ref())else{self.mapping_open=None;return;};
        let p=&mut self.devices[slot];p.sync(Some(g));
        let mut close=false;
        let modal=Modal::new(Id::new("layout-map")).show(ctx,|ui|{
            ui.set_width(430.);ui.heading(format!("LED-kart · {}",NAMES[slot]));
            ui.label("Tildel plasseringer i enhetens lokale område. Ingen lys endres.");
            ui.label(format!("{} av {} LED-er kartlagt",p.count(),p.positions.len()));
            if let Some(points)=&g.suggested_positions{
                ui.add_enabled_ui(points.len()==p.positions.len()&&!points.is_empty(),|ui|{
                    if ui.button("Bruk SDK-kart (må verifiseres)").clicked(){p.load_suggested(g);}
                });
            }
            ui.horizontal(|ui|{
                ui.selectable_value(&mut p.group,false,"En LED");
                ui.add_enabled_ui(!g.zones.is_empty(),|ui|{ui.selectable_value(&mut p.group,true,"Hel LED-sone");});
                if ui.button("Nullstill kart").clicked(){p.positions.fill(None);p.calibrated=false;}
            });
            if p.group{
                ComboBox::from_id_salt("zone-map").selected_text(g.zones.get(p.zone).map(|z|z.name.as_str()).unwrap_or("Velg sone")).show_ui(ui,|ui|{
                    for (i,z) in g.zones.iter().enumerate(){ui.selectable_value(&mut p.zone,i,format!("{} · {} LED",z.name,z.count));}
                });
            }else{
                let caption=g.led_names.get(p.led).map(|n|format!("#{} · {n}",p.led+1)).unwrap_or("Ingen LED".into());
                ComboBox::from_id_salt("led-map").selected_text(caption).show_ui(ui,|ui|{
                    for (i,n) in g.led_names.iter().enumerate(){ui.selectable_value(&mut p.led,i,format!("#{} · {n}",i+1));}
                });
            }
            ui.label("Klikk i det lokale kartet eller juster X/Y. Trykk Tildel punkt.");
            let (r,a)=ui.allocate_exact_size(vec2(410.,110.),Sense::click_and_drag());
            fill(ui.painter(),r,7,SURFACE);stroke(ui.painter(),r,7,BORDER);
            if (a.clicked()||a.dragged())&&a.interact_pointer_pos().is_some(){let at=point_to_screen(r,a.interact_pointer_pos().unwrap());p.cursor=LedPosition{x:at.x.clamp(0.,1.),y:at.y.clamp(0.,1.)};}
            let paint=ui.painter().with_clip_rect(r);
            for q in p.positions.iter().flatten(){paint.circle_filled(screen_to_point(r,*q),3.,ACCENT);}
            let at=screen_to_point(r,p.cursor);paint.circle_stroke(at,6.,Stroke::new(2_f32,TEXT));
            ui.horizontal(|ui|{
                let mut x=100.*p.cursor.x;let mut y=100.*p.cursor.y;
                ui.label("X");ui.add(DragValue::new(&mut x).range(0. ..=100.).max_decimals(0).suffix("%"));
                ui.label("Y");ui.add(DragValue::new(&mut y).range(0. ..=100.).max_decimals(0).suffix("%"));
                let cursor=LedPosition{x:x/100.,y:y/100.};if in_box(cursor){p.cursor=cursor;}
                if ui.add_enabled(!p.positions.is_empty(),Button::new("Tildel punkt")).clicked(){p.assign(g);}
            });
            let full=p.complete();
            if !full{p.calibrated=false;}
            ui.add_enabled_ui(full,|ui|{
                ui.checkbox(&mut p.calibrated,"Jeg har kontrollert SDK-kartet mot den fysiske enheten.");
            });
            if !full{ui.label(RichText::new("Alle LED-er må kartlegges før bekreftelse.").color(MUTED));}
            ui.add_space(8.);if ui.button("Ferdig").clicked(){close=true;}
        });
        if close||modal.should_close(){self.mapping_open=None;}
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn transforms_remain_inside_and_inverse_is_consistent(){
        let screen=rect(0.,0.,350.,165.);
        for deg in [-180.,-90.,-45.,0.,45.,90.,180.]{
            for x in [0.,0.5,1.] {let t=fit(DeviceTransform{center_x:x,center_y:1.-x,width:1.,height:0.7,rotation_deg:deg});
                assert!(t.validate().is_ok());assert!(canvas_corners(screen,t).is_some());let at=LedPosition{x:0.3,y:0.7};let back=local(t,t.map(at).unwrap());assert!((back.x-at.x).abs()<0.001&&(back.y-at.y).abs()<0.001);
            }
        }
        assert_ne!(synthetic(0.,0.,0.),synthetic(1.,1.,0.));assert_ne!(synthetic(0.,0.,0.),synthetic(0.,0.,2.));
    }
    #[test] fn geometry_is_never_implicitly_calibrated(){
        let mut draft=LayoutDraft::default();let snapshot=Snapshot::default();assert!(draft.plan(4,&snapshot).is_none());assert!(draft.plan(2,&snapshot).is_none());draft.choose_target(1);assert_eq!(draft.selected,1);
        let p=&mut draft.devices[1];p.calibrated=true;p.geometry=Some("obsolete".into());p.positions=vec![Some(LedPosition{x:0.5,y:0.5})];p.sync(None);assert!(!p.calibrated&&p.positions.is_empty());
    }
    #[test] fn manual_zone_and_led_mapping_require_explicit_confirmation(){
        let g=SpatialGeometry{id:"unit-fixture-only".into(),slot:1,led_names:vec!["A".into(),"B".into(),"C".into()],
            zones:vec![rustrgb::SpatialZone{name:"One".into(),start:0,count:2},rustrgb::SpatialZone{name:"Two".into(),start:2,count:1}],suggested_positions:None};
        let mut snap=Snapshot::default();snap.spatial_geometry[1]=Some(g.clone());
        let mut layout=LayoutDraft::default();layout.sync(Some(&snap));
        let p=&mut layout.devices[1];p.group=true;p.cursor=LedPosition{x:0.25,y:0.5};assert!(p.assign(&g));assert_eq!(p.count(),2);assert!(!p.complete());
        p.group=false;p.led=2;p.cursor=LedPosition{x:0.8,y:0.9};assert!(p.assign(&g));assert!(p.complete());assert!(!p.calibrated);
        assert!(layout.plan(1,&snap).is_none());layout.devices[1].calibrated=true;
        let plan=layout.plan(1,&snap).expect("explicitly calibrated fixture");assert_eq!(plan.devices[0].positions.len(),3);assert_eq!(plan.devices[0].slot,1);
        let mut changed=g.clone();changed.id="different".into();snap.spatial_geometry[1]=Some(changed);
        assert!(layout.plan(1,&snap).is_none());layout.sync(Some(&snap));assert_eq!(layout.devices[1].count(),0);assert!(!layout.devices[1].calibrated);
    }
    #[test] fn actual_pointer_drag_moves_draft_only(){
        let ctx=Context::default();let mut layout=LayoutDraft::default();
        let canvas=rect(20.,20.,350.,175.);let initial=layout.devices[0].transform;
        let from=screen_to_point(canvas,LedPosition{x:initial.center_x,y:initial.center_y});
        let mut frame=|events:Vec<Event>|{let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,500.,250.)),events,..Default::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{layout.canvas(ui,canvas,4,0.);});});};
        frame(vec![]);frame(vec![Event::PointerMoved(from),Event::PointerButton{pos:from,button:PointerButton::Primary,pressed:true,modifiers:Modifiers::NONE}]);
        let first=from+vec2(-12.,0.);frame(vec![Event::PointerMoved(first)]);let end=from+vec2(-34.,0.);frame(vec![Event::PointerMoved(end)]);
        frame(vec![Event::PointerButton{pos:end,button:PointerButton::Primary,pressed:false,modifiers:Modifiers::NONE}]);
        assert!(layout.devices[0].transform.center_x<initial.center_x-0.02,"drag should move rectangle");
        assert!(layout.devices[0].transform.validate().is_ok());
        assert!(layout.plan(4,&Snapshot::default()).is_none());
    }

    #[test] fn actual_pointer_resize_uses_original_handle_even_for_fast_drag(){
        let ctx=Context::default();let mut layout=LayoutDraft::default();let canvas=rect(20.,20.,350.,175.);
        let original=layout.devices[0].transform;let handle=canvas_corners(canvas,original).unwrap()[2];
        let mut frame=|events:Vec<Event>|{let _=ctx.run(RawInput{screen_rect:Some(rect(0.,0.,500.,250.)),events,..Default::default()},|ctx|{CentralPanel::default().show(ctx,|ui|{layout.canvas(ui,canvas,4,0.);});});};
        frame(vec![]);frame(vec![Event::PointerMoved(handle),Event::PointerButton{pos:handle,button:PointerButton::Primary,pressed:true,modifiers:Modifiers::NONE}]);
        let end=handle+vec2(-28.,-17.);frame(vec![Event::PointerMoved(end)]);frame(vec![Event::PointerButton{pos:end,button:PointerButton::Primary,pressed:false,modifiers:Modifiers::NONE}]);
        assert!(layout.devices[0].transform.width<original.width-0.04);
        assert!(layout.devices[0].transform.height<original.height-0.04);
        assert!(layout.devices[0].transform.validate().is_ok());
    }

    #[test] fn invalid_numeric_transform_is_rejected_not_panicked(){
        for invalid in [f32::NAN,f32::INFINITY,f32::NEG_INFINITY]{
            let original=initial(0);
            let candidate=fit(DeviceTransform{rotation_deg:invalid,..original});
            assert!(candidate.validate().is_err());
            assert!(fit(DeviceTransform{width:invalid,..original}).validate().is_err());
            assert!(fit(DeviceTransform{center_x:invalid,..original}).validate().is_err());
        }
        assert!(!in_box(LedPosition{x:f32::NAN,y:0.5}));
    }

}
