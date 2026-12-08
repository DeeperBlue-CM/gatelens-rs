//! Local prototype rules. Positions and combat are independent of the renderer.
use crate::combat::{
    Actor, Command, Effect, Engine, EventKind, Provenance, Skill, State, TargetRule,
};
use crate::ground::{self, Plane, Point, Terrain, BODY_RADIUS};

pub const TICK_MS: u64 = 20;
pub const PLAYER_START: Plane = [7008., 17856.];
pub const ENEMY_START: Plane = [8050., 17856.];
pub const ATTACK_RANGE: f32 = 182.;
pub const SWORD_INTERVAL_MS: u64 = 1330;
pub const FRENZY_SWORD_INTERVAL_MS: u64 = 891;
pub const ENEMY_WINDUP: u64 = 660;
const ENEMY_REACH: f32 = 150.;
const PRACTICE_ARENA: [f32; 4] = [6460., 8650., 17300., 18450.];
pub const PLAYER_SPEED: f32 = 288.;
const ENEMY_SPEED: f32 = 205.;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Steering {
    pub side: f32,
    pub forward: f32,
    pub turn: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gait {
    #[default]
    Forward,
    Left,
    Right,
    Back,
    PivotLeft,
    PivotRight,
    ForwardLeft,
    ForwardRight,
    BackLeft,
    BackRight,
}

// Provisional calibration against planted boot motion in the Warrior bank.
pub const TURN_RATE: f32 = 150.;
pub const BACK_SPEED: f32 = 84.;
pub const BACK_SPEED_RATIO: f32 = BACK_SPEED / PLAYER_SPEED;
pub const STRAFE_SPEED_RATIO: f32 = 0.75;

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub movement: Plane,
    pub attack: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Active,
    Won,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Objective,
    OutOfRange,
    Charging,
    Recharging,
    Missed,
    EnemyStrike,
    Dodge,
    Hit,
    Blocked,
}
impl Notice {
    pub fn text(self) -> &'static str {
        match self {
            Self::Objective => "Approchez de la sentinelle.",
            Self::OutOfRange => "La sentinelle est hors de portée.",
            Self::Charging => "Frappe en cours…",
            Self::Recharging => "La frappe se recharge.",
            Self::Missed => "Frappe manquée.",
            Self::EnemyStrike => "La sentinelle arme son coup. Reculez !",
            Self::Dodge => "Coup esquivé.",
            Self::Hit => "Coup porté.",
            Self::Blocked => "Passage bloqué par le relief ou la limite de l’arène.",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Fighter {
    pub position: Point,
    pub yaw: f32,
    pub display_yaw: f32,
    pub moving: bool,
    pub gait: f32,
    pub stride: f32,
    pub distance_travelled: f64,
    pub direction: Gait,
    pub gait_travel: f64,
    pub swing_start: Option<u64>,
    pub hurt_at: Option<u64>,
}

impl Fighter {
    fn at(position: Point, forward: Plane) -> Self {
        Self {
            position,
            yaw: forward[0].atan2(forward[1]),
            display_yaw: forward[0].atan2(forward[1]),
            moving: false,
            gait: 0.,
            stride: 0.,
            distance_travelled: 0.,
            direction: Gait::Forward,
            gait_travel: 0.,
            swing_start: None,
            hurt_at: None,
        }
    }

    pub fn swing(&self, now: u64, duration: u64) -> Option<f32> {
        let elapsed = now.saturating_sub(self.swing_start?);
        (elapsed < duration).then(|| elapsed as f32 / duration as f32)
    }
}

#[derive(Default)]
pub struct Stats {
    pub player_distance: f32,
    pub walking_ticks: u64,
    pub blocked_steps: u64,
    pub player_attacks: u32,
    pub player_hits: u32,
    pub enemy_attacks: u32,
    pub enemy_hits: u32,
    pub player_misses: u32,
    pub dodges: u32,
    pub out_of_range: u32,
}

#[derive(Clone, Copy)]
pub struct Tad {
    pub body: Fighter,
    engaged: bool,
    ready: u64,
    impact: Option<u64>,
}

pub struct Game {
    pub tads: Option<[Tad; 3]>,
    pub selected: usize,
    pub player: Fighter,
    pub enemy: Fighter,
    pub now: u64,
    pub outcome: Outcome,
    pub notice: Notice,
    pub stats: Stats,
    pub enemy_impact: Option<u64>,
    pub peaceful: bool,
    pub campaign: bool,
    pub skills_earned: bool,
    pub energy: u8,
    pub frenzy_until: u64,
    pub swing_interval_ms: u64,
    pub frenzy_ready: u64,
    pub heal_ready: u64,
    pub healing_until: Option<u64>,
    aggro: bool,
    enemy_ready: u64,
    notice_until: u64,
    combat: Engine,
}

impl Game {
    pub fn new(terrain: &Terrain) -> Result<Self, String> {
        let spawn = |at| {
            if !terrain.ground_step(at, at) {
                return Err("Le point de départ traverse une pente interdite");
            }
            terrain.point(at).ok_or("Point de départ hors du terrain")
        };
        let actors = [
            Actor {
                health: 100,
                max_health: 100,
                energy: 0,
                max_energy: 0,
                team: 0,
            },
            Actor {
                health: 100,
                max_health: 100,
                energy: 0,
                max_energy: 0,
                team: 1,
            },
        ];
        let attack = Skill {
            energy_cost: 0,
            activation_ms: SWORD_INTERVAL_MS / 2,
            recharge_ms: SWORD_INTERVAL_MS - SWORD_INTERVAL_MS / 2,
            effect: Effect::Damage(26),
            target_rule: TargetRule::Foe,
            provenance: Provenance::Synthetic,
        };
        Ok(Self {
            tads: None, selected: 0,
            player: Fighter::at(
                spawn(PLAYER_START)?,
                ground::direction(PLAYER_START, ENEMY_START),
            ),
            enemy: Fighter::at(
                spawn(ENEMY_START)?,
                ground::direction(ENEMY_START, PLAYER_START),
            ),
            now: 0,
            outcome: Outcome::Active,
            notice: Notice::Objective,
            stats: Stats::default(),
            enemy_impact: None,
            peaceful: false,
            campaign: false,
            skills_earned: false,
            energy: 20,
            frenzy_until: 0,
            swing_interval_ms: SWORD_INTERVAL_MS,
            frenzy_ready: 0,
            heal_ready: 0,
            healing_until: None,
            aggro: false,
            enemy_ready: 0,
            notice_until: 0,
            combat: Engine::new(&actors, &[attack, Skill {
                activation_ms: FRENZY_SWORD_INTERVAL_MS / 2,
                recharge_ms: FRENZY_SWORD_INTERVAL_MS - FRENZY_SWORD_INTERVAL_MS / 2,
                ..attack
            }])
                .map_err(|e| e.to_string())?,
        })
    }

    pub fn river_encounter(&mut self, terrain: &Terrain, dead: u8) -> Result<(), String> {
        let [x,z] = crate::crossing::SKALE;
        let mut group = [Tad { body: self.enemy, engaged: false, ready: 0, impact: None }; 3];
        let mut actors = [self.vitals().actors[0]; 4];
        for (i, offset) in [[0.,0.], [156.,90.], [-150.,105.]].into_iter().enumerate() {
            let at = [x+offset[0], z+offset[1]];
            if !terrain.can_step(at,at) {return Err(format!("Unwalkable tad placement {i} {at:?}"));}
            let point = terrain.point(at).ok_or("Tad outside terrain")?;
            group[i].body = Fighter::at(point, [0.,1.]);
            actors[i+1] = Actor {health:if dead & (1<<i) == 0 {46} else {0},
                max_health:46, energy:0, max_energy:0, team:1};
        }
        let skills = [0,1].map(|i| self.combat.skill(i).unwrap());
        self.combat = Engine::new(&actors, &skills).map_err(|e|e.to_string())?;
        self.tads = Some(group);
        self.selected = (0..3).find(|i| dead & (1<<i)==0).unwrap_or(0);
        self.enemy = group[self.selected].body;
        self.outcome = if dead == 7 {Outcome::Won} else {Outcome::Active};
        Ok(())
    }

    pub fn select_tad(&mut self, i: usize) -> Result<bool, String> {
        let Some(group) = &self.tads else {return Ok(false)};
        if i >= group.len() || !self.vitals().actors[i+1].alive() || self.peaceful {return Ok(false);}
        let body = group[i].body;
        if self.selected != i {self.cancel_sword()?;}
        self.selected = i;
        self.enemy = body;
        Ok(true)
    }

    pub fn kill_mask(&self) -> u8 {
        if self.tads.is_none() {return 0;}
        let actors = self.vitals().actors;
        (0..3).fold(0, |mask, i| mask | (u8::from(!actors[i+1].alive()) << i))
    }

    fn step_tads(&mut self, terrain: &Terrain, here: Plane) -> Result<(),String> {
        let vitals = self.vitals();
        let mut damage = 0;
        let group = self.tads.as_mut().expect("river encounter");
        for (i,tad) in group.iter_mut().enumerate() {
            if !vitals.actors[i+1].alive() {continue;}
            let pos = ground::horizontal(tad.body.position);
            let dist = ground::distance(pos,here);
            tad.engaged |= dist <= 530.;
            if !tad.engaged {continue;}
            // Separate approaches keep the three bodies and nameplates distinct.
            let approach = [[0.,90.],[78.,-45.],[-78.,-45.]][i];
            let dest = ground::add(here,approach);
            if tad.impact.is_none() && ground::distance(pos,dest) > 12. {
                move_fighter(terrain,&mut tad.body,ground::direction(pos,dest),ENEMY_SPEED,true,here);
            }
            turn_toward(&mut tad.body, here);
            if let Some(at) = tad.impact {
                if self.now >= at {
                    tad.impact = None;
                    tad.ready = self.now + 1800;
                    if dist <= ENEMY_REACH && (self.player.position[1]-tad.body.position[1]).abs()<80. {
                        damage += 5;
                        self.stats.enemy_hits += 1;
                    }
                }
            } else if self.now >= tad.ready && dist <= 128. {
                tad.body.swing_start = Some(self.now);
                tad.impact = Some(self.now + ENEMY_WINDUP);
                self.stats.enemy_attacks += 1;
            }
        }
        self.enemy = group[self.selected].body;
        self.enemy_impact = group[self.selected].impact;
        if damage > 0 {
            self.apply(Command::Damage {target:0, amount:damage})?;
            self.player.hurt_at = Some(self.now);
            if !self.vitals().actors[0].alive() {self.outcome = Outcome::Lost;}
        }
        Ok(())
    }

    pub fn vitals(&self) -> State {
        self.combat.state()
    }

    pub fn in_sword_range(&self) -> bool {
        self.range() <= ATTACK_RANGE && (self.player.position[1] - self.enemy.position[1]).abs() < 80.
    }

    pub fn cancel_sword(&mut self) -> Result<(), String> {
        if self.combat.state().pending.is_some() {
            self.apply(Command::AdvanceTo(self.now))?;
            self.apply(Command::Interrupt)?;
        }
        self.player.swing_start = None;
        Ok(())
    }

    pub fn next_attack_ready(&self) -> u64 {
        self.vitals().ready_ms.into_iter().max().unwrap_or(0)
    }

    pub fn use_slot(&mut self, slot: usize) -> bool {
        if !self.skills_earned || self.outcome != Outcome::Active || self.healing_until.is_some()
            || self.vitals().pending.is_some() {return false;}
        match slot {
            1 if self.now >= self.frenzy_ready && self.energy >= 5 => {
                self.energy -= 5;
                self.frenzy_until = self.now + 8000;
                self.frenzy_ready = self.now + 4000;
            }
            2 if self.now >= self.heal_ready => { self.healing_until = Some(self.now + 2000); }
            _ => return false,
        }
        true
    }

    pub fn range(&self) -> f32 {
        ground::distance(
            ground::horizontal(self.player.position),
            ground::horizontal(self.enemy.position),
        )
    }

    fn feedback(&mut self, notice: Notice) {
        self.notice = notice;
        self.notice_until = self.now + 1300;
    }

    fn apply(&mut self, command: Command) -> Result<(), String> {
        self.combat
            .apply(command)
            .map_err(|e| format!("Combat : {e}"))?;
        Ok(())
    }

    pub fn step(&mut self, terrain: &Terrain, input: Input) -> Result<(), String> {
        self.advance(terrain, input, None)
    }

    pub fn step_manual(&mut self, terrain: &Terrain, steering: Steering, attack: bool) -> Result<(), String> {
        let turn = steering.turn * TURN_RATE.to_radians() * TICK_MS as f32 / 1000.;
        let yaw = self.player.yaw + turn;
        let (sin, cos) = yaw.sin_cos();
        let scale = steering.side.hypot(steering.forward).max(1.).recip();
        let side = steering.side * scale * STRAFE_SPEED_RATIO;
        let forward = steering.forward * scale * if steering.forward < 0. { BACK_SPEED_RATIO } else { 1. };
        let direction = if steering.side != 0. {
            match (steering.side < 0., steering.forward.total_cmp(&0.)) {
                (true, std::cmp::Ordering::Greater) => Gait::ForwardLeft,
                (false, std::cmp::Ordering::Greater) => Gait::ForwardRight,
                (true, std::cmp::Ordering::Less) => Gait::BackLeft,
                (false, std::cmp::Ordering::Less) => Gait::BackRight,
                (true, _) => Gait::Left,
                (false, _) => Gait::Right,
            }
        } else if steering.forward < 0. { Gait::Back } else { Gait::Forward };
        let movement = [side*cos + forward*sin, forward*cos - side*sin];
        self.advance(terrain, Input { movement, attack }, Some((yaw, turn, direction)))
    }

    fn advance(&mut self, terrain: &Terrain, input: Input, steering: Option<(f32, f32, Gait)>) -> Result<(), String> {
        self.step_rules(terrain, input, steering)?;
        let delta = (self.player.yaw - self.player.display_yaw + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let max_turn = 540_f32.to_radians() * TICK_MS as f32 / 1000.;
        self.player.display_yaw = (self.player.display_yaw + delta.clamp(-max_turn,max_turn))
            .rem_euclid(std::f32::consts::TAU);
        Ok(())
    }

    fn step_rules(&mut self, terrain: &Terrain, input: Input, steering: Option<(f32, f32, Gait)>) -> Result<(), String> {
        self.now += TICK_MS;
        if self.outcome != Outcome::Active {
            return Ok(());
        }
        if self.now % 1500 == 0 { self.energy = (self.energy + 1).min(20); }
        if let Some(end) = self.healing_until {
            if input.movement != [0., 0.] || self.now >= end {
                if self.now >= end { self.apply(Command::Heal { target: 0, amount: 82 })?; }
                self.healing_until = None;
                self.heal_ready = self.now + 4000;
            }
        }
        if self.notice_until <= self.now {
            self.notice = if self.enemy_impact.is_some() {
                Notice::EnemyStrike
            } else {
                Notice::Objective
            };
        }

        let player_intent = ground::scale(
            input.movement,
            ground::length(input.movement).max(1.).recip(),
        );
        let enemy_pos = ground::horizontal(self.enemy.position);
        let obstacle = if self.peaceful || !self.vitals().actors[self.selected+1].alive() { [f32::MAX, f32::MAX] } else { enemy_pos };
        let moved = move_fighter(
            terrain,
            &mut self.player,
            player_intent,
            PLAYER_SPEED,
            self.campaign,
            obstacle,
        );
        let mut direction = Gait::Forward;
        let mut travel = f64::from(moved);
        if let Some((yaw, turn, translation)) = steering {
            self.player.yaw = yaw.rem_euclid(std::f32::consts::TAU);
            direction = translation;
            if moved <= 0.01 && turn != 0. {
                direction = if turn < 0. { Gait::PivotLeft } else { Gait::PivotRight };
                travel = f64::from(turn.to_degrees().abs());
            }
        }
        if self.player.direction != direction || travel == 0. { self.player.gait_travel = 0.; }
        self.player.direction = direction;
        self.player.gait_travel += travel;
        if moved > 0.01 {
            self.stats.player_distance += moved;
            self.stats.walking_ticks += 1;
            if self.player.swing_start.is_some_and(|at| self.now >= at + self.swing_interval_ms / 2)
                && self.combat.state().pending.is_none() {
                self.player.swing_start = None;
            }
        } else if ground::length(player_intent) > 0.01 {
            self.stats.blocked_steps += 1;
            if self.notice == Notice::Objective {
                self.feedback(Notice::Blocked);
            }
        }

        if self.peaceful { return Ok(()); }
        let player_pos = ground::horizontal(self.player.position);
        if self.tads.is_some() {
            self.step_tads(terrain, player_pos)?;
            if self.outcome == Outcome::Lost {return Ok(());}
        } else {
            self.aggro |= self.range() <= 530.;
            let chasing = self.aggro && self.enemy_impact.is_none() && self.range() > 106.;
            let enemy_intent = if chasing {
                ground::direction(enemy_pos, player_pos)
            } else {
                [0.; 2]
            };
            move_fighter(
                terrain,
                &mut self.enemy,
                enemy_intent,
                ENEMY_SPEED,
                self.campaign,
                player_pos,
            );
            if self.aggro {
                turn_toward(&mut self.enemy, player_pos);
            }
        }
        let target = self.selected + 1;
        let in_range = self.in_sword_range();
        if let Some(pending) = self.combat.state().pending {
            if pending.finish_ms <= self.now {
                if !in_range {
                    // Interrupt immediately before impact, so an out-of-range hit
                    // never reaches the combat kernel's scheduled damage.
                    self.apply(Command::Interrupt)?;
                    self.stats.player_misses += 1;
                    self.feedback(Notice::Missed);
                } else {
                    self.apply(Command::AdvanceTo(self.now))?;
                    if self.combat.events().iter().rev().take(4).any(|event| {
                        event.time_ms == pending.finish_ms
                            && matches!(event.kind, EventKind::DamageApplied { target: id, .. } if id == target)
                    }) {
                        self.stats.player_hits += 1;
                        self.enemy.hurt_at = Some(self.now);
                        self.feedback(Notice::Hit);
                    }
                }
            }
        }

        if !self.combat.state().actors[target].alive() {
            if self.tads.is_none() || self.kill_mask() == 7 { self.outcome = Outcome::Won; }
            self.enemy_impact = None;
            return Ok(());
        }

        if input.attack && self.healing_until.is_none() {
            if !in_range {
                self.stats.out_of_range += 1;
                self.feedback(Notice::OutOfRange);
            } else if self.combat.state().pending.is_none() {
                if self.next_attack_ready() > self.now {
                    self.feedback(Notice::Recharging);
                } else {
                    self.apply(Command::AdvanceTo(self.now))?;
                    self.apply(Command::Use {
                        skill: usize::from(self.now < self.frenzy_until),
                        target,
                    })?;
                    turn_toward(&mut self.player, ground::horizontal(self.enemy.position));
                    self.player.swing_start = Some(self.now);
                    self.swing_interval_ms = if self.now < self.frenzy_until {
                        FRENZY_SWORD_INTERVAL_MS
                    } else { SWORD_INTERVAL_MS };
                    self.stats.player_attacks += 1;
                    self.feedback(Notice::Charging);
                }
            }
        }

        if self.tads.is_some() {return Ok(());}
        if let Some(impact) = self.enemy_impact {
            if self.now >= impact {
                self.enemy_impact = None;
                self.enemy_ready = self.now + 950;
                if self.range() <= ENEMY_REACH
                    && (self.player.position[1] - self.enemy.position[1]).abs() < 80.
                {
                    self.apply(Command::AdvanceTo(self.now))?;
                    self.apply(Command::Damage {
                        target: 0,
                        amount: 19 * if self.now < self.frenzy_until {2} else {1}
                            * if self.healing_until.is_some() {2} else {1},
                    })?;
                    self.player.hurt_at = Some(self.now);
                    self.stats.enemy_hits += 1;
                    if !self.combat.state().actors[0].alive() {
                        self.outcome = Outcome::Lost;
                    }
                } else {
                    self.stats.dodges += 1;
                    self.feedback(Notice::Dodge);
                }
            }
        } else if self.aggro && self.now >= self.enemy_ready && self.range() <= 128. {
            self.enemy.swing_start = Some(self.now);
            self.enemy_impact = Some(self.now + ENEMY_WINDUP);
            self.stats.enemy_attacks += 1;
            if self.notice != Notice::Charging {
                self.feedback(Notice::EnemyStrike);
            }
        }
        Ok(())
    }
}

fn turn_toward(fighter: &mut Fighter, target: Plane) {
    let forward = ground::direction(ground::horizontal(fighter.position), target);
    if forward != [0.; 2] {
        fighter.yaw = forward[0].atan2(forward[1]);
    }
}

fn move_fighter(
    terrain: &Terrain,
    fighter: &mut Fighter,
    input: Plane,
    speed: f32,
    campaign: bool,
    other: Plane,
) -> f32 {
    let delta = ground::scale(input, speed * (TICK_MS as f32 / 1000.));
    let from = ground::horizontal(fighter.position);
    let mut moved = 0.;
    if ground::length(delta) > 0.001 {
        let accepts = |q: Plane| {
            let walkable=if campaign {terrain.can_step(from,q)} else {
                (PRACTICE_ARENA[0]..=PRACTICE_ARENA[1]).contains(&q[0])
                && (PRACTICE_ARENA[2]..=PRACTICE_ARENA[3]).contains(&q[1])
                && terrain.ground_step(from,q)
            };
            walkable && ground::distance(q, other) >= 2. * BODY_RADIUS
        };
        let candidates = [delta, [delta[0], 0.], [0., delta[1]]].map(|d| ground::add(from, d));
        if let Some(to) = candidates.into_iter().find(|q| *q != from && accepts(*q)) {
            if let Some(p) = terrain.point(to) {
                fighter.position = p;
                turn_toward(fighter, ground::add(to, ground::subtract(to, from)));
                moved = ground::distance(from, to);
            }
        }
    }
    fighter.stride = (fighter.stride + moved * 0.032) % std::f32::consts::TAU;
    fighter.distance_travelled += f64::from(moved);
    fighter.moving = moved > 0.01;
    fighter.gait += ((if moved > 0.01 { 1. } else { 0. }) - fighter.gait) * 0.24;
    moved
}
