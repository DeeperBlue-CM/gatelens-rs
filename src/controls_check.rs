//! Scripted window input. All input goes through the normal egui and game handlers.
use crate::{game::Game, ground::{self, Plane,Terrain}, renderer::Camera};
use eframe::egui::{self,Event,Key,Modifiers,PointerButton,Pos2};
use serde_json::{json,Value};
use std::path::PathBuf;

pub struct Check {
    dir: PathBuf,
    click: Pos2,
    target: Plane,
    trajectory: Vec<Value>,
    previous: Option<(Plane,f32)>,
    gap_at_click: f32,
    initial_orbit:f32,
    orbit_change:f32,
    capture:Option<&'static str>,
    arrival: Option<u32>,
}
impl Check {
    pub fn new(dir: PathBuf) -> Self {
        Self {dir,capture:None,arrival:None,click:Pos2::ZERO,target:[0.;2],trajectory:Vec::new(),previous:None,initial_orbit:0.,orbit_change:0.,gap_at_click:0.}
    }
    pub fn input(&self, frame:u32, input:&mut egui::RawInput) {
        input.events.retain(|e| matches!(e,Event::Screenshot{..}));
        input.focused=true;
        let key = match frame {
            10 => Some((Key::Q,true)), 15 => Some((Key::Q,false)),
            20 => Some((Key::D,true)), 25 => Some((Key::D,false)),
            30 => Some((Key::A,true)), 35 => Some((Key::A,false)),
            40 => Some((Key::E,true)), 45 => Some((Key::E,false)),
            50 => Some((Key::S,true)), 55 => Some((Key::S,false)),
            70 => Some((Key::Z,true)), 75 => Some((Key::Z,false)),
            80 => Some((Key::Q,true)), 85 => Some((Key::Q,false)),
            90 => Some((Key::D,true)), 95 => Some((Key::D,false)),
            _ => None,
        };
        if let Some((key,pressed))=key {
            input.events.push(Event::Key {key,physical_key:None,pressed,repeat:false,modifiers:Modifiers::NONE});
        }
        let origin=Pos2::new(390.,300.);
        let end=Pos2::new(460.,465.);
        let button=match frame {
            60=>Some((origin,PointerButton::Secondary,true)),
            96=>Some((end,PointerButton::Secondary,false)),
            110=>Some((self.click,PointerButton::Secondary,true)),
            118=>Some((self.click+egui::vec2(65.,0.),PointerButton::Secondary,false)),
            105=>Some((self.click,PointerButton::Primary,true)),
            106=>Some((self.click,PointerButton::Primary,false)),
            _=>None,
        };
        match frame {
            59=>input.events.push(Event::PointerMoved(origin)),
            64=>input.events.push(Event::PointerMoved(end)),
            114=>input.events.push(Event::PointerMoved(self.click+egui::vec2(65.,0.))),
            104=>input.events.push(Event::PointerMoved(self.click)),
            _=>{},
        }
        if let Some((pos,button,pressed))=button {
            input.events.push(Event::PointerButton{pos,button,pressed,modifiers:Modifiers::NONE});
        }
    }

    pub fn observe(&mut self, ctx:&egui::Context, frame:u32, marker:bool, rect:egui::Rect,camera:&Camera,terrain:&Terrain,game:&Game,walking:bool)->Result<bool,String> {
        if let Some(name)=self.capture {
            if let Some(png)=ctx.input(|i|i.events.iter().find_map(|e|if let Event::Screenshot{image,..}=e{Some(image.clone())}else{None})) {
                let pixels:Vec<u8>=png.pixels.iter().flat_map(|p|p.to_array()).collect();
                image::save_buffer(self.dir.join(name),&pixels,png.size[0] as u32,png.size[1] as u32,image::ColorType::Rgba8).map_err(|e|e.to_string())?;
                self.capture=None;
            }
        }
        if frame==108 || frame==123 {
            if !marker {return Err("Missing ground-click marker".into());}
            self.capture=Some(if frame==108 {"click-start.png"} else {"click-end.png"});
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let here=ground::horizontal(game.player.position);
        let yaw=game.player.yaw;
        if let Some((before,old_yaw))=self.previous {
            let [x,z]=ground::subtract(here,before);
            let side=x*yaw.cos()-z*yaw.sin();
            let forward=x*yaw.sin()+z*yaw.cos();
            let delta=yaw-old_yaw;
            let turn=delta.sin().atan2(delta.cos()).to_degrees();
            let expected=match frame {
                10..=14=>Some([0.,0.,-3.]),20..=24=>Some([0.,0.,3.]),
                30..=34|80..=84=>Some([-4.32,0.,0.]),40..=44|90..=94=>Some([4.32,0.,0.]),
                50..=54=>Some([0.,-1.68,0.]),71..=74=>Some([0.,5.76,0.]),
                64=>Some([0.,0.,0.]),
                70=>Some([0.,5.76,(70_f32*0.005).to_degrees()]),_=>None,
            };
            if let Some(expected)=expected {
                let actual=[side,forward,turn];
                if actual.iter().zip(expected).any(|(a,b)|(a-b).abs()>0.02) {
                    return Err(format!("Window input at frame {frame}: {actual:?}, expected {expected:?}"));
                }
                self.trajectory.push(json!({"frame":frame,"body_right":side,"body_forward":forward,"turn_deg":turn,"bearing":yaw.to_degrees()}));
            }
        }
        self.previous=Some((here,yaw));
        if frame==100 {
            // Independent projection of a known world point. The click handler
            // receives only the resulting pixel and must reconstruct the target.
            self.target=ground::add(here,[275.,20.]);
            let p=terrain.point(self.target).ok_or("Missing test ground")?;
            let uv=camera.project_point(p,rect.aspect_ratio())?;
            self.click=egui::pos2(rect.center().x+rect.width()*uv[0]*0.5,rect.center().y-rect.height()*uv[1]*0.5);
            if !rect.contains(self.click) {return Err("Expected ground point lies outside viewport".into());}
            self.gap_at_click=ground::distance(here,self.target);
        }
        if frame==109 {self.initial_orbit=camera.yaw;}
        if frame==115 {self.orbit_change=(camera.yaw-self.initial_orbit).abs(); if !walking || self.orbit_change<0.25 {return Err("RMB orbit interrupted ground walk".into());}}
        if frame==106 && (!walking || ground::distance(here,self.target)<50.) {
            return Err("Left click failed to start a walk from the original position".into());
        }
        if frame>=108 && !walking {
            let arrival=*self.arrival.get_or_insert(frame);
            if frame<145 {return Ok(false);}
            if marker || self.capture.is_some() {return Err("Marker did not expire or capture failed".into());}
            let error=ground::distance(here,self.target);
            if error>0.15 {return Err(format!("Clicked ground missed by {error}"));}
            let report=json!({"checked_input_ticks":self.trajectory,"click_pixel":[self.click.x,self.click.y],
                "clicked_world":self.target,"arrived_world":here,"orbit_radians_during_walk":self.orbit_change,"initial_distance":self.gap_at_click,"error":error,"arrival_frame":arrival,"marker_seen_then_expired":true});
            std::fs::write(self.dir.join("controls.json"),serde_json::to_vec_pretty(&report).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            return Ok(true)
        }
        if frame>190 {return Err("Ground walk timed out".into());}
        Ok(false)
    }
}
