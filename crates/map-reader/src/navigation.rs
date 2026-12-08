//! Version-12 navigation records: plane-local graph and trapezoid geometry.
//! Based on attributed public format research, checked against local map records.
//! Portal encoding and cross-plane transitions remain unimplemented.
use super::{float, word};
use std::collections::VecDeque;
pub const NO_NEIGHBOR: u32 = u32::MAX;
pub const MAX_PLANES: usize = 4096;
pub const MAX_TRAPEZOIDS: usize = 1_000_000;

#[derive(Debug)]
pub struct Trapezoid {
    pub neighbors: [u32; 4],
    pub portal_raw: u32,
    /// [top_z, bottom_z, top_left_x, top_right_x, bottom_left_x, bottom_right_x]
    pub coordinates: [f32; 6],
}
impl Trapezoid {
    pub fn centroid(&self) -> [f32; 2] {
        let [yt, yb, xtl, xtr, xbl, xbr] = self.coordinates;
        // Interior representative point; arithmetic mean is not an area centroid.
        [(xtl + xtr + xbl + xbr) * 0.25, (yt + yb) * 0.5]
    }
    pub fn contains(&self, x: f32, z: f32) -> bool {
        if !x.is_finite() || !z.is_finite() {
            return false;
        }
        let [yt, yb, xtl, xtr, xbl, xbr] = self.coordinates;
        // Zero-height records are preserved, but have no walkable interior.
        if yt <= yb || z < yb || z > yt {
            return false;
        }
        let f = (z - yb) / (yt - yb);
        x >= xbl + (xtl - xbl) * f && x <= xbr + (xtr - xbr) * f
    }
}
#[derive(Debug)]
pub struct Plane {
    pub counts: [u32; 8],
    pub trapezoids: Vec<Trapezoid>,
}
#[derive(Debug)]
pub struct Navigation {
    pub version: u32,
    pub sequence: u32,
    pub planes: Vec<Plane>,
}
impl Navigation {
    /// Returns all overlapping planes; a 2D coordinate cannot identify elevation.
    pub fn locate(&self, x: f32, z: f32) -> Vec<(usize, usize)> {
        self.planes
            .iter()
            .enumerate()
            .flat_map(|(p, plane)| {
                plane
                    .trapezoids
                    .iter()
                    .enumerate()
                    .filter_map(move |(t, trap)| trap.contains(x, z).then_some((p, t)))
            })
            .collect()
    }
    /// Breadth-first plane-local topology route, not a smoothed motion path.
    pub fn route(&self, plane: usize, start: usize, end: usize) -> Option<Vec<usize>> {
        let traps = &self.planes.get(plane)?.trapezoids;
        if start >= traps.len() || end >= traps.len() {
            return None;
        }
        let mut parent = vec![usize::MAX; traps.len()];
        parent[start] = start;
        let mut queue = VecDeque::from([start]);
        while let Some(i) = queue.pop_front() {
            if i == end {
                let mut result = vec![i];
                let mut t = i;
                while t != start {
                    t = parent[t];
                    result.push(t);
                }
                result.reverse();
                return Some(result);
            }
            for &n in &traps[i].neighbors {
                if n != NO_NEIGHBOR {
                    let n = n as usize;
                    if n < traps.len() && parent[n] == usize::MAX {
                        parent[n] = i;
                        queue.push_back(n);
                    }
                }
            }
        }
        None
    }
}
struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        let end = self
            .position
            .checked_add(n)
            .ok_or("Navigation offset overflow")?;
        let v = self
            .data
            .get(self.position..end)
            .ok_or("Truncated navigation field")?;
        self.position = end;
        Ok(v)
    }
    fn tag(
        &mut self,
        expected: Option<u8>,
        override_size: Option<usize>,
    ) -> Result<(u8, u32, &'a [u8]), &'static str> {
        let header = self.take(5)?;
        let tag = header[0];
        let declared = word(header, 1)?;
        if expected.is_some_and(|e| e != tag) {
            return Err("Unexpected navigation tag");
        }
        let body = self.take(override_size.unwrap_or(declared as usize))?;
        Ok((tag, declared, body))
    }
}
pub fn parse_navigation(data: &[u8]) -> Result<Navigation, &'static str> {
    if word(data, 0)? != 0xeefe704c {
        return Err("Invalid navigation signature");
    }
    let version = word(data, 4)?;
    if version != 12 {
        return Err("Unsupported navigation version");
    }
    let sequence = word(data, 8)?;
    let mut c = Cursor { data, position: 12 };
    let mut planes = None;
    let mut terminated = false;
    while c.position < data.len() {
        let (tag, size, body) = c.tag(None, None)?;
        if tag == 255 {
            if size != 0 || c.position != data.len() {
                return Err("Invalid navigation terminator");
            }
            terminated = true;
            break;
        }
        if tag != 8 {
            continue;
        }
        if planes.is_some() {
            return Err("Duplicate navigation planes");
        }
        let count = word(body, 0)? as usize;
        if count > MAX_PLANES {
            return Err("Navigation plane limit exceeded");
        }
        let mut pc = Cursor {
            data: body,
            position: 4,
        };
        let mut list = Vec::with_capacity(count);
        let mut total = 0usize;
        for _ in 0..count {
            let (_, size, counts) = pc.tag(Some(0), None)?;
            if size != 32 {
                return Err("Invalid navigation count field");
            }
            let mut counters = [0u32; 8];
            for (i, v) in counters.iter_mut().enumerate() {
                *v = word(counts, i * 4)?;
            }
            let n = counters[2] as usize;
            total = total.checked_add(n).ok_or("Trapezoid count overflow")?;
            if total > MAX_TRAPEZOIDS {
                return Err("Trapezoid limit exceeded");
            }
            // Observed serialized tag 11 reports 16 bytes per item, but stores 8.
            // Reject other count/size relations rather than guessing their layout.
            let physical = (counters[0] as usize)
                .checked_mul(8)
                .ok_or("Auxiliary count overflow")?;
            let (_, declared, _) = pc.tag(Some(11), Some(physical))?;
            if physical.checked_mul(2) != Some(declared as usize) {
                return Err("Unknown navigation auxiliary layout");
            }
            let (_, size, _) = pc.tag(Some(1), None)?;
            if (counters[1] as usize).checked_mul(8) != Some(size as usize) {
                return Err("Vector count/size mismatch");
            }
            let (_, size, traps) = pc.tag(Some(2), None)?;
            if n.checked_mul(44) != Some(size as usize) {
                return Err("Trapezoid count/size mismatch");
            }
            let mut trapezoids = Vec::with_capacity(n);
            for row in traps.chunks_exact(44) {
                let neighbors = [word(row, 0)?, word(row, 4)?, word(row, 8)?, word(row, 12)?];
                if neighbors
                    .iter()
                    .any(|&v| v != NO_NEIGHBOR && v as usize >= n)
                {
                    return Err("Neighbor outside plane");
                }
                let mut coordinates = [0.; 6];
                for (i, v) in coordinates.iter_mut().enumerate() {
                    *v = float(row, 20 + i * 4)?;
                }
                if coordinates[0] < coordinates[1]
                    || coordinates[2] > coordinates[3]
                    || coordinates[4] > coordinates[5]
                {
                    return Err("Inverted navigation trapezoid");
                }
                trapezoids.push(Trapezoid {
                    neighbors,
                    portal_raw: word(row, 16)?,
                    coordinates,
                });
            }
            for tag in [3, 4, 5, 6, 10, 9] {
                pc.tag(Some(tag), None)?;
            }
            list.push(Plane {
                counts: counters,
                trapezoids,
            });
        }
        if pc.position != body.len() {
            return Err("Unconsumed navigation plane bytes");
        }
        planes = Some(list);
    }
    if !terminated {
        return Err("Missing navigation terminator");
    }
    Ok(Navigation {
        version,
        sequence,
        planes: planes.ok_or("Missing navigation planes")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tag(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
        out.push(tag);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    fn fixture() -> Vec<u8> {
        let mut planes = 1u32.to_le_bytes().to_vec();
        let mut counts = Vec::new();
        for n in [1u32, 0, 3, 0, 0, 0, 0, 0] {
            counts.extend(n.to_le_bytes());
        }
        tag(&mut planes, 0, &counts);
        planes.push(11);
        planes.extend(16u32.to_le_bytes());
        planes.extend([0; 8]);
        tag(&mut planes, 1, &[]);
        let mut traps = Vec::new();
        for (neighbors, coords) in [
            (
                [1, NO_NEIGHBOR, NO_NEIGHBOR, NO_NEIGHBOR],
                [1f32, 0., 0., 1., 0., 1.],
            ),
            (
                [0, NO_NEIGHBOR, NO_NEIGHBOR, NO_NEIGHBOR],
                [1f32, 0., 1., 2., 1., 2.],
            ),
            ([NO_NEIGHBOR; 4], [1f32, 0., 4., 5., 4., 5.]),
        ] {
            for v in neighbors {
                traps.extend(v.to_le_bytes());
            }
            traps.extend(NO_NEIGHBOR.to_le_bytes());
            for f in coords {
                traps.extend(f.to_le_bytes());
            }
        }
        tag(&mut planes, 2, &traps);
        for t in [3, 4, 5, 6, 10, 9] {
            tag(&mut planes, t, &[]);
        }
        let mut data = Vec::new();
        for v in [0xeefe704cu32, 12, 1] {
            data.extend(v.to_le_bytes());
        }
        tag(&mut data, 8, &planes);
        tag(&mut data, 255, &[]);
        data
    }
    #[test]
    fn graph_and_point_queries() {
        let nav = parse_navigation(&fixture()).unwrap();
        assert_eq!(nav.locate(0.5, 0.5), [(0, 0)]);
        assert!(nav.locate(f32::NAN, 0.5).is_empty());
        assert_eq!(nav.route(0, 0, 1), Some(vec![0, 1]));
        assert_eq!(nav.route(0, 0, 2), None);
        assert_eq!(nav.route(5, 0, 0), None);
    }
    #[test]
    fn rejects_truncation_and_unknown_version() {
        let d = fixture();
        for n in 0..d.len() {
            assert!(parse_navigation(&d[..n]).is_err(), "{n}");
        }
        let mut d = d;
        d[4..8].copy_from_slice(&13u32.to_le_bytes());
        assert!(parse_navigation(&d).is_err());
    }
    #[test]
    fn rejects_outside_neighbor_and_nonfinite_geometry() {
        let mut d = fixture();
        let trap_start = 17 + 4 + 37 + 13 + 5 + 5;
        d[trap_start..trap_start + 4].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(parse_navigation(&d).unwrap_err(), "Neighbor outside plane");
        let mut d = fixture();
        d[trap_start + 20..trap_start + 24].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(parse_navigation(&d).is_err());
    }
    #[test]
    fn rejects_auxiliary_size_mismatch() {
        let mut d = fixture();
        d[59..63].copy_from_slice(&8u32.to_le_bytes());
        assert!(parse_navigation(&d).is_err());
    }
}
