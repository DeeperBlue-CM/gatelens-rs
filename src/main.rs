#![cfg_attr(windows, windows_subsystem = "windows")]
mod shared_terrain;
mod local_data;
mod auto_attack;
mod campaign;
mod crossing;
mod trail;
mod landmarks;
mod surfaces;
#[allow(dead_code)]
mod combat;
#[allow(dead_code)]
mod data;
mod game;
mod ground;
mod puppet;
mod controls_check;
mod river_check;
mod renderer;
mod smoke;
mod skale;
mod marker;
mod warrior;

use eframe::egui::{self, Color32, RichText};
use game::{Game, Input, Outcome, Steering};
use glow::HasContext;
use ground::Terrain;
use puppet::Drawables;
use renderer::{Camera, RenderSettings, Renderer};
use serde_json::json;
use smoke::Smoke;
use std::{
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use warrior::Warrior;

struct Options {
    map: PathBuf,
    warrior: PathBuf,
    armor: PathBuf,
    textures: PathBuf,
    weapons: PathBuf,
    weapon_textures: PathBuf,
    smoke: Option<PathBuf>,
    motion_reel: bool,
    direction_reel: bool,
    controls_check: Option<PathBuf>,
    river_check: Option<PathBuf>,
    self_check: bool,
    profile: PathBuf,
    journey_check: bool,
}
impl Options {
    fn read() -> Result<Self, String> {
        let path = local_data::root()?;
        let mut options = Self {
            map: path.join("assets").join("terrain-113021.ffna"),
            warrior: path.join("warrior-assets"),
            armor: path.join("ascalon-assets"),
            textures: path.join("warrior-textures"),
            weapons: path.join("weapon-models"),
            weapon_textures: path.join("weapon-textures"),
            smoke: None,
            motion_reel: false,
            direction_reel: false,
            controls_check: None,
            river_check: None,
            self_check: false,
            journey_check: false,
            profile: PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?).join("GateLens"),
        };
        let mut args = std::env::args_os().skip(1);
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--map") => options.map = args.next().ok_or("Chemin GLB manquant")?.into(),
                Some("--warrior") => options.warrior = args.next().ok_or("Dossier 15018 manquant")?.into(),
                Some("--armor") => options.armor = args.next().ok_or("Dossier Ascalon manquant")?.into(),
                Some("--textures") => options.textures = args.next().ok_or("Dossier des atlas manquant")?.into(),
                Some("--weapons") => options.weapons = args.next().ok_or("Dossier des modèles d’armes manquant")?.into(),
                Some("--weapon-textures") => options.weapon_textures = args.next().ok_or("Dossier des textures d’armes manquant")?.into(),
                Some("--smoke") => {
                    options.smoke = Some(args.next().ok_or("Dossier de capture manquant")?.into())
                }
                Some("--motion-reel" | "--direction-reel") => {
                    options.direction_reel = arg == "--direction-reel";
                    options.motion_reel = true;
                    options.smoke = Some(args.next().ok_or("Missing capture directory")?.into());
                }
                Some("--check-river") => {
                    let dir = PathBuf::from(args.next().ok_or("Missing check directory")?);
                    std::fs::create_dir(&dir).map_err(|e|e.to_string())?;
                    options.profile=dir.join("profile");
                    for id in 1..=6 {std::fs::create_dir_all(options.profile.join(format!("classic-warrior-v1/checkpoint-{id}"))).map_err(|e|e.to_string())?;}
                    options.river_check=Some(dir);
                }
                Some("--check-controls") => {
                    let dir = PathBuf::from(args.next().ok_or("Missing check directory")?);
                    std::fs::create_dir(&dir).map_err(|e|format!("Fresh controls directory: {e}"))?;
                    options.profile = dir.join("profile");
                    options.controls_check = Some(dir);
                }
                Some("--profile") => options.profile = args.next().ok_or("Missing profile path")?.into(),
                Some("--check-journey") => options.journey_check = true,
                Some("--self-check") => options.self_check = true,
                _ => {
                    return Err(
                        "Options : --map GLB, --warrior DOSSIER, --armor DOSSIER, --textures DOSSIER, --weapons DOSSIER, --weapon-textures DOSSIER, --self-check, --smoke NOUVEAU_DOSSIER"
                            .into(),
                    )
                }
            }
        }
        Ok(options)
    }
}

fn log(message: &str) {
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let dir = base.join("GateLens");
        if std::fs::create_dir_all(&dir).is_ok() {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(dir.join("prototype.log"))
            {
                let _ = writeln!(file, "{message}");
            }
        }
    }
}

type Gpu = Arc<Mutex<Renderer>>;
type ErrorSlot = Arc<Mutex<Option<String>>>;
const START_YAW: f32 = 0.20;
const START_PITCH: f32 = 0.44;

struct App {
    terrain: Terrain,
    game: Game,
    scene_sha: String,
    drawables: Drawables,
    warrior: Warrior,
    motion: warrior::Motion,
    renderer: Gpu,
    error: ErrorSlot,
    camera: Camera,
    smoke: Option<Smoke>,
    campaign: Option<campaign::Campaign>,
    practice: bool,
    trail: trail::Trail,
    trail_message: Option<String>,
    driver: String,
    frame: u32,
    previous: Instant,
    accumulator: f32,
    auto_attack: auto_attack::AutoAttack,
    check: Option<controls_check::Check>,
    river_check: Option<river_check::Check>,
    mouse_steer: bool,
    nameplates: Vec<(usize,egui::Rect)>,
    ground_mark: Option<([f32;3],u64)>,
    pointer: [egui::TextureHandle;2],
    movement_press: Steering,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        scene: data::Scene,
        terrain: Terrain,
        drawables: Drawables,
        warrior: Warrior,
        smoke: Option<Smoke>,
        error: ErrorSlot,
        campaign: Option<campaign::Campaign>,
        check: Option<PathBuf>,
        river_check: Option<PathBuf>,
    ) -> Result<Self, String> {
        let gl = cc.gl.as_ref().ok_or("Contexte OpenGL indisponible")?;
        let driver = unsafe {
            [glow::VENDOR, glow::RENDERER, glow::VERSION]
                .map(|key| gl.get_parameter_string(key))
                .join(" | ")
        };
        let mut game = match &campaign { Some(c) => c.restore(&terrain)?, None => Game::new(&terrain)? };
        if river_check.is_some() {
            let [x,z]=crossing::SKALE;
            game.player.position=terrain.point([x,z-640.]).ok_or("Missing river test ground")?;
            game.player.yaw=0.; game.player.display_yaw=0.;
        }
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(21, 32, 42);
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        cc.egui_ctx.set_visuals_of(egui::Theme::Dark, visuals);
        let mut camera = Camera::from_bounds(scene.bounds.min, scene.bounds.max)?;
        camera.near = 12.;
        camera.yaw = if campaign.is_some() { game.player.yaw + std::f32::consts::PI } else { START_YAW };
        camera.pitch = START_PITCH;
        camera.distance = 660.;
        if smoke.as_ref().is_some_and(|s| s.reel) {camera.distance=385.; camera.pitch=0.23;}
        if smoke.as_ref().is_some_and(|s| s.directional) {
            let [x,y,z] = game.player.position;
            camera.target = [x,y+78.,z+12.];
            camera.yaw = 0.7;
            camera.distance = 500.;
        }
        log(&format!("Warrior river skales v9 / terrain 113021 / {driver}"));
        log(&format!("Ready at {:?}, bearing {:.1} deg east of north", ground::horizontal(game.player.position), game.player.yaw.to_degrees()));
        let load_pointer = |name, file| -> Result<_, String> {
            let data = local_data::art(file)?;
            let icon = image::load_from_memory(&data).map_err(|e| e.to_string())?.to_rgba8();
            let size = [icon.width() as usize, icon.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, icon.as_raw());
            Ok(cc.egui_ctx.load_texture(name, pixels, egui::TextureOptions::NEAREST))
        };
        Ok(Self {
            terrain,
            game,
            campaign, practice: false, trail: trail::Trail::default(), trail_message: None,
            scene_sha: scene.source_sha256.clone(),
            drawables,
            warrior,
            motion: Default::default(),
            renderer: Arc::new(Mutex::new(Renderer::new(gl, &scene)?)),
            error,
            camera,
            smoke,
            driver,
            frame: 0,
            previous: Instant::now(),
            accumulator: 0.,
            auto_attack: Default::default(),
            river_check:river_check.map(river_check::Check::new),
            check: check.map(controls_check::Check::new),
            mouse_steer: false,
            nameplates: Vec::new(), ground_mark: None,
            pointer: [load_pointer("Normal", "8957.png")?, load_pointer("Hostile", "9077.png")?],
            movement_press: Steering::default(),
        })
    }

    fn tick(&mut self, movement: Steering, focused: bool, ctx: &egui::Context) -> Result<(), String> {
        if let Some(smoke) = &mut self.smoke {
            if smoke.drive(&mut self.game, &self.terrain, self.frame)? {
                smoke.queued = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            if self.frame > 1600 {
                return Err("Délai de capture dépassé".into());
            }
            return Ok(());
        }

        let now = Instant::now();
        let elapsed = now.duration_since(self.previous).as_secs_f32().min(0.12);
        self.previous = now;
        if !focused {
            self.accumulator = 0.;
            self.stop_attacking()?;
            self.movement_press = Steering::default();
            return Ok(());
        }
        self.accumulator += if self.check.is_some() || self.river_check.is_some() { game::TICK_MS as f32/1000. } else { elapsed };
        const STEP: f32 = game::TICK_MS as f32 / 1000.;
        while self.accumulator >= STEP {
            self.accumulator -= STEP;
            let tap = std::mem::take(&mut self.movement_press);
            let from=ground::horizontal(self.game.player.position);
            let mut manual=if movement == Steering::default() {tap} else {movement};
            if self.mouse_steer && (manual.forward != 0. || manual.side != 0.) {
                let desired = self.camera.yaw + std::f32::consts::PI;
                let delta = desired - self.game.player.yaw;
                let angle = delta.sin().atan2(delta.cos());
                if angle.abs()>0.0001 {
                    manual.turn = angle / (game::TURN_RATE.to_radians()*STEP);
                }
            }
            let following=self.trail.active();
            if manual == Steering::default() && following && self.trail.objective {
                if let Some(c)=&self.campaign {
                    if c.target()!=crossing::GATE && self.game.range()<86. {self.trail=Default::default();}
                }
            }
            if manual != Steering::default() {
                if following {log("Walk cancelled by movement key");}
                self.trail = Default::default();
                self.stop_attacking()?;
                self.game.step_manual(&self.terrain, manual, false)?;
                if !self.mouse_steer { self.camera.yaw += manual.turn * game::TURN_RATE.to_radians() * STEP; }
            } else if self.auto_attack.active {
                let hits = self.game.stats.player_hits;
                let swings = self.game.stats.player_attacks;
                self.trail_message = self.auto_attack.tick(&mut self.game, &self.terrain)?;
                if self.game.stats.player_attacks != swings {
                    log(&format!("Sword swing {} · clip {}", self.game.stats.player_attacks, self.warrior.playback(&self.game).clip));
                }
                if self.game.stats.player_hits != hits { log(&format!("Sword hit {}", self.game.stats.player_hits)); }
            } else {
                let motion = self.trail.movement(from);
                if following && !self.trail.active() { log(&format!("Walk finished at {from:?}")); }
                self.game.step(&self.terrain, Input { movement: motion, attack: false })?;
                if !self.trail.objective && self.trail.active() && !self.game.player.moving {
                    self.trail = Default::default();
                    self.trail_message = Some("Passage bloqué.".into());
                }
            }
            if !self.practice {
                if let Some(c)=&mut self.campaign {
                    if c.crossing(from,&mut self.game,&self.terrain)? {
                        self.auto_attack.cancel(&mut self.game)?;
                        log(&format!("Crossed into {} at {:?}", c.zone.label(),ground::horizontal(self.game.player.position)));
                    }
                }
            }
        }
        Ok(())
    }

    fn accept_capture(&mut self, ctx: &egui::Context) -> Result<bool, String> {
        let Some(smoke) = &mut self.smoke else {
            return Ok(false);
        };
        if !smoke.queued {
            return Ok(false);
        }
        let screenshot = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(png) = screenshot else {
            return Ok(false);
        };
        let rgba: Vec<u8> = png
            .pixels
            .iter()
            .flat_map(|pixel| pixel.to_array())
            .collect();
        image::save_buffer(
            smoke.dir.join(format!("{}.png", smoke.name())),
            &rgba,
            png.size[0] as u32,
            png.size[1] as u32,
            image::ColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
        smoke.record(&self.game, self.frame);
        let playback = self.warrior.playback(&self.game);
        if let Some(snapshot) = smoke.snapshots.last_mut() {
            snapshot["clip_15018"] = json!(playback.clip);
            snapshot["temps_source"] = json!(playback.time);
            snapshot["attaches_armes"] = json!(self.warrior.weapon_origins(&self.motion)?);
            snapshot["transition_weight"] = json!(self.motion.weight);
            snapshot["camera"] = json!([self.camera.target.to_vec(), vec![self.camera.yaw,self.camera.pitch,self.camera.distance]]);
        }
        if smoke.finished() {
            if smoke.reel {
                if smoke.directional { smoke.verify_direction()?; } else { smoke.verify_reel()?; }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return Ok(true);
            }
            let stats = &self.game.stats;
            let vitals = self.game.vitals();
            if stats.player_hits != 4
                || stats.out_of_range == 0
                || stats.enemy_hits == 0
                || stats.walking_ticks < 20
                || vitals.actors[1].health != 0
            {
                return Err("Le test de victoire a produit une trajectoire inattendue".into());
            }
            let (first, last) = (
                smoke.snapshots[0]["player"].clone(),
                smoke.snapshots[2]["player"].clone(),
            );
            if first == last {
                return Err("Le personnage n'a pas changé de position".into());
            }
            if smoke.snapshots[0]["clip_15018"] != 156
                || smoke.snapshots[1]["clip_15018"] != 156
                || smoke.snapshots[2]["clip_15018"] != 190
                || smoke.snapshots[3]["clip_15018"] != 132
                || smoke.snapshots[4]["clip_15018"] != 132
            {
                return Err("Clips du Guerrier inattendus dans la relecture".into());
            }
            let [rest, attack] = [0, 3].map(|index| smoke.snapshots[index]["attaches_armes"].as_array());
            let (rest, attack) = rest.zip(attack).ok_or("Contrôle des attaches absent")?;
            if rest.len() != 2 || attack.len() != 2 || rest.iter().zip(attack).any(|(a, b)| a == b) {
                return Err("Les deux attaches d’arme doivent suivre la frappe".into());
            }
            if !matches!(
                (rest[0][0].as_f64(), rest[1][0].as_f64()),
                (Some(sword), Some(shield)) if sword > 0. && shield < 0.
            ) {
                return Err("Les deux armes doivent être tenues par des mains opposées".into());
            }
            let report = json!({
                "driver":self.driver, "terrain_key":113021, "map_sha256":self.scene_sha,
                "personnage":{"squelette":15018,"apparence":"00100000","visage":17810,
                    "armure":"Ascalon","pieces":[40877,40879,40881,40883,40885],
                    "textures":self.warrior.texture_report(),
                    "armes":self.warrior.weapon_report()},
                "combat":"prototype",
                "outcome":"victory", "time_ms":self.game.now,
                "player_hp":vitals.actors[0].health, "enemy_hp":vitals.actors[1].health,
                "stats":{"distance":stats.player_distance,"walking_ticks":stats.walking_ticks,
                    "blocked_steps":stats.blocked_steps,"player_attacks":stats.player_attacks,
                    "player_hits":stats.player_hits,"enemy_attacks":stats.enemy_attacks,
                    "enemy_hits":stats.enemy_hits,"player_misses":stats.player_misses,
                    "dodges":stats.dodges,"out_of_range":stats.out_of_range},
                "captures":smoke.snapshots, "additional_assertions":smoke::terrain_and_combat(&self.terrain)?,
            });
            let bytes = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
            std::fs::write(smoke.dir.join("rapport.json"), bytes).map_err(|e| e.to_string())?;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        Ok(true)
    }

    fn hud(&mut self, ctx: &egui::Context) -> bool {
        let hp = self.game.vitals().actors;
        let mut action = false;
        egui::TopBottomPanel::top("journal").show(ctx, |ui| {
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui| {
                ui.heading(self.campaign.as_ref().map_or("Pre-Searing Ascalon", |c| c.zone.label()));
                ui.separator();
                ui.label("Warrior");
                ui.add(egui::ProgressBar::new(hp[0].health as f32 / 100.)
                    .desired_width(130.).fill(Color32::from_rgb(157, 57, 48))
                    .text(format!("{} / 100 Health", hp[0].health)));
                ui.label(format!("{} Energy", self.game.energy));
                if let Some(c) = &self.campaign {
                    let (xp, gold) = c.step.totals();
                    ui.label(format!("{xp} quest XP    {gold} gold"));
                }
            });
            if let Some(c) = &self.campaign {
                let target = ground::horizontal(self.game.enemy.position);
                let here = ground::horizontal(self.game.player.position);
                let [dx, dz] = ground::subtract(target, here);
                let bearing = if dx.abs() >= dz.abs() {
                    if dx >= 0. { "east" } else { "west" }
                } else if dz > 0. { "north" } else { "south" };
                ui.label(RichText::new(if self.practice { "Practice duel" } else { c.step.objective() }).strong());
                if !self.practice {
                    ui.small(c.step.journal());
                    if c.target() == crossing::GATE {ui.label("Cross the gate on foot");}
                    if let Some(msg) = &self.trail_message {ui.small(msg);}
                }
                if !self.practice && c.step != campaign::Step::Complete {
                    ui.label(format!("Objective marker   {bearing} · {:.0} scene units", dx.hypot(dz)));
                }
            }
            ui.add_space(4.);
        });
        egui::TopBottomPanel::bottom("controls").show(ctx, |ui| {
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                if self.game.peaceful {
                    if let Some(c) = &self.campaign {
                        if c.step == campaign::Step::Complete && c.zone == crossing::Zone::County {
                            action = ui.button("Practice with earned skills [F]").clicked();
                        } else {
                            action = ui.add_enabled(c.in_range(&self.game), egui::Button::new("Interact [F]")).clicked();
                        }
                    }
                } else {
                    let name = if self.campaign.is_some() && !self.practice { "River Skale Tad" } else { "Sparring target" };
                    ui.label(format!("{name}    {} HP", hp[self.game.selected+1].health));
                    if self.game.tads.is_some() {ui.label(format!("{}/3 defeated",self.game.kill_mask().count_ones()));}
                    if self.game.outcome == Outcome::Active {
                        if ui.button("Attack [Space]").clicked() { self.request_attack(); }
                        if self.auto_attack.active { ui.label("Attacking · Esc to cancel"); }
                        if self.game.enemy_impact.is_some() { ui.label("Incoming strike"); }
                    } else {
                        ui.label(if self.game.outcome == Outcome::Won { "Victory" } else { "Defeated" });
                        action = ui.button("Return to checkpoint [F]").clicked();
                    }
                }
                ui.separator();
                for i in 1..=8 {
                    let name = match (self.game.skills_earned, i) {
                        (true, 1) => "Frenzy", (true, 2) => "Healing Signet", _ => "—",
                    };
                    if ui.add_enabled(self.game.skills_earned && i <= 2,
                        egui::Button::new(format!("{i}  {name}"))).clicked() { self.game.use_slot(i); }
                }
            });
            if self.game.healing_until.is_some() { ui.label("Casting Healing Signet"); }
            if self.game.now < self.game.frenzy_until { ui.label("Frenzy active"); }
            ui.small("W/Z or ↑ forward · S or ↓ back · Q/D or ←/→ turn · A/E strafe · Right drag to steer · Left click to walk · G objective · Wheel to zoom · Esc exit");
            ui.add_space(4.);
        });
        action
    }

    fn request_attack(&mut self) {
        if self.auto_attack.begin(&self.game) {
            self.trail = Default::default();
            self.trail_message = None;
            log(&format!("Auto-attack requested at range {:.1}", self.game.range()));
        } else {
            self.trail_message = Some("Move closer to the target.".into());
        }
    }

    fn stop_attacking(&mut self) -> Result<(), String> {
        if self.auto_attack.active { log("Auto-attack cancelled"); }
        self.auto_attack.cancel(&mut self.game)
    }

    fn interact(&mut self) -> Result<(), String> {
        self.stop_attacking()?;
        let Some(c) = self.campaign.as_mut() else { return Ok(()); };
        self.trail=Default::default();
        let before = c.step;
        if self.game.outcome == Outcome::Lost || (self.practice && self.game.outcome == Outcome::Won) {
            c.reset_zone();
            self.game = c.restore(&self.terrain)?;
            self.practice = false;
        } else if c.step == campaign::Step::Complete && c.zone == crossing::Zone::County && !self.practice {
            self.game = Game::new(&self.terrain)?;
            self.game.skills_earned = true;
            self.practice = true;
        } else if c.interact(ground::horizontal(self.game.player.position))? {
            c.place_target(&mut self.game, &self.terrain)?;
        }
        log(&format!("Interact {before:?} -> {:?}, player {:?}, target {:?}, bearing {:.3}, camera {:.3}", c.step,
            ground::horizontal(self.game.player.position), c.target(), self.game.player.yaw.to_degrees(),
            (self.camera.yaw.to_degrees()+180.).rem_euclid(360.)));
        Ok(())
    }

    fn paint_world_input(&mut self,ctx:&egui::Context,painter:&egui::Painter,rect:egui::Rect) {
        use egui::{Align2,Color32,FontId,Pos2,Rect,Vec2};
        let project=|p| {
            let q=self.camera.project_point(p,rect.aspect_ratio()).ok()?;
            if !(0. ..=1.).contains(&q[2]) {return None;}
            let point=egui::pos2(rect.center().x+q[0]*rect.width()*0.5,rect.center().y-q[1]*rect.height()*0.5);
            rect.contains(point).then_some(point)
        };
        self.nameplates.clear();
        if let Some(group)=&self.game.tads {
            let state=self.game.vitals();
            for (id,tad) in group.iter().enumerate() {
                if !state.actors[id+1].alive() || self.game.peaceful {continue;}
                let [x,y,z]=tad.body.position;
                if ground::distance([x,z],ground::horizontal(self.game.player.position))>5020. {continue;}
                let Some(pos)=project([x,y+119.,z]) else {continue};
                let mut bounds=Rect::from_center_size(pos,Vec2::new(108.,19.));
                while self.nameplates.iter().any(|(_,b)|bounds.intersects(*b)) {bounds=bounds.translate(Vec2::new(0.,-21.));}
                if !rect.contains_rect(bounds) {continue;}
                let color=if self.game.selected==id {Color32::from_rgb(255,215,100)} else {Color32::from_rgb(255,143,128)};
                painter.rect_filled(bounds,3.,Color32::from_black_alpha(185));
                painter.text(bounds.center(),Align2::CENTER_CENTER,"River Skale Tad",FontId::proportional(14.),color);
                self.nameplates.push((id,bounds));
            }
        }
        if let Some(pos)=ctx.pointer_hover_pos() {
            let hostile=self.nameplates.iter().any(|(_,r)|r.contains(pos));
            ctx.set_cursor_icon(egui::CursorIcon::None);
            let overlay=ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip,egui::Id::new("GW cursor")));
            let px=1./ctx.pixels_per_point();
            overlay.image(self.pointer[usize::from(hostile)].id(),Rect::from_min_size(pos,Vec2::splat(32.*px)),
                Rect::from_min_max(Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
        }
    }

    fn update_game(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.frame += 1;
        let error = self.error.lock().map_err(|_| "Verrou d'erreur")?.clone();
        if let Some(error) = error {
            return Err(error);
        }
        let capture_frame = self.accept_capture(ctx)?;
        let reset_button = self.hud(ctx);
        let panel = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            let (rect,response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
            (rect,response,ui.painter().clone())
        }).inner;
        let (rect,response,painter) = panel;
        if self.smoke.is_none() {
            ctx.input(|i| {
                if i.pointer.button_pressed(egui::PointerButton::Secondary) {
                    self.mouse_steer = i.pointer.interact_pos().is_some_and(|p|rect.contains(p));
                }
                self.mouse_steer &= i.focused && i.pointer.secondary_down();
                if self.mouse_steer {
                    let drag = i.pointer.delta();
                    if !i.pointer.button_pressed(egui::PointerButton::Secondary) {
                        self.camera.yaw = (self.camera.yaw+drag.x*0.005).rem_euclid(std::f32::consts::TAU);
                        self.camera.pitch = (self.camera.pitch+drag.y*0.004).clamp(0.24,1.18);
                    }
                }
            });
            if response.clicked_by(egui::PointerButton::Primary) && !self.mouse_steer {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some((id,_)) = self.nameplates.iter().find(|(_,r)|r.contains(pos)) {
                        let id = *id;
                        if self.game.select_tad(id)? {
                            self.auto_attack=Default::default();
                            self.request_attack();
                            log(&format!("Clicked River Skale Tad {}",id+1));
                        }
                    } else {
                    self.stop_attacking()?;
                    let ndc = [2.*(pos.x-rect.left())/rect.width()-1.,1.-2.*(pos.y-rect.top())/rect.height()];
                    let (eye,ray) = self.camera.screen_ray(ndc,rect.aspect_ratio())?;
                    if let Some(target) = self.terrain.pick_ground(eye,ray,self.camera.far) {
                        let from = ground::horizontal(self.game.player.position);
                        match trail::Trail::to_ground(&self.terrain,from,target) {
                            Ok(route) => {
                                self.trail = route;
                                self.ground_mark = self.terrain.point(target).map(|p|(p,self.game.now));
                                self.trail_message = None;
                                log(&format!("Ground destination {target:?} from {from:?}"));
                            }
                            Err(e) => { self.trail_message = Some(e); }
                        }
                    }
                }
            }
            }
            if response.hovered() {
                let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
                self.camera.distance = (self.camera.distance*(-scroll*0.002).exp()).clamp(375.,1250.);
            }
        }
        let (input, taps, attack, reset, quit, focused) = ctx.input(|i| {
            let movement = |pressed: bool| {
                let active = |keys: &[egui::Key]| {
                    keys.iter().any(|key| {
                        if pressed {
                            i.key_pressed(*key)
                        } else {
                            i.key_down(*key)
                        }
                    }) as u32 as f32
                };
                use egui::Key::*;
                let turn_keys = active(&[D, ArrowRight]) - active(&[Q, ArrowLeft]);
                let mouse_steer = self.mouse_steer;
                Steering {
                    side: (active(&[E]) - active(&[A]) + if mouse_steer {turn_keys} else {0.}).clamp(-1.,1.),
                    forward: active(&[Z,W,ArrowUp]) - active(&[S,ArrowDown]),
                    turn: if mouse_steer {0.} else {turn_keys},
                }
            };
            (
                movement(false),
                movement(true),
                i.events.iter().any(|e|matches!(e,egui::Event::Key { key:egui::Key::Space, pressed:true, repeat:false, .. })),
                i.key_pressed(egui::Key::F),
                i.events.iter().any(|e|matches!(e,egui::Event::Key { key:egui::Key::Escape, pressed:true, repeat:false, .. })),
                i.focused,
            )
        });
        // Keyboard translation uses the Warrior's heading even after orbiting.
        if self.smoke.is_none() {
            if ctx.input(|i|i.key_pressed(egui::Key::Tab)) && self.game.tads.is_some() {
                for shift in 1..=3 {
                    let id=(self.game.selected+shift)%3;
                    if id!=self.game.selected && self.game.select_tad(id)? {
                        self.auto_attack=Default::default();
                        self.trail=Default::default();
                        break;
                    }
                }
            }
            if attack && !self.game.peaceful && self.game.outcome == Outcome::Active {
                self.request_attack();
            }
            if !self.practice && ctx.input(|i|i.key_pressed(egui::Key::G)) {
                self.stop_attacking()?;
                if let Some(c)=&self.campaign {
                    match c.trail(&self.terrain,ground::horizontal(self.game.player.position)) {
                        Ok(trail)=>{log("Walk requested");self.trail=trail;self.trail_message=None;},
                        Err(e)=>{log(&e);self.trail_message=Some(e);}
                    }
                }
            }
            if taps != Steering::default() {
                self.movement_press = taps;
            }
            if quit {
                if self.auto_attack.active { self.stop_attacking()?; }
                else { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            }
            if reset || reset_button {
                self.interact()?;
                self.movement_press = Steering::default();
                self.accumulator = 0.;
            }
        }
        if self.smoke.is_none() {
            for (slot, key) in [(1, egui::Key::Num1), (2, egui::Key::Num2)] {
                if ctx.input(|i| i.key_pressed(key)) { self.game.use_slot(slot); }
            }
        }
        if !capture_frame {
            self.tick(input, focused, ctx)?;
        }
        if let Some(c) = &mut self.campaign {
            if c.step == campaign::Step::Fight && !self.practice {
                c.finish_fight(&self.game)?;
                if c.step == campaign::Step::Return {c.place_target(&mut self.game, &self.terrain)?;}
            }
        }
        let [x, y, z] = self.game.player.position;
        if !self.smoke.as_ref().is_some_and(|s| s.directional) { self.camera.target = [x, y + 85., z]; }
        let hide_actor = !self.practice && self.campaign.as_ref().is_some_and(|c| c.target()==crossing::GATE);
        if self.ground_mark.is_some_and(|(_,t)|self.drawables.marker.expired(self.game.now.saturating_sub(t))) {self.ground_mark=None;}
        let models = self.drawables.models(&self.game, &self.terrain, hide_actor,self.ground_mark);
        self.renderer
            .lock()
            .map_err(|_| "Verrou OpenGL")?
            .update_models(self.drawables.start, &models)?;
        let skinned = self.warrior.animated_frame(&mut self.motion,&self.game)?;
        let first_mesh = self.warrior.first_mesh();
        let model = warrior::transform(&self.game);

        {
                let renderer = self.renderer.clone();
                let error = self.error.clone();
                let mut camera = self.camera;
                if self.smoke.as_ref().is_some_and(Smoke::face_preview) {
                    camera.yaw = self.game.player.yaw + 0.55;
                    camera.pitch = 0.10;
                    camera.distance = 240.;
                    camera.target[1] += 34.;
                }
                painter.add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                        let vp = info.viewport_in_pixels();
                        let settings = RenderSettings {
                            lighting: true,
                            fog_density: 0.000055,
                            fog_color: [0.48, 0.62, 0.72],
                            ..RenderSettings::default()
                        };
                        let result = renderer
                            .lock()
                            .map_err(|_| "Verrou OpenGL".to_owned())
                            .and_then(|mut r| {
                                r.update_skinned(painter.gl(), first_mesh, &skinned, model)?;
                                r.render(
                                    painter.gl(),
                                    &camera,
                                    [vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px],
                                    &settings,
                                )
                            });
                        if let Err(message) = result {
                            if let Ok(mut slot) = error.lock() {
                                *slot = Some(message);
                            }
                        }
                    })),
                });
        }
        self.paint_world_input(ctx,&painter,rect);
        if let (Some(check),Some(c))=(&mut self.river_check,&self.campaign) {
            if check.observe(ctx,self.frame,&self.game,c,&self.nameplates,self.auto_attack.active,self.camera.yaw)? {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some(check) = &mut self.check {
            if check.observe(ctx,self.frame,self.ground_mark.is_some(), rect, &self.camera, &self.terrain, &self.game, self.trail.active())? {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        ctx.request_repaint();
        Ok(())
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(check) = &self.check {check.input(self.frame+1,input);}
        if let Some(check) = &mut self.river_check {check.input(input);}
    }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Err(message) = self.update_game(ctx) {
            log(&message);
            if let Ok(mut slot) = self.error.lock() {
                *slot = Some(message);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        if self.smoke.is_none() {
            log(&format!(
                "Fin de partie / {:?} / distance {:.2} / actions hors portée {}",
                self.game.outcome, self.game.stats.player_distance, self.game.stats.out_of_range
            ));
        }
        if let Some(gl) = gl {
            if let Ok(mut renderer) = self.renderer.lock() {
                renderer.destroy(gl);
            }
        }
    }
}

fn run() -> Result<(), String> {
    let options = Options::read()?;
    let mut scene = shared_terrain::load_scene(&options.map)
        .map_err(|e| format!("Carte {} : {e}", options.map.display()))?;
    shared_terrain::attach_ground_atlas(&mut scene, &options.map.with_file_name("ground-113021.png"))?;
    let mut terrain = Terrain::from_scene(&scene)?;
    let nav=landmarks::attach(&mut scene, &options.map)?;
    if options.smoke.is_none() && !options.self_check {terrain.navigation=Some(nav);}
    let drawables = Drawables::add_to(&mut scene)?;
    let warrior = Warrior::load(
        &options.warrior,
        &options.armor,
        &options.textures,
        &options.weapons,
        &options.weapon_textures,
        &mut scene,
    )?;
    if options.journey_check { return campaign::check_journey(&terrain, &options.profile); }
    if options.self_check {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"practice":smoke::terrain_and_combat(&terrain)?,
                "animation":warrior.motion_check()?, "full_body_back":warrior.check_back_pose(&terrain)?, "footwork":warrior.footwork_report()?})).unwrap()
        );
        return Ok(());
    }
    let smoke = options.smoke.map(|dir| Smoke::new(dir,options.motion_reel,options.direction_reel)).transpose()?;
    let campaign = if smoke.is_none() { Some(campaign::Campaign::open(&options.profile)?) } else { None };
    let error = Arc::new(Mutex::new(None));
    let init_error = error.clone();
    let window = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280., 780.])
            .with_min_inner_size([820., 520.]),
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        multisampling: 0,
        ..Default::default()
    };
    eframe::run_native(
        "Guild Wars · Pre-Searing Warrior · reconstruction playtest",
        window,
        Box::new(move |cc| {
            Ok(Box::new(App::new(
                cc, scene, terrain, drawables, warrior, smoke, init_error, campaign, options.controls_check, options.river_check,
            )?))
        }),
    )
    .map_err(|e| e.to_string())?;
    let result = error.lock().map_err(|_| "Verrou d'erreur")?.take();
    result.map_or(Ok(()), Err)
}

fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        log(&message);
        std::process::exit(2);
    }
}
