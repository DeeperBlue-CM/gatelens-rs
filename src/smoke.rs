use crate::{
    game::{Game, Input, Outcome, Steering},
    ground::{self, Terrain},
};
use serde_json::{json, Value};
use std::path::PathBuf;

const LABELS: [&str; 6] = [
    "01-repos",
    "02-visage",
    "03-marche",
    "04-frappe",
    "05-impact",
    "06-victoire",
];

pub struct Smoke {
    pub reel: bool,
    pub directional: bool,
    pub dir: PathBuf,
    pub index: usize,
    pub queued: bool,
    pub snapshots: Vec<Value>,
}

impl Smoke {
    pub fn new(dir: PathBuf, reel: bool, directional: bool) -> Result<Self, String> {
        std::fs::create_dir(&dir).map_err(|e| format!("Dossier de capture : {e}"))?;
        Ok(Self {
            reel,
            directional,
            dir,
            index: 0,
            queued: false,
            snapshots: Vec::new(),
        })
    }

    pub fn name(&self) -> String {
        if self.reel {format!("frame-{:03}",self.index)} else {LABELS[self.index].to_owned()}
    }
    pub fn finished(&self) -> bool {
        self.index == if self.directional {321} else if self.reel {150} else {LABELS.len()}
    }

    pub fn face_preview(&self) -> bool {
        !self.reel && self.index == 1
    }

    pub fn drive(
        &mut self,
        game: &mut Game,
        terrain: &Terrain,
        frame: u32,
    ) -> Result<bool, String> {
        if self.queued || self.finished() {
            return Ok(false);
        }
        if self.directional {
            if self.index == 0 { return Ok(frame >= 5); }
            let mut keys = Steering::default();
            match self.index {
                10..=39 => keys.turn = 1.,
                50..=109 => keys.turn = -1.,
                120..=143 => keys.side = -1.,
                154..=177 => keys.side = 1.,
                188..=307 => keys.forward = -1.,
                _ => {}
            }
            game.peaceful = true;
            game.step_manual(terrain, keys, false)?;
            return Ok(true);
        }
        if self.reel {
            if self.index == 0 {
                let [x,z] = ground::horizontal(game.player.position);
                game.enemy.position=terrain.point([x+330.,z+85.]).ok_or("Opponent outside terrain")?;
                return Ok(frame >= 5);
            }
            game.peaceful = self.index < 37;
            let movement = match self.index {
                7..=24 => [1.,0.],
                25..=36 => [0.,1.],
                37..=76 if game.range()>130. => ground::direction(ground::horizontal(game.player.position),ground::horizontal(game.enemy.position)),
                104..=126 => [-1.,0.],
                _ => [0.;2],
            };
            let attack = self.index >= 37 && game.range() <= 130. && game.stats.player_attacks == 0;
            game.step(terrain, Input {movement,attack})?;
            return Ok(true);
        }
        if self.index <= 1 {
            return Ok(frame >= 5);
        }
        for _ in 0..3 {
            let input = Input {
                movement: if game.now > 0 && game.range() > 111. {
                    ground::direction(
                        ground::horizontal(game.player.position),
                        ground::horizontal(game.enemy.position),
                    )
                } else {
                    [0.; 2]
                },
                attack: game.now == 0
                    || (game.range() <= 175.
                        && game.vitals().pending.is_none()
                        && game.now >= game.vitals().ready_ms[0]),
            };
            game.step(terrain, input)?;
            if game.outcome == Outcome::Lost || game.now > 15_000 {
                return Err("Le duel scripté n'a pas abouti".into());
            }
            let ready = match self.index {
                2 => game.stats.walking_ticks >= 20 && game.player.gait > 0.8,
                3 => game
                    .player
                    .swing_start
                    .is_some_and(|at| game.now - at >= 140),
                4 => game.stats.player_hits == 1,
                5 => game.outcome == Outcome::Won,
                _ => false,
            };
            if ready {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn record(&mut self, game: &Game, frame: u32) {
        self.snapshots.push(json!({
            "filename": format!("{}.png",self.name()), "frame":frame, "tick_ms":game.now,
            "player":game.player.position, "enemy":game.enemy.position,
            "player_yaw":game.player.yaw, "gait":game.player.gait, "stride":game.player.stride,
            "display_yaw":game.player.display_yaw,"hits":game.stats.player_hits,
            "swing_start":game.player.swing_start,
        }));
        self.index += 1;
        self.queued = false;
    }

    pub fn verify_direction(&self) -> Result<(),String> {
        let frames = &self.snapshots;
        let number = |value: &Value| value.as_f64().ok_or("Missing numeric frame field".to_owned());
        let mut turn_totals = [0.;2];
        let mut distances = [0.;3];
        let mut blends = 0;
        for (i,pair) in frames.windows(2).enumerate() {
            let frame = i+1;
            let (a,b) = (&pair[0],&pair[1]);
            if a["camera"] != b["camera"] || number(&b["tick_ms"])? - number(&a["tick_ms"])? != 20. {
                return Err(format!("Camera moved or a tick was skipped at {frame}"));
            }
            let dx = number(&b["player"][0])?-number(&a["player"][0])?;
            let dz = number(&b["player"][2])?-number(&a["player"][2])?;
            let yaw = number(&b["display_yaw"])?;
            let angle = yaw-number(&a["display_yaw"])?;
            let degrees = angle.sin().atan2(angle.cos()).to_degrees();
            let side = dx*yaw.cos()-dz*yaw.sin();
            let forward = dx*yaw.sin()+dz*yaw.cos();
            let (clip,expected_turn,expected_side,expected_forward) = match frame {
                10..=39 => { turn_totals[0]+=degrees; (77,3.,0.,0.) },
                50..=109 => { turn_totals[1]+=degrees; (198,-3.,0.,0.) },
                120..=143 => { distances[0]+=side; (69,0.,-4.32,0.) },
                154..=177 => { distances[1]+=side; (82,0.,4.32,0.) },
                188..=307 => { distances[2]+=forward; (114,0.,0.,-1.68) },
                _ => (156,0.,0.,0.),
            };
            if b["clip_15018"] != clip || (expected_turn-degrees).abs()>0.01
                || (expected_side-side).abs()>0.01 || (expected_forward-forward).abs()>0.01 {
                return Err(format!("Wrong clip or movement at {frame}: {clip}, {degrees}, {side}, {forward}"));
            }
            let weight = number(&b["transition_weight"])?;
            if b["clip_15018"] != a["clip_15018"] {
                if weight!=0. || a["attaches_armes"]!=b["attaches_armes"] {
                    return Err(format!("Sword or shield jumped at {frame}"));
                }
                blends+=1;
            }
        }
        if blends!=10 || (turn_totals[0]-90.).abs()>0.02 || (turn_totals[1]+180.).abs()>0.02 {
            return Err(format!("Incomplete turn or blend sequence: {turn_totals:?}, {blends}"));
        }
        let report=json!({"frames":frames,"signed_turns_deg": turn_totals,"signed_distances":distances,
            "camera_fixed":true,"socket_continuity_at_switches":blends});
        std::fs::write(self.dir.join("frames.json"),serde_json::to_vec_pretty(&report).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
    }

    pub fn verify_reel(&self) -> Result<(),String> {
        let mut clips=vec![self.snapshots[0]["clip_15018"].as_u64().ok_or("Missing first pose")?];
        let mut largest_turn=0_f64;
        let mut blended=0;
        for pair in self.snapshots.windows(2) {
            let (a,b)=(&pair[0],&pair[1]);
            if b["tick_ms"].as_u64().unwrap() != a["tick_ms"].as_u64().unwrap()+crate::game::TICK_MS {
                return Err("Missing simulation frame".into());
            }
            let w=b["transition_weight"].as_f64().ok_or("Missing blend weight")?;
            if a["clip_15018"]!=b["clip_15018"] {
                clips.push(b["clip_15018"].as_u64().unwrap());
                if w!=0. || a["attaches_armes"]!=b["attaches_armes"] {return Err("Weapon socket jumped at a clip switch".into());}
            }
            if w>0. && w<1. {blended+=1;}
            let delta=b["display_yaw"].as_f64().unwrap()-a["display_yaw"].as_f64().unwrap();
            largest_turn=largest_turn.max(delta.sin().atan2(delta.cos()).to_degrees().abs());
        }
        if largest_turn>10.81 || largest_turn<10. || blended<12 || self.snapshots.last().unwrap()["hits"]!=1
            || !clips.contains(&132) || !clips.contains(&190) || clips.last()!=Some(&156) {
            return Err(format!("Incomplete run/turn/strike/recover sequence: {clips:?}, {largest_turn}, {blended} blends"));
        }
        let report=json!({"frames":self.snapshots,"clip_sequence":clips,"intermediate_blend_frames":blended,
            "max_turn_deg_per_20ms":largest_turn,"socket_continuity_at_switches":true});
        std::fs::write(self.dir.join("frames.json"),serde_json::to_vec_pretty(&report).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
    }
}

pub fn terrain_and_combat(terrain: &Terrain) -> Result<Value, String> {
    // The pinned grid has an open playable corridor and steep cells elsewhere.
    // Probe real cells for a blocked footprint independently of the chosen spawn.
    let start = crate::game::PLAYER_START;
    let at = [start[0] + 96., start[1]];
    if !terrain.can_step(at, [at[0] + 6.5, at[1]]) { return Err("training corridor blocked".into()); }
    let stopped = (1..415).flat_map(|x| (1..511).map(move |z| [-18432.+96.*x as f32,24576.-96.*z as f32]))
        .find(|&p| terrain.sample(p).is_some_and(|s| s.grade > 1.) && !terrain.can_step(p, p))
        .ok_or("missing steep terrain witness")?;
    let mut defeat = Game::new(terrain)?;
    for _ in 0..1000 {
        let movement = if defeat.range() > 115. {
            ground::direction(
                ground::horizontal(defeat.player.position),
                ground::horizontal(defeat.enemy.position),
            )
        } else {
            [0.; 2]
        };
        defeat.step(
            terrain,
            Input {
                movement,
                attack: false,
            },
        )?;
        if defeat.outcome != Outcome::Active {
            break;
        }
    }
    if defeat.outcome != Outcome::Lost || defeat.vitals().actors[0].health != 0 {
        return Err("La riposte ennemie ne permet pas de vérifier la défaite".into());
    }

    let mut dodge = Game::new(terrain)?;
    for _ in 0..250 {
        let player = ground::horizontal(dodge.player.position);
        let enemy = ground::horizontal(dodge.enemy.position);
        let movement = if dodge.enemy_impact.is_some() {
            ground::direction(enemy, player)
        } else if dodge.range() > 115. {
            ground::direction(player, enemy)
        } else {
            [0.; 2]
        };
        dodge.step(
            terrain,
            Input {
                movement,
                attack: false,
            },
        )?;
        if dodge.stats.dodges > 0 {
            break;
        }
    }
    if dodge.stats.dodges != 1 || dodge.vitals().actors[0].health != 100 {
        return Err("Sonde d'esquive sans résultat".into());
    }

    let mut cadence = Vec::new();
    for frenzy in [false, true] {
        let mut game = Game::new(terrain)?;
        game.enemy.position = terrain.point([start[0]+110., start[1]]).ok_or("Missing duel terrain")?;
        game.skills_earned = true;
        if frenzy && !game.use_slot(1) {return Err("Failed to engage Frenzy".into());}
        let mut starts = Vec::new();
        let mut impacts = Vec::new();
        while game.now < 4500 && starts.len() < 3 {
            let before = (game.stats.player_attacks, game.stats.player_hits);
            game.step(terrain, Input {movement: [0.; 2], attack: true})?;
            if game.stats.player_attacks > before.0 {starts.push(game.now);}
            if game.stats.player_hits > before.1 {impacts.push(game.now);}
        }
        let interval = if frenzy {crate::game::FRENZY_SWORD_INTERVAL_MS} else {crate::game::SWORD_INTERVAL_MS};
        let on_tick = |observed: u64, expected: u64| observed >= expected && observed < expected + crate::game::TICK_MS;
        if starts.len() != 3 || impacts.len() != 2 || game.swing_interval_ms != interval
            || !starts.windows(2).all(|pair| on_tick(pair[1]-pair[0],interval))
            || !starts.iter().zip(&impacts).all(|(start,impact)| on_tick(impact-start, interval / 2)) {
            return Err(format!("Sword cadence diverged: starts {starts:?}, hits {impacts:?}"));
        }
        cadence.push(json!({"frenzy":frenzy,"starts_ms":starts,"impacts_ms":impacts,"interval_ms":interval}));
    }
    Ok(json!({
        "sword_timing":cadence,
        "terrain_sweep":{"start":start,"corridor_sample":terrain.point(at),"steep_blocked_sample":terrain.point(stopped),"attempted_step":6.5},
        "defeat":{"time_ms":defeat.now,"enemy_hits":defeat.stats.enemy_hits,"health":defeat.vitals().actors[0].health},
        "dodge":{"time_ms":dodge.now,"dodges":dodge.stats.dodges,"health":dodge.vitals().actors[0].health},
    }))
}
