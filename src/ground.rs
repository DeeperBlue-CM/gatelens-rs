//! Collision against the exact triangles of the loaded MFT179673 terrain mesh.
use crate::data::Scene;

pub type Point = [f32; 3];
pub type Plane = [f32; 2];
const WIDTH: usize = 416;
const HEIGHT: usize = 512;
const ORIGIN: Plane = [-18432., 24576.];
const SPACING: f32 = 96.;
const MAX_GRADE: f32 = 0.78; // about 38 degrees
pub const BODY_RADIUS: f32 = 30.;
pub const IDENTITY: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

#[derive(Clone, Copy, Debug)]
pub struct Support {
    pub height: f32,
    pub grade: f32,
}

pub struct Terrain {
    heights: Vec<f32>,
    pub navigation: Option<crate::surfaces::Surfaces>,
}

impl Terrain {
    pub fn from_scene(scene: &Scene) -> Result<Self, String> {
        let mesh = scene
            .meshes
            .iter()
            .find(|m| m.name.starts_with("Terrain113021"))
            .ok_or("Maillage du terrain absent")?;
        if mesh.world_matrix != IDENTITY
            || mesh.vertices.len() != WIDTH * HEIGHT
            || mesh.indices.len() != (WIDTH - 1) * (HEIGHT - 1) * 6
        {
            return Err("Dimensions ou repère du terrain inattendus".into());
        }
        let mut heights = Vec::with_capacity(mesh.vertices.len());
        for (i, vertex) in mesh.vertices.iter().enumerate() {
            let [x, y, z] = vertex.position;
            if x != ORIGIN[0] + (i % WIDTH) as f32 * SPACING
                || z != ORIGIN[1] - (i / WIDTH) as f32 * SPACING
                || !y.is_finite()
            {
                return Err(format!("Sommet de terrain invalide à l'index {i}"));
            }
            heights.push(y);
        }
        for (i, cell) in mesh.indices.chunks_exact(6).enumerate() {
            let a = (i / (WIDTH - 1) * WIDTH + i % (WIDTH - 1)) as u32;
            let stride = WIDTH as u32;
            if cell != [a, a + 1, a + stride, a + 1, a + stride + 1, a + stride] {
                return Err(format!("Topologie du terrain inattendue à la cellule {i}"));
            }
        }
        Ok(Self { heights, navigation: None })
    }

    pub fn sample(&self, [x, z]: Plane) -> Option<Support> {
        let [u, v] = grid([x, z]);
        if !u.is_finite()
            || !v.is_finite()
            || !(0. ..=(WIDTH - 1) as f32).contains(&u)
            || !(0. ..=(HEIGHT - 1) as f32).contains(&v)
        {
            return None;
        }
        let c = (u.floor() as usize).min(WIDTH - 2);
        let r = (v.floor() as usize).min(HEIGHT - 2);
        let (u, v) = (u - c as f32, v - r as f32);
        let i = r * WIDTH + c;
        let [a, b, c, d] = [i, i + 1, i + WIDTH, i + WIDTH + 1].map(|j| self.heights[j]);
        let (height, du, dv) = if u + v <= 1. {
            (a + (b - a) * u + (c - a) * v, b - a, c - a)
        } else {
            (d + (c - d) * (1. - u) + (b - d) * (1. - v), d - c, d - b)
        };
        Some(Support {
            height,
            grade: du.hypot(dv) / SPACING,
        })
    }

    pub fn point(&self, at: Plane) -> Option<Point> {
        let mut height=self.sample(at)?.height;
        if self.navigation.as_ref().and_then(|n|n.layer(at)) == Some(22) {
            // The plane-22 deck crosses the ravine on placed model 112483.
            // Use the recovered flat slab level, blending into the terrain at its ends.
            let z=at[1];
            let blend=((z-355.).min(1396.-z)/125.).clamp(0.,1.);
            height += (height.max(797.)-height)*blend;
        }
        Some([at[0],height,at[1]])
    }

    pub fn pick_ground(&self, eye: Point, ray: Point, far: f32) -> Option<Plane> {
        // The camera is close to the actor. A short ray step also resolves the
        // raised bridge deck returned by point(), which crosses the terrain.
        let at = |t: f32| [eye[0]+ray[0]*t,eye[2]+ray[2]*t];
        let clearance = |t| self.point(at(t)).map(|p|eye[1]+ray[1]*t-p[1]);
        let mut previous = 0.;
        let mut above = clearance(previous).is_some_and(|h|h>=0.);
        for step in 1..=(far.min(60_000.)/8.).ceil() as usize {
            let t = step as f32 * 8.;
            let h = clearance(t);
            if above && h.is_some_and(|v|v<=0.) {
                let (mut lo,mut hi)=(previous,t);
                for _ in 0..15 {
                    let mid=(lo+hi)*0.5;
                    if clearance(mid).is_some_and(|v|v>0.) {lo=mid;} else {hi=mid;}
                }
                let hit=at(hi);
                return self.can_step(hit,hit).then_some(hit);
            }
            above = h.is_some_and(|v|v>=0.);
            previous=t;
        }
        None
    }

    fn walkable_segment(&self, from: Plane, to: Plane) -> bool {
        let [u0, v0] = grid(from);
        let [u1, v1] = grid(to);
        let mut cuts = [0.0; 5];
        let mut count = 1;
        // Each simulation step is short enough to cross at most one of each
        // grid-line family, including the diagonal actually used by the GLB.
        for (a, b) in [(u0, u1), (v0, v1), (u0 + v0, u1 + v1)] {
            let boundary = a.min(b).floor() + 1.;
            if a.min(b) < boundary && boundary < a.max(b) {
                cuts[count] = (boundary - a) / (b - a);
                count += 1;
            }
        }
        cuts[count] = 1.;
        cuts[..=count].sort_by(f32::total_cmp);
        let valid = |t: f32| {
            let p = [
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ];
            self.sample(p)
                .is_some_and(|support| support.grade <= MAX_GRADE)
        };
        valid(1.)
            && cuts[..=count]
                .windows(2)
                .all(|edge| edge[1] - edge[0] < 1e-6 || valid((edge[0] + edge[1]) * 0.5))
    }

    pub fn can_step(&self, from: Plane, to: Plane) -> bool {
        let step = distance(from, to);
        if !step.is_finite() || step > 16. {
            return false;
        }
        if let Some(nav)=&self.navigation {
            let mid=scale(add(from,to),0.5);
            return [from,mid,to].into_iter().all(|p|nav.layer(p).is_some());
        }
        self.ground_step(from,to)
    }

    pub fn ground_step(&self, from:Plane, to:Plane) -> bool {
        if distance(from,to)>16. {return false;}
        // A simple swept footprint made from centre and eight perimeter traces.
        let diagonal = BODY_RADIUS * std::f32::consts::FRAC_1_SQRT_2;
        [
            [0., 0.],
            [BODY_RADIUS, 0.],
            [-BODY_RADIUS, 0.],
            [0., BODY_RADIUS],
            [0., -BODY_RADIUS],
            [diagonal, diagonal],
            [-diagonal, diagonal],
            [diagonal, -diagonal],
            [-diagonal, -diagonal],
        ]
        .into_iter()
        .all(|offset| self.walkable_segment(add(from, offset), add(to, offset)))
    }
}

pub fn add(a: Plane, b: Plane) -> Plane {
    [a[0] + b[0], a[1] + b[1]]
}
pub fn subtract(a: Plane, b: Plane) -> Plane {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn length(p: Plane) -> f32 {
    p[0].hypot(p[1])
}
pub fn distance(a: Plane, b: Plane) -> f32 {
    length(subtract(a, b))
}
pub fn scale(p: Plane, k: f32) -> Plane {
    [p[0] * k, p[1] * k]
}
pub fn horizontal(p: Point) -> Plane {
    [p[0], p[2]]
}
pub fn direction(a: Plane, b: Plane) -> Plane {
    let delta = subtract(b, a);
    let norm = length(delta);
    if norm > 0. {
        scale(delta, norm.recip())
    } else {
        [0.; 2]
    }
}
fn grid([x, z]: Plane) -> Plane {
    [(x - ORIGIN[0]) / SPACING, (ORIGIN[1] - z) / SPACING]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_use_both_of_the_rendered_triangles() {
        let mut terrain = Terrain {
            heights: vec![0.; WIDTH * HEIGHT], navigation: None,
        };
        terrain.heights[1] = 48.;
        terrain.heights[WIDTH] = 24.;
        terrain.heights[WIDTH + 1] = 96.;
        let at = |u, v| [ORIGIN[0] + u, ORIGIN[1] - v];
        assert_eq!(terrain.sample(at(24., 24.)).unwrap().height, 18.);
        assert_eq!(terrain.sample(at(72., 72.)).unwrap().height, 66.);
        assert!(terrain.sample(at(-1., 16.)).is_none());
    }

    #[test]
    fn click_routes_around_a_blocked_ridge() {
        let mut terrain=Terrain {heights:vec![0.;WIDTH*HEIGHT],navigation:None};
        for r in 5..=10 {terrain.heights[r*WIDTH+8]=320.;}
        let from=[ORIGIN[0]+5.*SPACING, ORIGIN[1]-7.*SPACING];
        let to=[ORIGIN[0]+11.*SPACING,from[1]];
        let eye=[to[0],720.,to[1]];
        let hit=terrain.pick_ground(eye,[0.,-1.,0.],2000.).unwrap();
        assert_eq!(hit,to);
        assert!(terrain.pick_ground(eye,[0.,1.,0.],1000.).is_none());
        let points=crate::trail::find(&terrain,from,hit).unwrap();
        assert!(points.len()>1 && points.last()==Some(&to));
        let mut route=crate::trail::Trail::from_points(points);
        let mut here=from;
        for _ in 0..1000 {
            let input=route.movement(here);
            if !route.active() {break;}
            let next=add(here,scale(input,crate::game::PLAYER_SPEED*crate::game::TICK_MS as f32/1000.));
            assert!(terrain.can_step(here,next));
            here=next;
        }
        assert!(distance(here,to)<0.1);
    }

    #[test]
    fn swept_footprint_blocks_steep_triangles() {
        let mut terrain = Terrain {
            heights: vec![0.; WIDTH * HEIGHT], navigation: None,
        };
        for r in 0..HEIGHT {
            terrain.heights[r * WIDTH + 3] = 300.;
        }
        let at = |u| [ORIGIN[0] + u, ORIGIN[1] - 144.];
        assert!(terrain.can_step(at(140.), at(150.)));
        // Centre still lies on the flat cell, the leading edge enters the cliff.
        assert!(terrain.sample(at(170.)).unwrap().grade < 0.001);
        assert!(!terrain.can_step(at(160.), at(170.)));
        assert!(!terrain.can_step(at(140.), at(190.)));
    }
}
