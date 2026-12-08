use crate::ground::{add, direction, distance, scale, Plane, Terrain};
use std::collections::{BinaryHeap, HashMap};
use std::cmp::Reverse;

// A trail follows the same footprint and grade tests as keyboard movement.
fn clear(terrain: &Terrain, from: Plane, to: Plane) -> bool {
    let count = (distance(from,to)/6.).ceil().max(1.) as usize;
    let delta = crate::ground::subtract(to,from);
    let mut previous = from;
    (1..=count).all(|i| {
        let next = add(from,scale(delta,i as f32/count as f32));
        let ok=terrain.can_step(previous,next);
        previous=next;
        ok
    })
}
pub fn find(terrain: &Terrain, from: Plane, to: Plane) -> Result<Vec<Plane>,String> {
    if clear(terrain,from,to) {return Ok(vec![to]);}
    type Cell=(i32,i32);
    let pos=|(x,y):Cell|add(from,[x as f32*48.,y as f32*48.]);
    let estimate=|c|distance(pos(c),to) as i32;
    let mut queue=BinaryHeap::from([Reverse((estimate((0,0)),0,(0,0)))]);
    let mut parents=HashMap::from([((0,0),((0,0),0))]);
    while let Some(Reverse((_,cost,cell)))=queue.pop() {
        if parents[&cell].1 != cost {continue;}
        if estimate(cell)<110 && clear(terrain,pos(cell),to) {
            let mut cursor=cell;
            let mut path=vec![to];
            while cursor!=(0,0) {path.push(pos(cursor));cursor=parents[&cursor].0;}
            path.reverse();
            return Ok(path);
        }
        if parents.len()>100000 {break;}
        for (x,y) in [(-1,-1),(-1,0),(-1,1),(0,-1),(0,1),(1,-1),(1,0),(1,1)] {
            let next=(cell.0+x,cell.1+y);
            let score=cost+if x*y==0 {48} else {68};
            if parents.get(&next).is_some_and(|p|p.1<=score) || !clear(terrain,pos(cell),pos(next)) {continue;}
            parents.insert(next,(cell,score));
            queue.push(Reverse((score+estimate(next),score,next)));
        }
    }
    Err(format!("No walkable trail from {from:?} to {to:?}"))
}
#[derive(Default)]
pub struct Trail { pub objective: bool, points: std::collections::VecDeque<Plane> }
impl Trail {
    pub fn active(&self)->bool {!self.points.is_empty()}
    pub fn from_points(points: Vec<Plane>) -> Self {Self { objective: true, points:points.into() }}
    pub fn to_ground(terrain: &Terrain, from: Plane, target: Plane) -> Result<Self,String> {
        Ok(Self { objective:false, points:find(terrain,from,target)?.into() })
    }

    pub fn movement(&mut self, here:Plane) -> Plane {
        while let Some(&next)=self.points.front() {
            let remaining=distance(here,next);
            let step = crate::game::PLAYER_SPEED * crate::game::TICK_MS as f32 / 1000.;
            if remaining>0.08 {return scale(direction(here,next),(remaining/step).min(1.));}
            self.points.pop_front();
        }
        [0.;2]
    }
}
