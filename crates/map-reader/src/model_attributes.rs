//! Candidate vertex attributes from pinned public FVF conventions.
//! Group values remain opaque. No material assignment or skinning is inferred.
use crate::{
    float,
    models::{vertex_stride, Model},
};
use std::io::{self, Write};
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub stride: usize,
    pub uv_sets: usize,
    pub flags: u32,
    pub normal_offset: Option<usize>,
    pub tangent_offset: Option<usize>,
    pub uv_offset: usize,
}
pub fn layout(dat: u32) -> Result<Layout, &'static str> {
    if dat & !0x3fff != 0 {
        return Err("Unknown high DAT FVF bits");
    }
    let f = (dat & 0xff0) << 4 | (dat >> 8 & 0x30) | (dat & 15);
    if f & 1 == 0 || f & 0xc8 != 0 || (f & 0x30 != 0 && f & 0x30 != 0x30) {
        return Err("Unsupported attribute FVF flags");
    }
    let uv_mask = (f >> 8) & 255;
    let uv_sets = 32 - uv_mask.leading_zeros();
    if uv_mask != ((1u32 << uv_sets) - 1) {
        return Err("Noncontiguous UV flags");
    }
    let group = f & 2 != 0;
    let normal = f & 4 != 0;
    let tangent = f & 0x30 != 0;
    let prefix = 12 + usize::from(group) * 4;
    let normal_offset = normal.then_some(prefix);
    let tangent_start = prefix + usize::from(normal) * 12;
    let tangent_offset = tangent.then_some(tangent_start);
    let uv_offset = tangent_start + usize::from(tangent) * 24;
    let stride = vertex_stride(dat);
    if uv_offset + uv_sets as usize * 8 != stride {
        return Err("Unknown vertex padding/declaration");
    }
    Ok(Layout {
        stride,
        uv_sets: uv_sets as usize,
        flags: u32::from(group) | (u32::from(normal) << 1) | (u32::from(tangent) << 2),
        normal_offset,
        tangent_offset,
        uv_offset,
    })
}
pub fn convert_vertex(row: &[u8], l: &Layout) -> Result<Vec<u8>, &'static str> {
    if row.len() != l.stride {
        return Err("Vertex attribute length mismatch");
    }
    let mut result = Vec::with_capacity(row.len());
    let mut vector = |offset: usize| -> Result<(), &'static str> {
        for v in [
            float(row, offset)?,
            -float(row, offset + 8)?,
            float(row, offset + 4)?,
        ] {
            result.extend(v.to_le_bytes());
        }
        Ok(())
    };
    vector(0)?;
    // Keep the group word in its original position, without treating it as a bone ID.
    if l.flags & 1 != 0 {
        result.extend_from_slice(&row[12..16]);
    }
    for offset in [
        l.normal_offset,
        l.tangent_offset,
        l.tangent_offset.map(|v| v + 12),
    ]
    .into_iter()
    .flatten()
    {
        for v in [
            float(row, offset)?,
            -float(row, offset + 8)?,
            float(row, offset + 4)?,
        ] {
            result.extend(v.to_le_bytes());
        }
    }
    for offset in (l.uv_offset..row.len()).step_by(4) {
        result.extend(float(row, offset)?.to_le_bytes());
    }
    Ok(result)
}
pub fn write_attributes(out: &mut impl Write, data: &[u8], model: &Model) -> io::Result<()> {
    // Project fixture format GWVA, not the retail asset format.
    out.write_all(b"GWVA")?;
    out.write_all(&1u32.to_le_bytes())?;
    out.write_all(&(model.meshes.len() as u32).to_le_bytes())?;
    for (i, m) in model.meshes.iter().enumerate() {
        let l = layout(m.dat_fvf).map_err(io::Error::other)?;
        for v in [
            i as u32,
            m.dat_fvf,
            m.positions.len() as u32,
            l.uv_sets as u32,
            l.flags,
            m.vertices_offset as u32,
            l.stride as u32,
            0,
        ] {
            out.write_all(&v.to_le_bytes())?;
        }
        let len = m
            .positions
            .len()
            .checked_mul(l.stride)
            .ok_or_else(|| io::Error::other("Attribute count overflow"))?;
        let end = m
            .vertices_offset
            .checked_add(len)
            .ok_or_else(|| io::Error::other("Attribute offset overflow"))?;
        let vertices = data
            .get(m.vertices_offset..end)
            .ok_or_else(|| io::Error::other("Attribute source bounds"))?;
        for row in vertices.chunks_exact(l.stride) {
            out.write_all(&convert_vertex(row, &l).map_err(io::Error::other)?)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observed_declarations() {
        for (d, stride, uv) in [
            (21, 32, 1),
            (23, 36, 1),
            (53, 40, 2),
            (55, 44, 2),
            (117, 48, 3),
            (119, 52, 3),
            (245, 56, 4),
            (247, 60, 4),
            (1013, 72, 6),
            (12341, 64, 2),
            (12405, 72, 3),
            (12407, 76, 3),
            (12533, 80, 4),
            (12535, 84, 4),
        ] {
            let l = layout(d).unwrap();
            assert_eq!((l.stride, l.uv_sets), (stride, uv));
        }
    }
    #[test]
    fn group_and_coordinate_bits() {
        let l = layout(23).unwrap();
        let mut row = Vec::new();
        for x in [1f32, 2., 3.] {
            row.extend(x.to_le_bytes());
        }
        row.extend(0xfedcba98u32.to_le_bytes());
        for x in [0f32, 1., 0., -0.25, 2.] {
            row.extend(x.to_le_bytes());
        }
        let v = convert_vertex(&row, &l).unwrap();
        assert_eq!(&v[12..16], &0xfedcba98u32.to_le_bytes());
        assert_eq!(float(&v, 4).unwrap(), -3.);
        assert_eq!(float(&v, 24).unwrap(), 1.);
        assert_eq!(float(&v, 28).unwrap(), -0.25);
        assert_eq!(float(&v, 32).unwrap(), 2.);
    }
    #[test]
    fn unknown_and_incomplete_declarations() {
        for v in [0u32, 0x80000015, 0x19, 0x25, 0x1015] {
            assert!(layout(v).is_err());
        }
    }
    #[test]
    fn finite_and_exact_length() {
        let l = layout(21).unwrap();
        assert!(convert_vertex(&[0; 31], &l).is_err());
        let mut row = vec![0; 32];
        row[24..28].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert!(convert_vertex(&row, &l).is_err());
    }
}
