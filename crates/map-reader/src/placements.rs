//! Bounded map placement/reference records. Transforms retain unknown fields.
//! Public FFNA_MapFile.h / pch.h research; original runtime parity is pending.
use super::{float, word};
fn short(d: &[u8], p: usize) -> Result<u16, &'static str> {
    let bytes = d
        .get(p..p.checked_add(2).ok_or("Offset overflow")?)
        .ok_or("Truncated WORD")?;
    Ok(u16::from_le_bytes(bytes.try_into().unwrap()))
}
#[derive(Debug)]
pub struct Reference {
    pub id0: u16,
    pub id1: u16,
    pub file_id: u32,
    pub unknown: u16,
}
#[derive(Debug)]
pub struct ReferenceTable {
    pub chunk_id: u32,
    pub entries: Vec<Reference>,
}
pub fn decode_file_id(id0: u16, id1: u16) -> Result<u32, &'static str> {
    if id0 < 256 || id1 < 256 {
        return Err("Invalid encoded file reference");
    }
    Ok((u32::from(id1) - 256) * 0xff00 + (u32::from(id0) - 256) + 1)
}
pub fn parse_references(chunk_id: u32, data: &[u8]) -> Result<ReferenceTable, &'static str> {
    if word(data, 0)? != 0x29939830 || data.get(4) != Some(&1) {
        return Err("Unsupported reference table header");
    }
    let records = data.get(5..).ok_or("Truncated reference table")?;
    if records.len() % 6 != 0 {
        return Err("Truncated reference record");
    }
    let mut entries = Vec::with_capacity(records.len() / 6);
    for r in records.chunks_exact(6) {
        let id0 = short(r, 0)?;
        let id1 = short(r, 2)?;
        entries.push(Reference {
            id0,
            id1,
            file_id: decode_file_id(id0, id1)?,
            unknown: short(r, 4)?,
        });
    }
    Ok(ReferenceTable { chunk_id, entries })
}
#[derive(Debug)]
pub struct PropPlacement {
    pub filename_index: u16,
    pub raw_floats: [f32; 11],
    pub flags: u8,
    pub extra_records: Vec<[u8; 8]>,
}
impl PropPlacement {
    pub fn position(&self) -> [f32; 3] {
        [self.raw_floats[0], -self.raw_floats[2], self.raw_floats[1]]
    }
    /// Raw fields copied to the native prop's up vector (instruction-slice validated).
    pub fn up(&self) -> [f32; 3] {
        [self.raw_floats[3], -self.raw_floats[5], self.raw_floats[4]]
    }
    /// Raw fields copied to the native prop's forward vector. Output uses our offline basis.
    pub fn forward(&self) -> [f32; 3] {
        [self.raw_floats[6], -self.raw_floats[8], self.raw_floats[7]]
    }
    /// Scale field identified statically at 0073bf23 and passed to ModelSetScale.
    /// x87 scale instructions have not been emulated in the placement copy oracle.
    pub fn scale(&self) -> f32 {
        self.raw_floats[9]
    }
}
#[derive(Debug)]
pub struct Placements {
    pub version: u16,
    pub props: Vec<PropPlacement>,
    pub remaining_chunk_bytes: usize,
}
pub fn parse_placements(data: &[u8]) -> Result<Placements, &'static str> {
    if word(data, 0)? != 0x39583392 {
        return Err("Unsupported placement signature");
    }
    let version = short(data, 4)?;
    if version != 17 {
        return Err("Unsupported placement version");
    }
    let size = word(data, 6)? as usize;
    let end = 10usize
        .checked_add(size)
        .ok_or("Placement length overflow")?;
    let array = data.get(10..end).ok_or("Truncated placement array")?;
    let count = short(array, 0)? as usize;
    let mut props = Vec::with_capacity(count);
    let mut p = 2usize;
    for _ in 0..count {
        let head = array.get(p..p + 48).ok_or("Truncated placement record")?;
        p += 48;
        let mut raw_floats = [0.; 11];
        for (i, v) in raw_floats.iter_mut().enumerate() {
            *v = float(head, 2 + i * 4)?;
        }
        let n = head[47] as usize;
        let extra = array
            .get(p..p + n * 8)
            .ok_or("Truncated placement extras")?;
        p += n * 8;
        props.push(PropPlacement {
            filename_index: short(head, 0)?,
            raw_floats,
            flags: head[46],
            extra_records: extra
                .chunks_exact(8)
                .map(|r| r.try_into().unwrap())
                .collect(),
        });
    }
    if p != array.len() {
        return Err("Unconsumed placement array bytes");
    }
    Ok(Placements {
        version,
        props,
        remaining_chunk_bytes: data.len() - end,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(0x39583392u32.to_le_bytes());
        d.extend(17u16.to_le_bytes());
        d.extend(58u32.to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(0u16.to_le_bytes());
        for f in [10f32, 20., 30., 0., 0., 0., 1., 0., 0., 2., 0.] {
            d.extend(f.to_le_bytes());
        }
        d.extend([0, 1]);
        d.extend([0x5a; 8]);
        d
    }
    #[test]
    fn validates_variable_record_and_position() {
        let p = parse_placements(&fixture()).unwrap();
        assert_eq!(p.props[0].position(), [10., -30., 20.]);
        assert_eq!(p.props[0].extra_records, [[0x5a; 8]]);
    }
    #[test]
    fn exposes_native_vector_fields_in_offline_basis() {
        let mut p = parse_placements(&fixture()).unwrap();
        p.props[0].raw_floats[3..10].copy_from_slice(&[0., 0., -1., 0., 1., 0., 1.5]);
        assert_eq!(p.props[0].up(), [0., 1., 0.]);
        assert_eq!(p.props[0].forward(), [0., 0., 1.]);
        assert_eq!(p.props[0].scale(), 1.5);
    }
    #[test]
    fn rejects_every_truncated_prefix() {
        let d = fixture();
        for n in 0..d.len() {
            assert!(parse_placements(&d[..n]).is_err());
        }
        let mut d = d;
        d[59] = 2;
        assert!(parse_placements(&d).is_err());
    }
    #[test]
    fn rejects_bad_headers_and_nonfinite() {
        let mut d = fixture();
        d[4] = 18;
        assert!(parse_placements(&d).is_err());
        let mut d = fixture();
        d[14..18].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert!(parse_placements(&d).is_err());
    }
    #[test]
    fn file_id_encoding_round_trip() {
        for file_id in [1u32, 65280, 65281, 131355, 390284, 1000000] {
            let n = file_id - 1;
            let id0 = (n % 0xff00 + 0x100) as u16;
            let id1 = (n / 0xff00 + 0x100) as u16;
            assert_eq!(decode_file_id(id0, id1), Ok(file_id));
        }
        assert!(decode_file_id(0, 256).is_err());
        let mut table = 0x29939830u32.to_le_bytes().to_vec();
        table.push(1);
        for v in [256u16, 256, 0] {
            table.extend(v.to_le_bytes());
        }
        assert_eq!(
            parse_references(0x21000004, &table).unwrap().entries[0].file_id,
            1
        );
        table.push(0);
        assert!(parse_references(0x21000004, &table).is_err());
    }
}
