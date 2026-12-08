//! Original articulated silhouettes for the local encounter.
use crate::data::{Material, Mesh, Scene, Vertex};
use crate::game::{self, Fighter, Game, Outcome};
use crate::ground::{Point, Terrain, IDENTITY};
use crate::renderer::Mat4;
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
enum Finish {
    Shell,
    Cloth,
    Accent,
    Steel,
    Light,
}

const BODY: &[(&str, Finish)] = &[
    ("torso", Finish::Shell),
    ("pelvis", Finish::Cloth),
    ("helmet", Finish::Shell),
    ("visor", Finish::Light),
    ("scarf", Finish::Accent),
    ("pack", Finish::Cloth),
    ("left shoulder", Finish::Shell),
    ("left sleeve", Finish::Cloth),
    ("left glove", Finish::Steel),
    ("right shoulder", Finish::Shell),
    ("right sleeve", Finish::Cloth),
    ("right glove", Finish::Steel),
    ("left thigh", Finish::Cloth),
    ("left shin", Finish::Shell),
    ("left boot", Finish::Steel),
    ("right thigh", Finish::Cloth),
    ("right shin", Finish::Shell),
    ("right boot", Finish::Steel),
    ("baton grip", Finish::Cloth),
    ("baton tip", Finish::Steel),
    ("baton collar", Finish::Accent),
];
const COLORS: [[[f32; 3]; 5]; 2] = [
    [
        [0.035, 0.31, 0.38],
        [0.025, 0.043, 0.068],
        [0.85, 0.33, 0.09],
        [0.23, 0.38, 0.43],
        [0.18, 0.85, 0.89],
    ],
    [
        [0.38, 0.072, 0.027],
        [0.044, 0.028, 0.025],
        [0.96, 0.25, 0.047],
        [0.34, 0.23, 0.13],
        [1.0, 0.53, 0.095],
    ],
];

pub struct Drawables {
    pub start: usize,
    tad_parts: usize,
    pub marker: crate::marker::GroundMarker,
}

impl Drawables {
    pub fn add_to(scene: &mut Scene) -> Result<Self,String> {
        let start = scene.meshes.len();
        let (body_vertices, body_indices) = beveled_box();
        for (actor, palette) in COLORS.iter().enumerate().skip(1) {
            let first_material = scene.materials.len();
            for (i, rgb) in palette.iter().enumerate() {
                scene.materials.push(material(
                    format!("Original duelliste {actor} / matière {i}"),
                    *rgb,
                ));
            }
            for (name, finish) in BODY {
                scene.meshes.push(Mesh {
                    name: format!("Prototype / combattant {actor} / {name}"),
                    vertices: body_vertices.clone(),
                    indices: body_indices.clone(),
                    material: first_material + *finish as usize,
                    world_matrix: IDENTITY,
                });
            }
        }
        let (vertices, indices) = ring();
        let material_index = scene.materials.len();
        scene
            .materials
            .push(material("Indicateur de portée".into(), [1., 0.43, 0.06]));
        scene.meshes.push(Mesh {
            name: "Prototype / indicateur de portée".into(),
            vertices,
            indices,
            world_matrix: IDENTITY,
            material: material_index,
        });
        let tad_parts = crate::skale::append(scene)?;
        let marker=crate::marker::GroundMarker::append(scene)?;
        Ok(Self { start, tad_parts, marker })
    }

    pub fn models(&self, game: &Game, terrain: &Terrain, hide_actor: bool, marker:Option<(Point,u64)>) -> Vec<Mat4> {
        let mut models = Vec::with_capacity(BODY.len() + 1);
        let enemy = Pose::new(
            game.enemy,
            game.now,
            1.07,
            game.outcome == Outcome::Won,
            game::ENEMY_WINDUP,
        );
        enemy.parts(terrain, &mut models);
        if hide_actor || game.tads.is_some() {for m in &mut models {m[13] -= 20000.;}}

        let mut radius = 43.;
        if let Some(impact) = game.enemy_impact {
            let progress = 1. - impact.saturating_sub(game.now) as f32 / game::ENEMY_WINDUP as f32;
            radius += 109. * progress.clamp(0., 1.);
        }
        let [x, y, z] = game.enemy.position;
        models.push(transform([x, y + 3.5, z], [radius, 1., radius]));
        if game.tads.is_some() && (game.peaceful || !game.vitals().actors[game.selected+1].alive()) {
            models.last_mut().unwrap()[13] -= 20000.;
        }
        for i in 0..3 {
            let matrix = game.tads.as_ref().filter(|_| game.vitals().actors[i+1].alive())
                .map(|group| crate::skale::matrix(&group[i].body))
                .unwrap_or_else(|| transform([0.,-20000.,0.],[1.;3]));
            models.extend(std::iter::repeat_n(matrix,self.tad_parts));
        }
        models.extend(self.marker.matrices(terrain,marker,game.now));
        models
    }
}

fn material(name: String, [r, g, b]: [f32; 3]) -> Material {
    Material {
        name,
        base_color: [r, g, b, 1.],
        image: None,
        alpha_cutoff: 0.,
        alpha_blend: false,
        double_sided: false,
    }
}

#[derive(Clone, Copy)]
struct Pose {
    fighter: Fighter,
    size: f32,
    bob: f32,
    wobble: f32,
    swing: f32,
    dead: bool,
}

impl Pose {
    fn new(fighter: Fighter, now: u64, size: f32, dead: bool, windup: u64) -> Self {
        let idle = ((now % 2300) as f32 / 2300. * TAU).sin();
        let bob = 1.8 * idle * (1. - fighter.gait) + 4. * fighter.stride.sin().abs() * fighter.gait;
        let wobble = fighter
            .hurt_at
            .map_or(0., |at| (1. - now.saturating_sub(at) as f32 / 240.).max(0.));
        let duration = windup + 260;
        let swing = fighter.swing(now, duration).map_or(0., |t| {
            let elapsed = t * duration as f32;
            let release = (windup - 65) as f32;
            if elapsed < release {
                -0.9 * (elapsed / release)
            } else if elapsed < windup as f32 {
                -0.9 + 2.02 * ((elapsed - release) / 65.)
            } else {
                1.12 * (1. - (elapsed - windup as f32) / 260.)
            }
        });
        Self {
            fighter,
            size,
            bob,
            wobble,
            swing,
            dead,
        }
    }

    fn parts(self, terrain: &Terrain, out: &mut Vec<Mat4>) {
        let mut body = Vec::with_capacity(BODY.len());
        let y = self.bob;
        body.push(transform(
            [0., 103. + y, -4. * self.wobble],
            [64., 52., 42.],
        )); // torso
        body.push(transform([0., 72. + y, 0.], [52., 25., 39.]));
        body.push(transform(
            [0., 147. + y, -7. * self.wobble],
            [36., 35., 36.],
        )); // helmet
        body.push(transform(
            [0., 149. + y, 16. - 7. * self.wobble],
            [26., 9., 7.],
        )); // visor
        body.push(transform([0., 125. + y, 1.], [44., 12., 43.])); // scarf
        body.push(transform([0., 105. + y, -27.], [39., 43., 25.])); // pack

        let walk = self.fighter.stride.sin() * self.fighter.gait;
        let mut right_hand = [0.; 3];
        for side in [-1., 1.] {
            let motion = walk * side;
            let attack = if side > 0. {
                self.swing
            } else {
                -self.swing * 0.24
            };
            let shoulder = [side * 36., 120. + y, 0.];
            let elbow = [
                side * (42. + attack.abs() * 8.),
                97. + y + attack.abs() * 9.,
                motion * 19. + attack * 27.,
            ];
            let hand = [
                side * (36. - 18. * attack.max(0.)),
                77. + y + attack.abs() * 30.,
                9. + motion * 29. + attack * 47.,
            ];
            body.push(bone(shoulder, elbow, 22., 24.));
            body.push(bone(elbow, hand, 17., 17.));
            body.push(transform(hand, [19., 17., 19.]));
            if side > 0. {
                right_hand = hand;
            }
        }

        for side in [-1., 1.] {
            let phase = self.fighter.stride + if side > 0. { std::f32::consts::PI } else { 0. };
            let forward = phase.cos() * self.fighter.gait;
            let lift = phase.sin().max(0.) * 16. * self.fighter.gait;
            let foot_xz = [side * 19., forward * 29.];
            let [x, _, z] = self.world([foot_xz[0], 0., foot_xz[1]]);
            let floor = terrain.sample([x, z]).map_or(0., |point| {
                ((point.height - self.fighter.position[1]) / self.size).clamp(-24., 24.)
            });
            let hip = [side * 17., 70. + y, 0.];
            let knee = [
                side * 18.,
                41. + lift * 0.55 + floor * 0.5,
                10. + forward * 14.,
            ];
            let ankle = [foot_xz[0], 10. + lift + floor, foot_xz[1]];
            body.push(bone(hip, knee, 23., 24.));
            body.push(bone(knee, ankle, 20., 22.));
            body.push(transform(
                [ankle[0], ankle[1], ankle[2] + 7.],
                [24., 18., 38.],
            ));
        }

        let tip = add(
            right_hand,
            [
                17. - 37. * self.swing.max(0.),
                35. + 23. * self.swing.abs(),
                32. + 34. * self.swing,
            ],
        );
        let pivot = add(right_hand, scale(subtract(tip, right_hand), 0.30));
        body.push(bone(add(right_hand, [0., -16., -10.]), pivot, 10., 10.));
        body.push(bone(pivot, tip, 16., 11.));
        body.push(transform(pivot, [22., 7., 18.]));

        for local in body {
            let mut world = [0.; 16];
            for col in 0..3 {
                let i = col * 4;
                let p = self.vector([local[i], local[i + 1], local[i + 2]]);
                world[i..i + 3].copy_from_slice(&p);
            }
            world[12..15].copy_from_slice(&self.world([local[12], local[13], local[14]]));
            world[15] = 1.;
            out.push(world);
        }
    }

    fn vector(self, [x, y, z]: Point) -> Point {
        let (x, y, z) = if self.dead { (x, z, -y) } else { (x, y, z) };
        let (s, c) = self.fighter.yaw.sin_cos();
        scale([c * x + s * z, y, c * z - s * x], self.size)
    }

    fn world(self, p: Point) -> Point {
        let mut origin = self.fighter.position;
        if self.dead {
            origin[1] += 42.;
        }
        add(origin, self.vector(p))
    }
}

fn transform(p: Point, s: Point) -> Mat4 {
    [
        s[0], 0., 0., 0., 0., s[1], 0., 0., 0., 0., s[2], 0., p[0], p[1], p[2], 1.,
    ]
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn subtract(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, k: f32) -> Point {
    a.map(|v| v * k)
}
fn dot(a: Point, b: Point) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(p: Point) -> Point {
    scale(p, dot(p, p).sqrt().recip())
}
fn bone(a: Point, b: Point, width: f32, depth: f32) -> Mat4 {
    let axis = subtract(b, a);
    let y = norm(axis);
    let x = norm(cross(
        y,
        if y[2].abs() > 0.93 {
            [0., 1., 0.]
        } else {
            [0., 0., 1.]
        },
    ));
    let z = cross(x, y);
    let p = scale(add(a, b), 0.5);
    let [x, y, z] = [scale(x, width), axis, scale(z, depth)];
    [
        x[0], x[1], x[2], 0., y[0], y[1], y[2], 0., z[0], z[1], z[2], 0., p[0], p[1], p[2], 1.,
    ]
}

fn beveled_box() -> (Vec<Vertex>, Vec<u32>) {
    let corners = [
        [-0.36, -0.5],
        [0.36, -0.5],
        [0.5, -0.36],
        [0.5, 0.36],
        [0.36, 0.5],
        [-0.36, 0.5],
        [-0.5, 0.36],
        [-0.5, -0.36],
    ];
    let rings = [(-0.5, 0.79), (-0.36, 1.), (0.36, 1.), (0.5, 0.79)]
        .map(|(y, s)| corners.map(|[x, z]| [x * s, y, z * s]));
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut face = |pts: &[Point]| {
        let normal = norm(cross(subtract(pts[1], pts[0]), subtract(pts[2], pts[0])));
        let forward = dot(normal, pts[0]) > 0.;
        let normal = if forward { normal } else { scale(normal, -1.) };
        let base = vertices.len() as u32;
        vertices.extend(pts.iter().map(|&position| Vertex {
            position,
            normal,
            uv: [0.; 2],
        }));
        for i in 1..pts.len() as u32 - 1 {
            indices.extend(if forward {
                [base, base + i, base + i + 1]
            } else {
                [base, base + i + 1, base + i]
            });
        }
    };
    face(&rings[0]);
    face(&rings[3]);
    for rows in rings.windows(2) {
        for a in 0..8 {
            let b = (a + 1) % 8;
            face(&[rows[0][a], rows[0][b], rows[1][b], rows[1][a]]);
        }
    }
    (vertices, indices)
}

fn ring() -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for i in 0..48 {
        let angle = i as f32 * TAU / 48.;
        let (s, c) = angle.sin_cos();
        vertices.extend([0.92, 1.0].map(|r| Vertex {
            position: [r * c, 0., r * s],
            normal: [0., 1., 0.],
            uv: [0.; 2],
        }));
        let a = 2 * i as u32;
        let b = 2 * ((i + 1) % 48) as u32;
        indices.extend([a, b, a + 1, a + 1, b, b + 1]);
    }
    (vertices, indices)
}
