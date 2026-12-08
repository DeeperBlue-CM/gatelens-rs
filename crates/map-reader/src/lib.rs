//! Bounded offline map parsing from public format notes and verified local samples.
//! This crate is an analysis/reconstruction prototype, not an independent clean room.
use std::io::{self, Write};
pub mod model_attributes;
pub mod model_matrix;
pub mod models;
pub mod navigation;
pub mod placements;

pub const MAX_MAP_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_HEIGHT_CELLS: usize = 4 * 1024 * 1024;

/// Reorder archive's 32x32 blocks into top-down rows. Confirmed independently
/// for DWORD values by emulating client helper 00763970 on synthetic fixtures.
pub fn tile_to_row_major<T: Copy>(
    data: &[T],
    width: usize,
    height: usize,
) -> Result<Vec<T>, &'static str> {
    let cells = width.checked_mul(height).ok_or("Grid size overflow")?;
    if width == 0
        || height == 0
        || width % 32 != 0
        || height % 32 != 0
        || cells > MAX_HEIGHT_CELLS
        || data.len() != cells
    {
        return Err("Unsupported tiled grid dimensions/count");
    }
    let mut result = vec![data[0]; cells];
    let mut pos = 0;
    for by in (0..height).step_by(32) {
        for bx in (0..width).step_by(32) {
            for y in 0..32 {
                let start = (by + y) * width + bx;
                result[start..start + 32].copy_from_slice(&data[pos..pos + 32]);
                pos += 32;
            }
        }
    }
    Ok(result)
}
#[derive(Debug)]
pub struct Terrain {
    pub width: u32,
    pub height: u32,
    pub heights: Vec<f32>,
    pub texture_indices: Vec<u8>,
    pub bounds: Option<[f32; 4]>,
    pub chunk_ids: Vec<u32>,
    pub navigation: Option<navigation::Navigation>,
    pub references: Vec<placements::ReferenceTable>,
    pub placements: Option<placements::Placements>,
}
fn word(data: &[u8], offset: usize) -> Result<u32, &'static str> {
    let end = offset.checked_add(4).ok_or("Offset overflow")?;
    let bytes = data.get(offset..end).ok_or("Truncated DWORD")?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}
fn float(data: &[u8], offset: usize) -> Result<f32, &'static str> {
    let value = f32::from_bits(word(data, offset)?);
    if !value.is_finite() {
        return Err("Nonfinite coordinate/height");
    }
    Ok(value)
}
pub fn parse_map(data: &[u8]) -> Result<Terrain, &'static str> {
    if data.len() > MAX_MAP_BYTES || data.get(..5) != Some(b"ffna\x03") {
        return Err("Not a supported bounded FFNA map");
    }
    let mut pos = 5usize;
    let mut terrain = None;
    let mut bounds = None;
    let mut ids = Vec::new();
    let mut navigation = None;
    let mut references = Vec::new();
    let mut placements = None;
    while pos < data.len() {
        if ids.len() >= 10000 {
            return Err("Too many chunks");
        }
        let id = word(data, pos)?;
        let size = word(data, pos + 4)? as usize;
        pos = pos.checked_add(8).ok_or("Offset overflow")?;
        let end = pos.checked_add(size).ok_or("Chunk length overflow")?;
        let payload = data.get(pos..end).ok_or("Chunk exceeds file")?;
        ids.push(id);
        match id {
            0x2100_0002..=0x2100_0004 => {
                if references
                    .iter()
                    .any(|t: &placements::ReferenceTable| t.chunk_id == id)
                {
                    return Err("Duplicate reference table");
                }
                references.push(placements::parse_references(id, payload)?);
            }
            0x2000_0004 => {
                if placements.is_some() {
                    return Err("Duplicate placement chunk");
                }
                placements = Some(placements::parse_placements(payload)?);
            }
            0x2000_0008 => {
                if navigation.is_some() {
                    return Err("Duplicate navigation chunk");
                }
                navigation = Some(navigation::parse_navigation(payload)?);
            }
            0x2000_000c => {
                if bounds.is_some() {
                    return Err("Duplicate map bounds");
                }
                let b = [
                    float(payload, 5)?,
                    float(payload, 9)?,
                    float(payload, 13)?,
                    float(payload, 17)?,
                ];
                if b[2] <= b[0] || b[3] <= b[1] {
                    return Err("Invalid map bounds");
                }
                bounds = Some(b);
            }
            0x2000_0002 => {
                if terrain.is_some() {
                    return Err("Duplicate terrain chunk");
                }
                let width = word(payload, 13)?;
                let height = word(payload, 17)?;
                if width == 0 || height == 0 {
                    return Err("Zero terrain dimension");
                }
                if width % 32 != 0 || height % 32 != 0 {
                    return Err("Unsupported terrain grid alignment");
                }
                let cells = (width as usize)
                    .checked_mul(height as usize)
                    .ok_or("Cell count overflow")?;
                if cells > MAX_HEIGHT_CELLS {
                    return Err("Height cell limit exceeded");
                }
                let bytes = cells.checked_mul(4).ok_or("Height size overflow")?;
                if word(payload, 40)? as usize != bytes {
                    return Err("Height byte count disagrees with dimensions");
                }
                let end = 44usize.checked_add(bytes).ok_or("Height offset overflow")?;
                let values = payload.get(44..end).ok_or("Truncated heights")?;
                let mut heights = Vec::with_capacity(cells);
                for b in values.chunks_exact(4) {
                    let h = f32::from_le_bytes(b.try_into().unwrap());
                    if !h.is_finite() {
                        return Err("Nonfinite height");
                    }
                    heights.push(h);
                }
                // The following tagged byte array is provisionally terrain texture indices.
                let count = word(payload, end + 1)? as usize;
                if count > MAX_HEIGHT_CELLS {
                    return Err("Texture array limit exceeded");
                }
                let tex_end = (end + 5)
                    .checked_add(count)
                    .ok_or("Texture offset overflow")?;
                if count != cells {
                    return Err("Texture count disagrees with dimensions");
                }
                let texture_indices = payload
                    .get(end + 5..tex_end)
                    .ok_or("Truncated texture array")?
                    .to_vec();
                let heights = tile_to_row_major(&heights, width as usize, height as usize)?;
                let texture_indices =
                    tile_to_row_major(&texture_indices, width as usize, height as usize)?;
                terrain = Some((width, height, heights, texture_indices));
            }
            _ => {} // Preserve unknown chunk IDs; never invent their meanings.
        }
        pos = end;
    }
    let (width, height, heights, texture_indices) = terrain.ok_or("No terrain chunk")?;
    if let Some(p) = &placements {
        if !p.props.is_empty() {
            let refs = references
                .iter()
                .find(|r| r.chunk_id == 0x2100_0004)
                .ok_or("Missing prop reference table")?;
            if p.props
                .iter()
                .any(|v| v.filename_index as usize >= refs.entries.len())
            {
                return Err("Placement reference outside table");
            }
        }
    }
    Ok(Terrain {
        width,
        height,
        heights,
        texture_indices,
        bounds,
        chunk_ids: ids,
        navigation,
        references,
        placements,
    })
}

/// Export sampled topology in a documented coordinate convention.
/// Original heights become -Y; file rows go from maximum Z downward. Spacing
/// is bounds span / dimension, per public renderer and observed 96-unit grids.
/// Original runtime border handling and world orientation still need validation.
pub fn write_obj(terrain: &Terrain, stride: usize, out: &mut impl Write) -> io::Result<()> {
    if stride == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Stride must be positive",
        ));
    }
    let w = terrain.width as usize;
    let h = terrain.height as usize;
    if w == 0 || h == 0 || w.checked_mul(h) != Some(terrain.heights.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid terrain grid",
        ));
    }
    let mut xs: Vec<usize> = (0..w).step_by(stride).collect();
    let mut zs: Vec<usize> = (0..h).step_by(stride).collect();
    if xs.last() != Some(&(w - 1)) {
        xs.push(w - 1);
    }
    if zs.last() != Some(&(h - 1)) {
        zs.push(h - 1);
    }
    let bounds = terrain.bounds.unwrap_or([0., 0., w as f32, h as f32]);
    writeln!(
        out,
        "# Local Guild Wars terrain reconstruction; coordinate convention provisional"
    )?;
    for &z in &zs {
        for &x in &xs {
            let px = bounds[0] + (bounds[2] - bounds[0]) * x as f32 / w as f32;
            let pz = bounds[3] - (bounds[3] - bounds[1]) * z as f32 / h as f32;
            let py = -terrain.heights[z * w + x];
            writeln!(out, "v {px} {py} {pz}")?;
        }
    }
    for z in 0..zs.len().saturating_sub(1) {
        for x in 0..xs.len().saturating_sub(1) {
            let a = z * xs.len() + x + 1;
            let b = a + 1;
            let c = a + xs.len();
            let d = c + 1;
            writeln!(out, "f {a} {b} {c}\nf {b} {d} {c}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut p = vec![0u8; 44];
        p[13..17].copy_from_slice(&32u32.to_le_bytes());
        p[17..21].copy_from_slice(&32u32.to_le_bytes());
        p[40..44].copy_from_slice(&4096u32.to_le_bytes());
        for h in 0..1024 {
            p.extend((h as f32).to_le_bytes());
        }
        p.push(2);
        p.extend(1024u32.to_le_bytes());
        p.extend(vec![0; 1024]);
        let mut d = b"ffna\x03".to_vec();
        d.extend(0x2000_0002u32.to_le_bytes());
        d.extend((p.len() as u32).to_le_bytes());
        d.extend(p);
        d
    }
    #[test]
    fn parses_grid_and_exports_topology() {
        let t = parse_map(&fixture()).unwrap();
        assert_eq!(t.heights[1023], 1023.);
        let mut obj = Vec::new();
        write_obj(&t, 31, &mut obj).unwrap();
        let text = String::from_utf8(obj).unwrap();
        assert_eq!(text.lines().filter(|s| s.starts_with("v ")).count(), 4);
        assert_eq!(text.lines().filter(|s| s.starts_with("f ")).count(), 2);
        assert!(write_obj(&t, 0, &mut Vec::new()).is_err());
    }
    #[test]
    fn rejects_chunk_length_overflow() {
        let mut d = fixture();
        d[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_map(&d).is_err());
    }
    #[test]
    fn rejects_dimension_count_mismatch() {
        let mut d = fixture();
        d[26..30].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_map(&d).is_err());
    }
    #[test]
    fn rejects_nan_and_truncation() {
        let mut d = fixture();
        d[57..61].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(parse_map(&d).is_err());
        assert!(parse_map(&fixture()[..58]).is_err());
    }
    #[test]
    fn rejects_missing_terrain() {
        assert!(parse_map(b"ffna\x03").is_err());
    }
    #[test]
    fn preserves_spacing_orientation_and_upward_faces() {
        let mut t = parse_map(&fixture()).unwrap();
        t.bounds = Some([0., 0., 3072., 3072.]);
        let mut obj = Vec::new();
        write_obj(&t, 31, &mut obj).unwrap();
        let text = String::from_utf8(obj).unwrap();
        let vertices: Vec<Vec<f32>> = text
            .lines()
            .filter(|v| v.starts_with("v "))
            .map(|v| {
                v[2..]
                    .split_whitespace()
                    .map(|n| n.parse().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(vertices[0], [0., 0., 3072.]);
        assert_eq!(vertices[3], [2976., -1023., 96.]);
        // First triangle order has a positive Y component in its surface normal.
        let a = &vertices[0];
        let b = &vertices[1];
        let c = &vertices[2];
        assert!((b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.);
    }
}
