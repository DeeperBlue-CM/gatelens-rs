use crate::game::{Game, Outcome};
use crate::crossing::{Zone, WARRIOR_ENTRY, ENTRY_BEARING_DEG, TOWN_CRIER, TYDUS, GATE, VAN, SKALE, CITY_SIDE, COUNTY_SIDE};
use crate::ground::{distance, horizontal, Plane, Terrain};
use std::{fs, io::ErrorKind, path::{Path, PathBuf}};

const TALK_RANGE: f32 = 125.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step { Crier, Message, Briefing, Gate, Preparations, Training, Fight, Return, Complete }
use Step::*;
const STEPS: [Step; 9] = [Crier, Message, Briefing, Gate, Preparations, Training, Fight, Return, Complete];

impl Step {
    pub fn objective(self) -> &'static str {
        match self {
            Crier => "Speak to the Town Crier", Message => "Deliver the message to Sir Tydus",
            Briefing => "Ask Sir Tydus about War Preparations", Gate => "Walk through the gate to Lakeside County",
            Preparations => "Report to Van the Warrior", Training => "Accept Warrior Test from Van",
            Fight => "Defeat the three River Skale Tads at the river",
            Return => "Return to Van for your reward", Complete => "Warrior Test complete",
        }
    }
    pub fn target(self) -> Plane {
        match self {
            Crier => TOWN_CRIER, Message | Briefing => TYDUS, Gate => GATE,
            Preparations | Training | Return | Complete => VAN, Fight => SKALE,
        }
    }
    pub fn journal(self) -> &'static str {
        match self {
            Crier => "Message from a Friend · The Town Crier has news for you.",
            Message => "Message from a Friend · Sir Tydus is waiting near the Academy.",
            Briefing => "Message delivered · 100 XP and 10 gold received.",
            Gate => "War Preparations · Your profession trainer is outside the city.",
            Preparations => "War Preparations · Find Van on the Lakeside County side.",
            Training => "War Preparations complete · 250 XP received. Van has a field test for you.",
            Fight => "Warrior Test · Clear the three River Skale Tads before returning to Van.",
            Return => "Warrior Test · The encounter is clear. Speak to Van to collect your reward.",
            Complete => "500 XP received · Frenzy and Healing Signet learned.",
        }
    }
    pub fn totals(self) -> (u32, u32) {
        match self {
            Crier | Message => (0, 0), Briefing | Gate | Preparations => (100, 10),
            Training | Fight | Return => (350, 10), Complete => (850, 10),
        }
    }
    fn checkpoint(self) -> Plane {
        match self {
            Crier => WARRIOR_ENTRY, Message => TOWN_CRIER, Briefing | Gate => TYDUS, Preparations => COUNTY_SIDE,
            Training | Fight | Complete => VAN, Return => SKALE,
        }
    }
}

pub struct Campaign { pub step: Step, pub zone: Zone, pub kills: u8, directory: PathBuf }
impl Step {
    fn zone(self) -> Zone { if (self as usize) <= Gate as usize {Zone::City} else {Zone::County} }
}
impl Campaign {
    pub fn open(profile: &Path) -> Result<Self, String> {
        let directory = profile.join("classic-warrior-v1");
        fs::create_dir_all(&directory).map_err(|e| format!("Open character profile: {e}"))?;
        let mut steps = vec![false; STEPS.len()];
        for entry in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            let index = (1..STEPS.len()).find(|i| name.to_str() == Some(&format!("checkpoint-{i}")))
                .ok_or_else(|| format!("Unrecognized save entry {name:?}"))?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {return Err("Invalid save marker".into());}
            steps[index] = true;
        }
        let last = steps.iter().rposition(|done| *done).unwrap_or(0);
        if steps[1..=last].contains(&false) {return Err("Missing earlier quest checkpoint".into());}
        let mut kills = 0;
        for i in 0..3 {
            if directory.join(format!("checkpoint-6/tad-{i}")).is_dir() {kills |= 1<<i;}
        }
        Ok(Self {step: STEPS[last], zone: STEPS[last].zone(), kills, directory})
    }
    fn advance(&mut self) -> Result<(), String> {
        let next = self.step as usize + 1;
        let step = *STEPS.get(next).ok_or("Quest already complete")?;
        // Creating a directory is an atomic, idempotent commit on Windows.
        // XP, gold and unlocks are a projection of this durable quest prefix.
        let path = self.directory.join(format!("checkpoint-{next}"));
        match fs::create_dir(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && path.is_dir() => (),
            Err(e) => return Err(format!("Save quest progress: {e}")),
        }
        self.step = step;
        Ok(())
    }
    pub fn interact(&mut self, player: Plane) -> Result<bool, String> {
        if self.zone != self.step.zone() || matches!(self.step, Gate | Fight | Complete) || distance(self.step.target(), player) > TALK_RANGE {
            return Ok(false);
        }
        self.advance()?;
        Ok(true)
    }
    pub fn finish_fight(&mut self, game: &Game) -> Result<(), String> {
        if self.zone != Zone::County || self.step != Fight || game.tads.is_none() {return Ok(());}
        let dead = game.kill_mask();
        for i in 0..3 {
            if dead & !self.kills & (1<<i) == 0 {continue;}
            fs::create_dir_all(self.directory.join(format!("checkpoint-6/tad-{i}"))).map_err(|e|e.to_string())?;
            self.kills |= 1<<i;
        }
        if self.kills == 7 && game.outcome == Outcome::Won {self.advance()?;}
        Ok(())
    }
    pub fn restore(&self, terrain: &Terrain) -> Result<Game, String> {
        let mut game = Game::new(terrain)?;
        game.campaign=true;
        let mut checkpoint = self.step.checkpoint();
        if checkpoint == self.step.target() { checkpoint[0] -= 92.; }
        if !terrain.can_step(checkpoint,checkpoint) {return Err(format!("Quest checkpoint off navigation at {checkpoint:?}")); }
        game.player.position = terrain.point(checkpoint).ok_or("Checkpoint outside terrain")?;
        if self.step == Crier {
            game.player.yaw = ENTRY_BEARING_DEG.to_radians();
            game.player.display_yaw = game.player.yaw;
        }
        self.place_target(&mut game, terrain)?;
        Ok(game)
    }
    pub fn place_target(&self, game: &mut Game, terrain: &Terrain) -> Result<(), String> {
        game.peaceful = self.step != Fight || self.zone != self.step.zone();
        game.enemy.position = terrain.point(self.target()).ok_or("Missing objective ground")?;
        game.skills_earned = self.step == Complete;
        game.outcome = Outcome::Active;
        if self.step == Fight && !game.peaceful {
            game.river_encounter(terrain,self.kills)?;
        } else {
            game.tads = None;
            game.selected = 0;
            game.enemy_impact = None;
        }
        Ok(())
    }
    pub fn reset_zone(&mut self) {self.zone=self.step.zone();}
    pub fn target(&self) -> Plane {
        if self.zone != self.step.zone() {GATE} else {self.step.target()}
    }
    pub fn crossing(&mut self, from: Plane, game: &mut Game, terrain: &Terrain) -> Result<bool, String> {
        let Some(next) = self.zone.crossed(from,horizontal(game.player.position)) else {return Ok(false);};
        if self.step == Gate && next == Zone::County {self.advance()?;}
        self.zone = next;
        self.place_target(game,terrain)?;
        Ok(true)
    }
    pub fn trail(&self, terrain: &Terrain, here: Plane) -> Result<crate::trail::Trail,String> {
        let points = if self.target() == GATE {
            match self.zone {Zone::City=>vec![CITY_SIDE,COUNTY_SIDE],Zone::County=>vec![COUNTY_SIDE,CITY_SIDE]}
        } else {vec![self.target()]};
        let mut path=Vec::new();
        let mut from=here;
        for to in points { path.extend(crate::trail::find(terrain,from,to)?); from=to; }
        Ok(crate::trail::Trail::from_points(path))
    }
    pub fn in_range(&self, game: &Game) -> bool {
        self.zone == self.step.zone() && self.step != Gate && distance(self.target(), horizontal(game.player.position)) <= TALK_RANGE
    }
}

pub fn check_journey(terrain: &Terrain, profile: &Path) -> Result<(), String> {
    use crate::game::Input;
    // Reserve a fresh directory so a verification run cannot advance a player's save.
    fs::create_dir(profile).map_err(|e| format!("Journey check needs a new profile directory: {e}"))?;
    let mut campaign = Campaign::open(profile)?;
    let mut game = campaign.restore(terrain)?;
    let opening = horizontal(game.player.position);
    let bearing = game.player.yaw.to_degrees();
    if opening != WARRIOR_ENTRY || (bearing - ENTRY_BEARING_DEG).abs() > 0.01
        || campaign.zone != Zone::City || game.now != 0 || campaign.in_range(&game) {
        return Err("Fresh Warrior placement, orientation or initial quest range differs".into());
    }
    let mut trace = Vec::new();
    let mut attack_start_range = 0.;
    for expected in STEPS {
        if expected != campaign.step { return Err("Unexpected quest transition".into()); }
        trace.push(format!("{expected:?}"));
        let restored = Campaign::open(profile)?;
        let _resume=restored.restore(terrain)?;
        if restored.step != expected { return Err("Checkpoint did not survive reopen".into()); }
        if expected == Complete { break; }
        if game.use_slot(1) || campaign.interact([-1000., 0.])? {return Err("Early skill or distant interaction accepted".into());}
        let mut trail=campaign.trail(terrain,horizontal(game.player.position))?;
        if expected == Fight {
            let mut action = crate::auto_attack::AutoAttack::default();
            if action.begin(&game) {return Err("Acquired unseen foe from the trainer".into());}
            for _ in 0..6000 {
                if game.range() < 1100. {break;}
                let movement = trail.movement(horizontal(game.player.position));
                game.step(terrain, Input { movement, attack: false })?;
            }
            attack_start_range = game.range();
            // Switch off a wounded live target, then kill the three in a different order.
            for (phase, target) in [0,2,1,0].into_iter().enumerate() {
                if !game.select_tad(target)? || !action.begin(&game) {return Err("Visible target unavailable".into());}
                for _ in 0..6000 {
                    if let Some(reason) = action.tick(&mut game, terrain)? {return Err(reason);}
                    if !action.active || (phase==0 && game.stats.player_hits==1) {break;}
                }
                if phase == 0 {action.cancel(&mut game)?;}
                campaign.finish_fight(&game)?;
                if phase < 3 {
                    if campaign.step != Fight || campaign.interact(VAN)? || game.skills_earned || campaign.step.totals()!=(350,10) {
                        return Err("Van offered an early reward".into());
                    }
                    let reload=Campaign::open(profile)?;
                    if reload.restore(terrain)?.kill_mask()!=game.kill_mask() || reload.kills.count_ones()!=phase as u32 {
                        return Err("River kills lost on reload".into());
                    }
                }
            }
            if attack_start_range <= crate::game::ATTACK_RANGE || game.stats.player_hits < 2 {
                return Err("One attack command did not approach and chain sword strikes".into());
            }
            campaign.finish_fight(&game)?;
        } else {
            for _ in 0..6000 {
                if campaign.in_range(&game) {break;}
                let from=horizontal(game.player.position);
                let movement=trail.movement(from);
                game.step(terrain, Input {movement, attack: false})?;
                if campaign.crossing(from,&mut game,terrain)? && expected==Gate {break;}
            }
            if expected==Gate {
                if campaign.zone!=Zone::County || campaign.step!=Preparations {return Err("Failed walk-through".into());}
            } else if !campaign.interact(horizontal(game.player.position))? { return Err(format!("Unreachable {expected:?} at {:?}",game.player.position)); }
        }
        if expected == Fight && campaign.step != Return {return Err(format!("Fight failed at {:?}, target {:?}, {:?}",game.player.position,game.enemy.position,game.outcome));}
        campaign.place_target(&mut game, terrain)?;
    }
    let mut resumed = Campaign::open(profile)?;
    let mut player = resumed.restore(terrain)?;
    if resumed.step != Complete || resumed.step.totals() != (850, 10)
        || resumed.interact(VAN)? || !player.use_slot(1) || player.energy != 15
        || player.use_slot(1) || !player.use_slot(2) || player.use_slot(3) {
        return Err("Final reward, duplicate claim or skill bar check failed".into());
    }
    for _ in 0..100 { player.step(terrain, Input::default())?; }
    if player.healing_until.is_some() || player.heal_ready <= player.now {
        return Err("Healing Signet failed to complete or recharge".into());
    }
    let report = serde_json::json!({"steps":trace, "transition":"148 to 146 by movement", "gate":GATE, "opening_position":opening, "opening_bearing_deg_east_of_north":bearing, "terrain_key":113021, "quest_xp":850,
        "gold":10, "earned":["Frenzy","Healing Signet"], "empty_slots":6, "combat_hits":game.stats.player_hits, "unseen_target_rejected":true, "tad_selection_order":[1,3,2,1], "reward_denied_after_kills":[0,1,2], "partial_kills_reopened":true, "final_kill_mask":campaign.kills, "initial_attack_range":attack_start_range,
        "walked_scene_units":game.stats.player_distance, "save_reopened_each_step":true,
        "distant_interactions_rejected":true, "duplicate_reward_rejected":true});
    fs::write(profile.join("journey-check.json"), serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    println!("{report}");
    Ok(())
}
