use super::{
    ani::{self, read_channel, Bone, Clip, Cursor},
    require, word, Result,
};
use std::collections::BTreeSet;

pub(super) struct Source {
    pub(super) bones: Vec<Bone>,
    pub(super) parents: Vec<Option<usize>>,
    pub(super) clips: Vec<Clip>,
    pub(super) markers: Vec<(i32, u8)>,
    pub(super) aux_rows: Vec<[u32; 6]>,
}

fn chunk(bytes: &[u8]) -> Result<&[u8]> {
    let mut cursor = Cursor::new(bytes);
    require(cursor.take(5)? == b"ffna\x02", "expected FFNA type 2")?;
    let mut ids = BTreeSet::new();
    let mut found = None;
    while cursor.pos < bytes.len() {
        let tag = cursor.u32()?;
        let len = cursor.u32()? as usize;
        require(
            ids.len() < 32 && ids.insert(tag),
            "duplicate or too many chunks",
        )?;
        let current = cursor.take(len)?;
        if tag == 4001 {
            found = Some(current);
        }
    }
    found.ok_or_else(|| "missing chunk 4001".into())
}

pub(super) fn read_source(bytes: &[u8]) -> Result<Source> {
    let mut cursor = Cursor::new(chunk(bytes)?);
    let header = cursor.take(88)?;
    require(word(header, 0)? == 38, "expected version 38")?;
    require(word(header, 44)? == 86, "expected 86 source records")?;
    let initial_rows = word(header, 20)? as usize;
    let aux_count = word(header, 52)? as usize;
    require(
        initial_rows <= 16 && aux_count <= 86,
        "invalid prelude count",
    )?;
    cursor.take(initial_rows * 16)?;
    let aux_rows = (0..aux_count)
        .map(|_| {
            let mut row = [0; 6];
            for value in &mut row {
                *value = cursor.u32()?;
            }
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;

    let records = cursor.take(86 * 16)?;
    let mut bones = Vec::with_capacity(86);
    let mut parents = Vec::with_capacity(86);
    for (index, record) in records.chunks_exact(16).enumerate() {
        let point = [0, 4, 8]
            .map(|offset| f32::from_le_bytes(record[offset..offset + 4].try_into().unwrap()));
        require(
            point.iter().all(|value| value.is_finite()),
            "nonfinite point",
        )?;
        let control = word(record, 12)?;
        require(control & !0x1ff == 0x1000_0000, "unknown control family")?;
        let parent = ((control & 255) as usize).checked_sub(1);
        require(
            parent.map_or(index == 0, |value| value < index),
            "candidate hierarchy has invalid parent",
        )?;
        parents.push(parent);
        let counts = [
            cursor.u16()? as usize,
            cursor.u16()? as usize,
            cursor.u16()? as usize,
        ];
        bones.push(Bone {
            point,
            control,
            translation: read_channel(&mut cursor, counts[0])?,
            rotation: read_channel(&mut cursor, counts[1])?,
            scale: read_channel(&mut cursor, counts[2])?,
        });
    }
    ani::validate_parent_graph(&parents)?;
    let extension_count = word(header, 56)? as usize;
    require(extension_count <= 86, "too many extensions")?;
    for _ in 0..extension_count {
        let extension = cursor.take(12)?;
        let entries = word(extension, 4)? as usize;
        require(entries <= cursor.data.len() / 4, "extension out of bounds")?;
        cursor.take(entries * 4)?;
    }
    let marker_count = usize::from(u16::from_le_bytes(header[60..62].try_into()?));
    let times = cursor.take(marker_count * 4)?;
    let codes = cursor.take(marker_count)?;
    let markers = times
        .chunks_exact(4)
        .zip(codes)
        .map(|(time, &code)| (i32::from_le_bytes(time.try_into().unwrap()), code))
        .collect();
    let clip_count = word(header, 24)? as usize;
    require(clip_count <= 1024, "too many clips")?;
    let clips = cursor
        .take(clip_count * 23)?
        .chunks_exact(23)
        .map(|raw| {
            require(
                raw[13] <= raw[14] && usize::from(raw[14]) <= marker_count,
                "marker range",
            )?;
            let clip = Clip {
                raw: raw.try_into()?,
            };
            require(
                0 <= clip.start() && clip.start() <= clip.end(),
                "clip time range",
            )?;
            Ok(clip)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Source {
        bones,
        parents,
        clips,
        markers,
        aux_rows,
    })
}
