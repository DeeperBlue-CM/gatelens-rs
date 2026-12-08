//! Bounded FFNA-2 static geometry candidate from pinned public format research.
//! Offsets are retained for byte-level checking. Materials, skinning, collision,
//! animation and native runtime parity are deliberately unresolved.
use crate::{float, word, MAX_MAP_BYTES};
use std::io::{self, Write};
const MAX_VERTICES: usize = 1_000_000;
const MAX_INDICES: usize = 3_000_000;
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        let end = self.pos.checked_add(n).ok_or("Model offset overflow")?;
        let result = self
            .data
            .get(self.pos..end)
            .ok_or("Truncated model section")?;
        self.pos = end;
        Ok(result)
    }
    fn skip(&mut self, n: usize) -> Result<(), &'static str> {
        self.take(n).map(|_| ())
    }
    fn u32(&mut self) -> Result<u32, &'static str> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<(), &'static str> {
        let len = self.data[self.pos..]
            .iter()
            .position(|&b| b == 0)
            .ok_or("Unterminated model string")?;
        if len > 4096 {
            return Err("Model string exceeds bound");
        };
        self.skip(len + 1)
    }
}
fn half(d: &[u8], p: usize) -> Result<usize, &'static str> {
    Ok(u16::from_le_bytes(
        d.get(p..p + 2)
            .ok_or("Truncated model WORD")?
            .try_into()
            .unwrap(),
    ) as usize)
}
pub fn vertex_stride(dat_fvf: u32) -> usize {
    let f = (dat_fvf & 0xff0) << 4 | (dat_fvf >> 8 & 0x30) | (dat_fvf & 0xf);
    let a = [0, 8, 8, 16, 8, 16, 16, 24, 8, 16, 16, 24, 16, 24, 24, 32];
    let b = [0, 12, 12, 24, 12, 24, 24, 36];
    let c = [0, 12, 4, 16, 12, 24, 16, 28, 4, 16, 8, 20, 16, 28, 20, 32];
    a[(f >> 12 & 15) as usize]
        + a[(f >> 8 & 15) as usize]
        + b[(f >> 4 & 7) as usize]
        + c[(f & 15) as usize]
}
#[derive(Debug)]
pub struct Geometry {
    pub selector: u32,
    pub lod_counts: [usize; 3],
    pub dat_fvf: u32,
    pub stride: usize,
    pub header_offset: usize,
    pub indices_offset: usize,
    pub vertices_offset: usize,
    pub end_offset: usize,
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u16>,
}
#[derive(Debug)]
pub struct Model {
    pub flags: u32,
    pub meshes: Vec<Geometry>,
    pub chunk_offset: usize,
    pub geometry_end: usize,
    pub remaining_geometry_bytes: usize,
    pub chunk_ids: Vec<u32>,
}
fn skip_complex(c: &mut Cursor<'_>) -> Result<(), &'static str> {
    let d = c.take(46)?;
    let flags = word(d, 12)?;
    let n = half(d, 20)?;
    let remainder = if flags & 2 == 0 {
        n.checked_sub(half(d, 40)?)
            .ok_or("Complex model count underflow")?
    } else {
        0
    };
    let v = if flags & 0x40 != 0 {
        n
    } else {
        word(d, 26)? as usize
    };
    let base = (half(d, 38)? + half(d, 36)?) * 2
        + half(d, 34)?
        + word(d, 4)? as usize
        + v
        + word(d, 0)? as usize;
    let payload = (usize::from(d[19]) * 8 + 12) * n
        + ((remainder + word(d, 30)? as usize * 2) * 9
            + base * 2
            + word(d, 42)? as usize
            + word(d, 22)? as usize)
            * 2;
    c.skip(payload)
}
pub fn parse_model(data: &[u8]) -> Result<Model, &'static str> {
    if data.len() > MAX_MAP_BYTES || data.get(..5) != Some(b"ffna\x02") {
        return Err("Not a bounded FFNA-2 model");
    }
    let mut walk = Cursor { data, pos: 5 };
    let mut ids = Vec::new();
    let mut geometry = None;
    while walk.pos < data.len() {
        if ids.len() >= 10000 {
            return Err("Too many model chunks");
        }
        let id = walk.u32()?;
        let size = walk.u32()? as usize;
        let start = walk.pos;
        let payload = walk.take(size)?;
        ids.push(id);
        if id == 4000 {
            if geometry.is_some() {
                return Err("Duplicate model geometry");
            };
            geometry = Some((start, payload));
        }
    }
    let (origin, payload) = geometry.ok_or("Model has no geometry")?;
    let mut c = Cursor {
        data: payload,
        pos: 0,
    };
    let h = c.take(84)?;
    let flags = word(h, 8)?;
    let count = word(h, 68)? as usize;
    if count == 0 || count > 4096 {
        return Err("Model mesh count outside bound");
    }
    c.skip(usize::from(h[48]) * 28)?;
    for _ in 0..half(h, 80)? {
        let d = c.take(24)?;
        let n = word(d, 8)? as usize * 7
            + (word(d, 12)? as usize + word(d, 16)? as usize + word(d, 20)? as usize) * 8;
        c.skip(n)?;
    }
    // Shader records have packed size 8; each texture entry has 9(+1) bytes.
    let extension = usize::from(word(h, 32)? != 0);
    c.skip(usize::from(h[24]) * 8 + usize::from(h[28]) * (9 + extension))?;
    if h[25] > 0 {
        c.skip(
            usize::from(h[25]) * 9 + usize::from(h[29]) * (3 + extension) + usize::from(h[26]) * 8,
        )?;
        for _ in 0..h[26] {
            c.string()?
        }
        c.skip(usize::from(h[30]) * 8)?;
    }
    if flags & 0x20 != 0 {
        c.u32()?;
        let n = c.u32()? as usize;
        if n > 4096 {
            return Err("Complex record count exceeds bound");
        }
        for _ in 0..n {
            skip_complex(&mut c)?
        }
    }
    if flags & 8 != 0 {
        let n = half(h, 82)?;
        if n > 0 {
            let d = c.take(n * 48)?;
            let mut small = 0usize;
            let mut large = 0usize;
            for row in d.chunks_exact(48) {
                small += word(row, 40)? as usize;
                large += word(row, 44)? as usize;
            }
            c.skip(small * 24 + large * 16)?;
        }
    }
    let mut meshes = Vec::new();
    let mut all_vertices = 0usize;
    let mut all_indices = 0usize;
    for _ in 0..count {
        let header_offset = origin + c.pos;
        let d = c.take(36)?;
        let lod = [
            word(d, 4)? as usize,
            word(d, 8)? as usize,
            word(d, 12)? as usize,
        ];
        let n = word(d, 16)? as usize;
        let fvf = word(d, 20)?;
        let stride = vertex_stride(fvf);
        let total = lod[0]
            + if lod[0] != lod[1] { lod[1] } else { 0 }
            + if lod[1] != lod[2] { lod[2] } else { 0 };
        all_vertices = all_vertices.checked_add(n).ok_or("Vertex count overflow")?;
        all_indices = all_indices
            .checked_add(total)
            .ok_or("Index count overflow")?;
        if n == 0
            || all_vertices > MAX_VERTICES
            || all_indices > MAX_INDICES
            || stride < 12
            || fvf & 1 == 0
        {
            return Err("Unsupported/bounded model vertex declaration");
        }
        if lod.iter().any(|v| v % 3 != 0) {
            return Err("Non-triangle model index count");
        }
        let indices_offset = origin + c.pos;
        let bytes = c.take(total * 2)?;
        let indices: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
            .collect();
        if indices.iter().any(|&i| i as usize >= n) {
            return Err("Model index outside vertices");
        }
        let vertices_offset = origin + c.pos;
        let bytes = c.take(n * stride)?;
        let mut positions = Vec::with_capacity(n);
        for row in bytes.chunks_exact(stride) {
            positions.push([float(row, 0)?, -float(row, 8)?, float(row, 4)?]);
        }
        let extra = (word(d, 24)? as usize + word(d, 28)? as usize + word(d, 32)? as usize * 3) * 4;
        c.skip(extra)?;
        meshes.push(Geometry {
            selector: word(d, 0)?,
            lod_counts: lod,
            dat_fvf: fvf,
            stride,
            header_offset,
            indices_offset,
            vertices_offset,
            end_offset: origin + c.pos,
            positions,
            indices,
        });
    }
    c.skip(word(h, 52)? as usize)?;
    Ok(Model {
        flags,
        meshes,
        chunk_offset: origin,
        geometry_end: origin + c.pos,
        remaining_geometry_bytes: payload.len() - c.pos,
        chunk_ids: ids,
    })
}
pub fn write_obj(out: &mut impl Write, model: &Model) -> io::Result<()> {
    writeln!(
        out,
        "# Offline static geometry candidate; materials/animation unresolved"
    )?;
    let mut base = 1usize;
    for (i, m) in model.meshes.iter().enumerate() {
        writeln!(out, "o mesh_{i}")?;
        for p in &m.positions {
            writeln!(out, "v {} {} {}", p[0], p[1], p[2])?;
        }
        for tri in m.indices[..m.lod_counts[0]].chunks_exact(3) {
            writeln!(
                out,
                "f {} {} {}",
                base + tri[0] as usize,
                base + tri[1] as usize,
                base + tri[2] as usize
            )?;
        }
        base += m.positions.len();
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut p = vec![0u8; 84];
        p[68..72].copy_from_slice(&1u32.to_le_bytes());
        for x in [0u32, 3, 3, 3, 3, 1, 0, 0, 0] {
            p.extend(x.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            p.extend(i.to_le_bytes());
        }
        for v in [1f32, 2., 3., 4., 5., 6., 7., 8., 9.] {
            p.extend(v.to_le_bytes());
        }
        let mut file = b"ffna\x02".to_vec();
        file.extend(4000u32.to_le_bytes());
        file.extend((p.len() as u32).to_le_bytes());
        file.extend(p);
        file
    }
    #[test]
    fn triangle_and_lod_alias() {
        let m = parse_model(&fixture()).unwrap();
        assert_eq!(m.meshes[0].positions[0], [1., -3., 2.]);
        assert_eq!(m.meshes[0].indices, [0, 1, 2]);
        assert_eq!(m.remaining_geometry_bytes, 0);
        let mut b = vec![];
        write_obj(&mut b, &m).unwrap();
        assert!(String::from_utf8(b).unwrap().contains("f 1 2 3"));
    }
    #[test]
    fn truncated_and_oversized() {
        let f = fixture();
        for n in 0..f.len() {
            assert!(parse_model(&f[..n]).is_err());
        }
        let mut f = fixture();
        f[13 + 68..13 + 72].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_model(&f).is_err());
    }
    #[test]
    fn reject_invalid_index_and_nan() {
        let mut f = fixture();
        let index = 13 + 84 + 36;
        f[index..index + 2].copy_from_slice(&3u16.to_le_bytes());
        assert!(parse_model(&f).is_err());
        let mut f = fixture();
        f[index + 6..index + 10].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(parse_model(&f).is_err());
    }
    #[test]
    fn reject_unterminated_string() {
        let mut f = fixture();
        f[13 + 25] = 1;
        f[13 + 26] = 1;
        assert!(parse_model(&f).is_err());
    }
    #[test]
    fn reject_duplicate_geometry() {
        let mut f = fixture();
        let chunk = f[5..].to_vec();
        f.extend(chunk);
        assert!(parse_model(&f).is_err());
    }
}
