#[allow(dead_code)]
#[path = "rig/ani.rs"]
pub(crate) mod ani;
#[path = "rig/geometry.rs"]
mod geometry;
#[path = "rig/palette.rs"]
mod palette;
#[path = "rig/source.rs"]
mod source;
#[path = "weapon.rs"]
mod weapon;

use crate::{
    data::{Image, Material, Mesh, Scene, Vertex},
    game::{Game, Outcome, PLAYER_SPEED},
    ground::IDENTITY,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SKELETON_SHA: &str = "67ea3f003f24aba034a54cd99f1fe1b89884cc17b460b665b250dff8d053b7f0";
const TEXTURE_MANIFEST_SHA: &str =
    "b98a3148923bf4ec8233e2eaab6c30cd2763b1ec6a75a388d5abbc29a404c115";
// At 2.25 the planted boot swept 243 scene units while the actor moved 192.
// The same conversion applies to the armor, weapon vertices and both sockets.
const SCALE: f32 = 1.78;
const ATTACKS: [usize; 6] = [132, 133, 134, 135, 136, 137];
const REST: usize = 156;
const RUN: usize = 190;
const SIDE_LEFT: usize = 69;
const SIDE_RIGHT: usize = 82;
const BACK: usize = 114;
const PIVOT_LEFT: usize = 198;
const PIVOT_RIGHT: usize = 77;
const TICKS_PER_MS: f64 = 100.;
const COEFFICIENTS: [f64; 5] = [0., 1., 0.5, 0.3333333432674408, 0.25];

pub(crate) struct Warrior {
    animation: ani::Animation,
    groups: Vec<Vec<usize>>,
    pieces: Vec<Piece>,
    weapons: Vec<weapon::Weapon>,
    first_mesh: usize,
    textures: Value,
}

struct Piece {
    mesh: geometry::Mesh,
    vertex_groups: Vec<usize>,
}

struct Textures {
    images: Vec<Image>,
    bindings: BTreeMap<(usize, usize), usize>,
    report: Value,
}

impl Textures {
    fn load(dir: &Path) -> Result<Self> {
        let bytes = read(&dir.join("assemblage-textures.json"), 32 * 1024)?;
        require(
            sha256(&bytes) == TEXTURE_MANIFEST_SHA,
            "manifeste des textures différent",
        )?;
        let manifest: Value = serde_json::from_slice(&bytes)?;
        require(
            manifest["appearance"] == "00100000" && manifest["ensemble"] == "Ascalon",
            "atlas d’une autre apparence",
        )?;
        let tiles = manifest["images"]
            .as_array()
            .ok_or("liste d’atlas absente")?;
        require(tiles.len() == 2, "le profil requiert deux atlas")?;
        let mut images = Vec::new();
        for (index, (tile, size)) in tiles.iter().zip([(512, 256), (512, 512)]).enumerate() {
            let name = format!("atlas-{index}.png");
            require(
                tile["atlas"] == index && tile["file"] == name,
                "index d’atlas inattendu",
            )?;
            let bytes = read(&dir.join(&name), 2 * 1024 * 1024)?;
            require(
                tile["sha256"] == sha256(&bytes),
                "empreinte d’atlas différente",
            )?;
            let image =
                image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.into_rgba8();
            require(
                image.dimensions() == size,
                "dimensions de texture inattendues",
            )?;
            images.push(Image {
                name: format!("GW1 / Guerrier 15018 / atlas {index}"),
                width: size.0,
                height: size.1,
                rgba: image.into_raw(),
            });
        }
        let mut bindings = BTreeMap::new();
        for row in manifest["bindings"]
            .as_array()
            .ok_or("liaisons de texture absentes")?
        {
            let locator = (numeric(&row["geometry"])?, numeric(&row["mesh"])?);
            let atlas = numeric(&row["atlas"])?;
            require(
                atlas < images.len() && bindings.insert(locator, atlas).is_none(),
                "atlas de maillage absent ou en double",
            )?;
        }
        require(bindings.len() == 9, "jeu de liaisons incomplet")?;
        let report = json!({
            "atlas":tiles, "maillages_textures":bindings.len(),
            "sources_diffuses":manifest["layers"].as_array().ok_or("sources de couleur absentes")?
                .iter().map(|row| &row["texture"]).collect::<Vec<_>>(),
            "masque_visage":manifest["face_tint_mask"],
            "equipement":manifest["equipment"],
        });
        Ok(Self {
            images,
            bindings,
            report,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Playback {
    pub(crate) clip: usize,
    pub(crate) time: i64,
    pivot: bool,
}

#[derive(Default)]
pub(crate) struct Motion {
    clip: Option<(usize, bool)>,
    previous_ms: u64,
    changed_ms: u64,
    outgoing: Vec<ani::LocalPose>,
    current: Vec<ani::LocalPose>,
    matrices: Vec<ani::BonePose>,
    pub(crate) weight: f32,
}

impl Motion {
    fn advance(&mut self, warrior: &Warrior, sample: Playback, now: u64) -> Result<()> {
        if now < self.previous_ms { *self = Self::default(); }
        if self.clip != Some((sample.clip, sample.pivot)) {
            self.outgoing.clone_from(&self.current);
            self.changed_ms = now;
            self.clip = Some((sample.clip,sample.pivot));
        }
        self.previous_ms = now;
        self.current = ani::sample_locals(&warrior.animation, sample.time)?;
        let duration = if ATTACKS.contains(&sample.clip) {100.} else {140.};
        let t = ((now-self.changed_ms) as f32 / duration).min(1.);
        self.weight = if self.outgoing.is_empty() {1.} else {t*t*(3.-2.*t)};
        if self.weight < 1. {
            for (bone,from) in self.current.iter_mut().zip(&self.outgoing) {
                *bone = from.toward(*bone,self.weight);
            }
        }
        self.matrices = ani::compose_locals(&warrior.animation, &self.current)?;
        Ok(())
    }
}

impl Warrior {
    pub(crate) fn load(
        dir: &Path,
        armor: &Path,
        textures: &Path,
        models: &Path,
        weapon_textures: &Path,
        scene: &mut Scene,
    ) -> std::result::Result<Self, String> {
        Self::load_checked(dir, armor, textures, models, weapon_textures, scene)
            .map_err(|err| format!("Guerrier 15018 : {err}"))
    }

    fn load_checked(
        dir: &Path,
        armor: &Path,
        texture_dir: &Path,
        models: &Path,
        weapon_textures: &Path,
        scene: &mut Scene,
    ) -> Result<Self> {
        let textures = Textures::load(texture_dir)?;
        let source = read(&dir.join("15018.bin"), 2 * 1024 * 1024)?;
        require(
            sha256(&source) == SKELETON_SHA,
            "squelette différent du fichier vérifié",
        )?;
        let source = source::read_source(&source)?;
        for (ids, expected) in [
            (&ATTACKS[..], 0x8031_8b68),
            (&[REST][..], 0x8985_fc36),
            (&[RUN][..], 0xc242_0d58),
            (&[SIDE_LEFT][..], 0x3714_e1c0),
            (&[SIDE_RIGHT][..], 0x372e_8086),
            (&[BACK][..], 0x7f6f_aa20),
            (&[PIVOT_LEFT][..], 0xd0eb_63a2),
            (&[PIVOT_RIGHT][..], 0x372e_7a81),
            (&[214][..], 0xd2c1_1dd5), (&[227][..], 0xd50e_619f),
            (&[208][..], 0xd2af_687f), (&[221][..], 0xd4fc_ac49),
        ] {
            for &id in ids {
                let clip = source.clips.get(id).ok_or("clip absent")?;
                require(word(&clip.raw, 1)? == expected, "code du clip différent")?;
            }
        }

        let run = &source.clips[RUN];
        require(f32::from_bits(word(&run.raw, 19)?) == PLAYER_SPEED, "run speed differs")?;
        for id in ATTACKS {
            let clip = &source.clips[id];
            let events = &source.markers[clip.raw[13] as usize..clip.raw[14] as usize];
            require(events.first().is_some_and(|&(t, code)| code == 1 && t > 0 && t < clip.end() - clip.start()), "sword contact marker differs")?;
        }
        let meshes = geometry::read_meshes(dir, armor)?;
        let seams = geometry::join_seams(&meshes)?;
        let rig = palette::remap(&source, &seams.marks, true)?;
        let groups = meshes
            .iter()
            .flat_map(|mesh| {
                mesh.vertices
                    .iter()
                    .map(|vertex| seams.group_for(mesh, vertex))
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        require(
            meshes.len() == 9 && groups.len() == 120 && seams.marks.len() == 62,
            "assemblage différent du profil vérifié",
        )?;
        let ids = groups
            .iter()
            .enumerate()
            .map(|(id, group)| (group.clone(), id))
            .collect::<BTreeMap<_, _>>();
        let mut pieces = Vec::with_capacity(meshes.len());
        for mesh in meshes {
            let expected = match mesh.key {
                17810 => "6fe7a3f6ad6ba5cd09166ac5dd3d6d1afd6d5c8191ce2a7962a988e7065b30fa",
                40877 => "c648c6f138328ca3e9c47f1554e4d9d1e59b1368a148fc7c9e3d83b065abba90",
                40879 => "cafdfab3664395e439e5c538bebfa1dd625c6e313b6cdf6408d934d784caec35",
                40881 => "136685dd3e559ba9c2d76f4ae9cbb0f06ac4118ccc8bc42439c78c46d46eb6db",
                40883 => "ee184832858a6ba0091f6c3f66b4b82e5cf99e28fdb5c7382d051e7a53cc9055",
                40885 => "b74cbb00660ed8bff779d3cc2d2b7bd1566e16c088e9a2edbdd60768fdf09044",
                _ => return Err("pièce hors de l’assemblage vérifié".into()),
            };
            require(mesh.sha256 == expected, "empreinte de pièce différente")?;
            let vertex_groups = mesh
                .vertices
                .iter()
                .map(|vertex| ids[seams.group_for(&mesh, vertex)])
                .collect();
            pieces.push(Piece {
                mesh,
                vertex_groups,
            });
        }
        let groups = groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|&bone| {
                        rig.map[bone]
                            .record
                            .ok_or("os de groupe absent")
                            .map_err(Into::into)
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;

        let (weapons, surfaces): (Vec<_>, Vec<_>) = weapon::LOADOUT
            .iter()
            .map(|profile| {
                let attach = source
                    .aux_rows
                    .iter()
                    .find(|row| row[0] == profile.attachment)
                    .ok_or("attache de l’arme absente")?;
                require(
                    attach[1..4] == [0x8000_0000; 3]
                        && attach[4] as usize == profile.bone
                        && attach[5] == profile.slot,
                    "attache de l’arme différente",
                )?;
                let record = rig.map[profile.bone].record.ok_or("os d’arme absent")?;
                weapon::Weapon::load(
                    profile,
                    record,
                    source.bones[profile.bone].point,
                    models,
                    weapon_textures,
                )
            })
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .unzip();
        let warrior = Self {
            animation: rig.animation,
            groups,
            pieces,
            weapons,
            first_mesh: scene.meshes.len(),
            textures: textures.report,
        };
        let rest = warrior.sample(REST, 0.);
        let mut vertices = warrior.vertices(rest)?.into_iter();
        let first_image = scene.images.len();
        scene.images.extend(textures.images);
        for (piece, vertices) in warrior.pieces.iter().zip(&mut vertices) {
            let material = scene.materials.len();
            let key = (piece.mesh.key, piece.mesh.ordinal);
            let atlas = *textures.bindings.get(&key).ok_or("maillage sans atlas")?;
            let name = format!("15018 / {} / {}", piece.mesh.key, piece.mesh.ordinal);
            scene.materials.push(Material {
                name: name.clone(),
                base_color: [1.; 4],
                image: Some(first_image + atlas),
                alpha_cutoff: 0.,
                alpha_blend: false,
                double_sided: true,
            });
            scene.meshes.push(Mesh {
                name,
                vertices,
                indices: piece.mesh.indices.clone(),
                world_matrix: IDENTITY,
                material,
            });
        }
        for ((weapon, surface), vertices) in warrior.weapons.iter().zip(surfaces).zip(vertices) {
            weapon.append(scene, surface, vertices);
        }
        Ok(warrior)
    }

    pub(crate) fn texture_report(&self) -> &Value {
        &self.textures
    }

    // Sample corresponding vertices of the lowest boot over a full stride. In an
    // in-place forward run its planted sole moves opposite the actor's heading.
    pub(crate) fn motion_check(&self) -> std::result::Result<Value, String> {
        let boots = self.pieces.iter().position(|p| p.mesh.key == 40877).ok_or("Missing boots")?;
        let mut rows = Vec::new();
        for id in 0..self.animation.clips.len() {
            let pose = |phase| self.sample(id,phase);
            let mut travel = [0_f64; 2];
            let mut rotation = 0_f64;
            let mut previous = self.frame(pose(0.))?.swap_remove(boots);
            for step in 1..=30 {
                let next = self.frame(pose(f64::from(step) / 30.))?.swap_remove(boots);
                let floor = previous.iter().map(|v| v.position[1]).fold(f32::INFINITY, f32::min);
                let mut displacement = [0.; 2];
                let mut count = 0;
                let mut angle = 0.;
                for (a,b) in previous.iter().zip(&next).filter(|(a,_)| a.position[1] < floor + 5.) {
                    let [x,_,z] = a.position;
                    let [u,_,v] = b.position;
                    angle += f64::from((z*u-x*v).atan2(x*u+z*v));
                    for (axis, component) in [0,2].into_iter().enumerate() {
                        displacement[axis] += f64::from(b.position[component] - a.position[component]);
                    }
                    count += 1;
                }
                if count == 0 {return Err("No finite boot sole vertices".into());}
                for axis in 0..2 {travel[axis] += displacement[axis] / f64::from(count);}
                rotation += angle/f64::from(count);
                previous = next;
            }
            if id == RUN {
                let clip = &self.animation.clips[id];
                let stride = f64::from(PLAYER_SPEED) * f64::from(clip.end()-clip.start()) / (TICKS_PER_MS * 1000.);
                if travel[0].abs() > 0.05 * stride || (travel[1] + stride).abs() > 0.08 * stride {
                    return Err(format!("Planted boot drift {travel:?} over forward travel {stride}"));
                }
            }
            let start = self.frame(pose(0.))?.swap_remove(boots);
            let seam = previous.iter().zip(start).map(|(a,b)| {
                let [x,y,z] = std::array::from_fn(|i| a.position[i]-b.position[i]);
                x.hypot(y).hypot(z)
            }).fold(0.,f32::max);
            let clip = &self.animation.clips[id];
            rows.push(json!({"clip":id,"duration_ms": f64::from(clip.end()-clip.start()) / TICKS_PER_MS,
                "sole_loop_seam":seam,"integrated_lower_boot_xz":travel,"lower_boot_rotation_deg":rotation.to_degrees()}));
        }
        let sword: Vec<_> = ATTACKS.iter().map(|&id| {
            let clip = &self.animation.clips[id];
            json!({"clip":id,"duration_ms": f64::from(clip.end()-clip.start()) / TICKS_PER_MS,
                "first_marker_ms":f64::from(self.animation.markers[clip.raw[13] as usize].0)/TICKS_PER_MS})
        }).collect();
        Ok(json!({"run_clip":RUN,"lower_boot_motion":rows,"sword_variants":sword}))
    }

    fn support_slip(&self, id: usize, cycle_s: f64, back: f64, turn: f64)
        -> std::result::Result<f64, String>
    {
        let boots = self.pieces.iter().position(|p| p.mesh.key == 40877)
            .ok_or("Missing Warrior boots")?;
        let bind = &self.pieces[boots].mesh.vertices;
        let dt = crate::game::TICK_MS as f64 / 1000.;
        let mut previous = self.frame(self.sample(id, 0.))?.swap_remove(boots);
        let world_xz = |p: [f32; 3], t: f64| {
            let (s, c) = (turn.to_radians() * t).sin_cos();
            let [x, _, z] = p.map(f64::from);
            [c*x + s*z, c*z - s*x - back*t]
        };

        // Choose the steadier supported sole in each 20 ms interval. Split boots
        // in the bind pose so a crossing foot keeps its original identity.
        let mut total_energy = 0.;
        for frame in 1..=120 {
            let t = f64::from(frame) * dt;
            let next = self.frame(self.sample(id, (t / cycle_s).fract()))?.swap_remove(boots);
            let floor = previous.iter().map(|p| p.position[1]).fold(f32::INFINITY, f32::min);
            let mut energy = [0.; 2];
            let mut count = [0_u32; 2];
            for ((p, q), vertex) in previous.iter().zip(&next).zip(bind) {
                if p.position[1] > floor + 5. { continue; }
                let foot = usize::from(vertex.position[0] > 0.);
                let [x, z] = world_xz(p.position, t - dt);
                let [u, w] = world_xz(q.position, t);
                energy[foot] += (u-x).powi(2) + (w-z).powi(2);
                count[foot] += 1;
            }
            let support = (0..2).filter(|&f| count[f] >= 5)
                .map(|f| energy[f] / f64::from(count[f])).reduce(f64::min)
                .ok_or("Too few sole vertices to measure contact")?;
            total_energy += support;
            previous = next;
        }
        Ok((total_energy / 120.).sqrt() / dt)
    }

    pub(crate) fn footwork_report(&self) -> std::result::Result<Vec<Value>, String> {
        use crate::game::{BACK_SPEED, TURN_RATE};
        let native = |id: usize| {
            let clip = &self.animation.clips[id];
            f64::from(clip.end() - clip.start()) / (1000. * TICKS_PER_MS)
        };
        let mut report = Vec::new();
        for (key, old, id, old_period, old_back, old_turn, back, turn) in [
            ("S", BACK, BACK, native(BACK), 192., 0., f64::from(BACK_SPEED), 0.),
            ("Q", SIDE_LEFT, PIVOT_LEFT, 147.25/180., 0., -180., 0., -f64::from(TURN_RATE)),
            ("D", SIDE_RIGHT, PIVOT_RIGHT, 109.36/180., 0., 180., 0., f64::from(TURN_RATE)),
        ] {
            report.push(json!({"key":key, "previous_clip":old, "clip":id,
                "previous_cycle_s":old_period, "cycle_s":native(id), "frames":120, "hz":50,
                "previous_support_rms_units_s":self.support_slip(old, old_period, old_back, old_turn)?,
                "support_rms_units_s":self.support_slip(id, native(id), back, turn)?}));
        }
        Ok(report)
    }

    pub(crate) fn check_back_pose(&self, terrain: &crate::ground::Terrain) -> std::result::Result<Value,String> {
        use crate::game::{Steering,TICK_MS};
        let mut game=Game::new(terrain)?;
        game.peaceful=true;
        let mut motion=Motion::default();
        self.animated_frame(&mut motion,&game)?;
        let clip=&self.animation.clips[BACK];
        let duration_ms=f64::from(clip.end()-clip.start())/TICKS_PER_MS;
        let mut worst=0_f32;
        let mut settled=0;
        for tick in 1..=68 {
            game.step_manual(terrain,Steering {forward:-1.,..Default::default()},false)?;
            let displayed=self.animated_frame(&mut motion,&game)?;
            if motion.weight<1. {continue;}
            let phase=(f64::from(tick)*TICK_MS as f64/duration_ms).fract();
            let original=self.frame(self.sample(BACK,phase))?;
            for (piece,reference) in displayed.iter().zip(original) {
                for (vertex,expected) in piece.iter().zip(reference) {
                    let [x,y,z]=std::array::from_fn(|i|vertex.position[i]-expected.position[i]);
                    worst=worst.max(x.hypot(y).hypot(z));
                }
            }
            settled+=1;
        }
        if settled<59 || worst>0.15 {return Err(format!("Full-body backward pose differs on {settled} frames: {worst}"));}
        Ok(json!({"clip":BACK,"source_ticks_per_ms":TICKS_PER_MS,"cycle_ms":duration_ms,
            "settled_frames":settled,"max_vertex_error_scene_units":worst}))
    }

    pub(crate) fn weapon_report(&self) -> Value {
        json!({
            "banque_animation": 1,
            "clips": {"repos": REST, "course": RUN, "frappes": ATTACKS},
            "objets": self.weapons.iter().map(weapon::Weapon::report).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn weapon_origins(
        &self,
        motion: &Motion,
    ) -> std::result::Result<Vec<[f32; 3]>, String> {
        self.weapons
            .iter()
            .map(|weapon| {
                weapon
                    .socket_origin(&motion.matrices)
                    .map_err(|err| err.to_string())
            })
            .collect()
    }

    pub(crate) fn first_mesh(&self) -> usize {
        self.first_mesh
    }

    pub(crate) fn playback(&self, game: &Game) -> Playback {
        if let Some(progress) = game.player.swing(game.now, game.swing_interval_ms) {
            let variant = game.stats.player_attacks.saturating_sub(1) as usize % ATTACKS.len();
            let id = ATTACKS[variant];
            let clip = &self.animation.clips[id];
            let contact = f64::from(self.animation.markers[clip.raw[13] as usize].0)
                / f64::from(clip.end() - clip.start());
            let half_cycles = 2. * f64::from(progress);
            let phase = if half_cycles <= 1. { half_cycles * contact }
                else { contact + (half_cycles - 1.) * (1. - contact) };
            return self.sample(id, phase);
        }
        if game.player.gait_travel > 0. && game.outcome == Outcome::Active {
            use crate::game::Gait::*;
            // Lateral stride lengths and pivot angles come from the planted boot.
            // For S the whole body advances through the authored sequence at its source cadence.
            let (id, cycle) = match game.player.direction {
                Forward => (RUN, 192.),
                Left => (SIDE_LEFT, 100.69),
                Right => (SIDE_RIGHT, 112.94),
                PivotLeft | PivotRight => {
                    let id = if game.player.direction == PivotLeft {PIVOT_LEFT} else {PIVOT_RIGHT};
                    let clip=&self.animation.clips[id];
                    let seconds=f64::from(clip.end()-clip.start())/(1000.*TICKS_PER_MS);
                    (id, seconds*f64::from(crate::game::TURN_RATE))
                },
                Back => {
                    let clip = &self.animation.clips[BACK];
                    let seconds = f64::from(clip.end()-clip.start()) / (TICKS_PER_MS*1000.);
                    (BACK, seconds*f64::from(PLAYER_SPEED*crate::game::BACK_SPEED_RATIO))
                },
                ForwardLeft => (214, 206.),
                ForwardRight => (227, 202.),
                BackLeft => (208, 238.),
                BackRight => (221, 238.),
            };
            let phase = (game.player.gait_travel / cycle).fract();
            let mut pose = self.sample(id, phase);
            pose.pivot = matches!(game.player.direction, PivotLeft | PivotRight);
            return pose;
        }
        let clip = &self.animation.clips[REST];
        let duration = ((i64::from(clip.end()) - i64::from(clip.start())) / 100).max(1) as u64;
        self.sample(REST, (game.now % duration) as f64 / duration as f64)
    }

    fn sample(&self, clip: usize, phase: f64) -> Playback {
        let sequence = &self.animation.clips[clip];
        let start = i64::from(sequence.start());
        let duration = i64::from(sequence.end()) - start;
        Playback {
            clip,
            pivot: false,
            time: start + (phase.clamp(0., 1.) * duration as f64).round() as i64,
        }
    }

    pub(crate) fn frame(
        &self,
        playback: Playback,
    ) -> std::result::Result<Vec<Vec<Vertex>>, String> {
        self.vertices(playback)
            .map_err(|err| format!("Pose 15018 : {err}"))
    }

    fn vertices(&self, playback: Playback) -> Result<Vec<Vec<Vertex>>> {
        let matrices = ani::evaluate_seeded_pose(&self.animation, playback.time)?;
        self.skin(&matrices)
    }

    pub(crate) fn animated_frame(&self, motion: &mut Motion, game: &Game) -> std::result::Result<Vec<Vec<Vertex>>,String> {
        motion.advance(self,self.playback(game),game.now).map_err(|e|e.to_string())?;
        self.skin(&motion.matrices).map_err(|e|e.to_string())
    }

    fn skin(&self, matrices: &[ani::BonePose]) -> Result<Vec<Vec<Vertex>>> {
        let palette = self
            .groups
            .iter()
            .map(|group| {
                let inputs = group
                    .iter()
                    .map(|&index| &matrices[index].matrix)
                    .collect::<Vec<_>>();
                palette::blend(&inputs, &COEFFICIENTS)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut vertices = self
            .pieces
            .iter()
            .map(|piece| {
                piece
                    .mesh
                    .vertices
                    .iter()
                    .zip(&piece.vertex_groups)
                    .map(|(vertex, &group)| {
                        let skin = &palette[group];
                        Ok(Vertex {
                            position: ani::export_vector(skin.point(vertex.position)?)?
                                .map(|value| value * SCALE),
                            normal: ani::export_vector(skin.normal(vertex.normal)?)?,
                            uv: vertex.uv,
                        })
                    })
                    .collect()
            })
            .collect::<Result<Vec<_>>>()?;
        for weapon in &self.weapons {
            vertices.push(weapon.frame(matrices)?);
        }
        Ok(vertices)
    }
}

pub(crate) fn transform(game: &Game) -> [f32; 16] {
    let [x, y, z] = game.player.position;
    let (s, c) = game.player.display_yaw.sin_cos();
    if game.outcome == Outcome::Lost {
        return [
            c,
            0.,
            -s,
            0.,
            -s,
            0.,
            -c,
            0.,
            0.,
            1.,
            0.,
            0.,
            x,
            y + 12.,
            z,
            1.,
        ];
    }
    [c, 0., -s, 0., 0., 1., 0., 0., s, 0., c, 0., x, y, z, 1.]
}

fn require(test: bool, message: &'static str) -> Result<()> {
    if !test {
        return Err(message.into());
    }
    Ok(())
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    require(bytes.len() as u64 <= limit, "fichier au-delà de la limite")?;
    Ok(bytes)
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn word(bytes: &[u8], offset: usize) -> Result<u32> {
    let end = offset.checked_add(4).ok_or("offset FFNA invalide")?;
    let bytes = bytes.get(offset..end).ok_or("champ FFNA tronqué")?;
    Ok(u32::from_le_bytes(bytes.try_into()?))
}

fn numeric(value: &Value) -> Result<usize> {
    Ok(usize::try_from(
        value.as_u64().ok_or("champ entier absent")?,
    )?)
}
