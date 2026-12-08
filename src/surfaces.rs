use crate::ground::Plane;
use gw1_dat_inspector::navigation::{Navigation,Trapezoid};
use std::collections::HashMap;

pub struct Surfaces {
    cells: HashMap<(i32,i32),Vec<usize>>,
    traps: Vec<(usize,Trapezoid)>,
}
fn cell(x:f32)->i32 {(x/256.).floor() as i32}
impl Surfaces {
    pub fn from_nav(nav:Navigation)->Self {
        let mut result=Self{cells:HashMap::new(),traps:Vec::new()};
        for (plane,p) in nav.planes.into_iter().enumerate() {
            if plane!=0 && plane!=22 {continue}
            for trap in p.trapezoids {
                let [zt,zb,xtl,xtr,xbl,xbr]=trap.coordinates;
                if zt<=zb {continue}
                let index=result.traps.len();
                for z in cell(zb)..=cell(zt) {for x in cell(xtl.min(xbl))..=cell(xtr.max(xbr)) {
                    result.cells.entry((x,z)).or_default().push(index);
                }}
                result.traps.push((plane,trap));
            }
        }
        result
    }
    pub fn layer(&self,[x,z]:Plane)->Option<usize> {
        self.cells.get(&(cell(x),cell(z)))?.iter().rev().map(|&i|&self.traps[i])
            .find_map(|(plane,t)|t.contains(x,z).then_some(*plane))
    }
}
