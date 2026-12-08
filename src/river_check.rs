use crate::{campaign::{Campaign,Step},game::Game,ground};
use eframe::egui::{self,Event,Key,Modifiers,PointerButton,Pos2,Rect,ViewportCommand};
use std::{collections::VecDeque,path::PathBuf};
use serde_json::{json,Value};

pub struct Check {
    dir: PathBuf,
    queue: VecDeque<Vec<Event>>,
    phase:u8, before_yaw:f32, orbit_during_swing:bool, trace:Vec<Value>, screenshot:Option<&'static str>,
}

impl Check {
    pub fn new(dir:PathBuf)->Self { Self {dir,queue:Default::default(),phase:0,before_yaw:0.,orbit_during_swing:false,trace:Vec::new(),screenshot:None} }
    pub fn input(&mut self,input:&mut egui::RawInput) {
        input.focused=true; input.events.retain(|e| matches!(e,Event::Screenshot{..})); input.events.extend(self.queue.pop_front().unwrap_or_default());
    }
    fn button(pos:Pos2,button:PointerButton,pressed:bool)->Event {
        Event::PointerButton{pos,button,pressed,modifiers:Modifiers::NONE}
    }
    fn click(&mut self,id:usize,plates:&[(usize,Rect)])->Result<(),String> {
        let p=plates.iter().find(|(i,_)|*i==id).ok_or_else(||format!("Tad {} name outside viewport: {plates:?}",id+1))?.1.center();
        self.queue.push_back(vec![Event::PointerMoved(p)]);
        for pressed in [true,false] {self.queue.push_back(vec![Self::button(p,PointerButton::Primary,pressed)]);}
        Ok(())
    }
    fn tap(&mut self,key:Key) {
        for pressed in [true,false] {self.queue.push_back(vec![Event::Key{key,physical_key:None,pressed,repeat:false,modifiers:Modifiers::NONE}]);}
    }
    fn capture(&mut self,ctx:&egui::Context,label:&'static str) {
        self.screenshot=Some(label);
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
    }
    pub fn observe(&mut self,ctx:&egui::Context,frame:u32,game:&Game,quest:&Campaign,plates:&[(usize,Rect)],attacking:bool,yaw:f32)->Result<bool,String> {
        if let Some(name)=self.screenshot {
            if let Some(png)=ctx.input(|i|i.events.iter().find_map(|e|if let Event::Screenshot{image,..}=e{Some(image.clone())}else{None})) {
                let pixels:Vec<u8>=png.pixels.iter().flat_map(|p|p.to_array()).collect();
                image::save_buffer(self.dir.join(name),&pixels,png.size[0] as u32,png.size[1] as u32,image::ColorType::Rgba8).map_err(|e|e.to_string())?;
                self.screenshot=None;
            }
        }
        if frame>2500 {return Err(format!("River test stalled at phase {}, step {:?}, kills {}, plates {:?}, pose {:?}, range {}, engaged {}",self.phase,quest.step,quest.kills,plates,game.player.position,game.range(),attacking));}
        if !self.queue.is_empty() || self.screenshot.is_some() {return Ok(false);}
        let start=self.phase;
        match self.phase {
            0 if frame>=6 && plates.len()==3 => {self.capture(ctx,"river.png"); self.click(0,plates)?;self.phase=1;}
            1 if attacking => {
                self.before_yaw=yaw;
                let p=egui::pos2(430.,340.);
                self.queue.push_back(vec![Event::PointerMoved(p),Self::button(p,PointerButton::Secondary,true)]);
                let q=p+egui::vec2(35.,0.);
                self.queue.push_back(vec![Event::PointerMoved(q)]);
                self.queue.push_back(vec![Self::button(q,PointerButton::Secondary,false)]);
                self.phase=2;
            }
            2 if game.stats.player_attacks==1 && game.stats.player_hits==0 && !self.orbit_during_swing => {
                let p=egui::pos2(455.,340.);
                let q=p+egui::vec2(12.,0.);
                self.queue.push_back(vec![Event::PointerMoved(p),Self::button(p,PointerButton::Secondary,true)]);
                self.queue.push_back(vec![Event::PointerMoved(q)]);
                self.queue.push_back(vec![Self::button(q,PointerButton::Secondary,false)]);
                self.orbit_during_swing=true;
            }
            2 if game.stats.player_hits==1 => {
                if !self.orbit_during_swing || game.stats.player_attacks!=1 {return Err("Orbit interrupted first sword swing".into());}
                if !attacking || (yaw-self.before_yaw).abs()<0.12 || game.selected!=0 {return Err("RMB failed to preserve attack".into());}
                self.capture(ctx,"combat.png");self.click(2,plates)?;self.phase=3;
            }
            3 if quest.kills==4 => {if quest.step!=Step::Fight || game.skills_earned {return Err("Early reward after first tad".into());}
                self.click(1,plates)?;self.phase=4;}
            4 if quest.kills==6 => {if quest.step!=Step::Fight || game.skills_earned {return Err("Early reward after second tad".into());}
                self.click(0,plates)?;self.phase=5;}
            5 if quest.step==Step::Return => {if quest.kills!=7 || game.skills_earned {return Err("Unexpected unlock at river".into());}
                self.tap(Key::G);self.phase=6;}
            6 if ground::distance(ground::horizontal(game.player.position),crate::crossing::VAN)<100. => {self.tap(Key::F);self.phase=7;}
            7 if quest.step==Step::Complete => {
                if !game.skills_earned || quest.step.totals()!=(850,10){return Err("Missing reward at Van".into());}
                let report=json!({"name_click_order":[1,3,2,1],"right_drag_preserved_attack":true,"right_drag_during_first_swing":self.orbit_during_swing,"events":self.trace,
                    "kills":quest.kills.count_ones(),"final_xp":850,"reward_claimed_at_van":true});
                std::fs::write(self.dir.join("river.json"),serde_json::to_vec_pretty(&report).unwrap()).map_err(|e|e.to_string())?;
                return Ok(true);
            }
            _=>{}
        }
        if start!=self.phase { self.trace.push(json!({"frame":frame,"step":format!("{:?}",quest.step),"kills":quest.kills.count_ones(),"selected":game.selected+1,"sword_hits":game.stats.player_hits,"range":game.range()})); }
        Ok(false)
    }
}
