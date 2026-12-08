use super::{numeric, read, require, sha256, word, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

type Group = Vec<usize>;
type SeamKey = (u32, u32);

pub(super) struct Vertex {
    pub(super) source_group: usize,
    pub(super) position: [f32; 3],
    #[allow(dead_code)]
    pub(super) normal: [f32; 3],
    #[allow(dead_code)]
    pub(super) uv: [f32; 2],
    pub(super) seam: Option<SeamKey>,
}

pub(super) struct Mesh {
    pub(super) key: usize,
    pub(super) ordinal: usize,
    pub(super) sha256: String,
    pub(super) groups: Vec<Group>,
    pub(super) vertices: Vec<Vertex>,
    #[allow(dead_code)]
    pub(super) indices: Vec<u32>,
}

pub(super) struct Seams {
    pub(super) replacements: BTreeMap<SeamKey, Group>,
    pub(super) marks: BTreeSet<usize>,
}

impl Seams {
    pub(super) fn group_for<'a>(&'a self, mesh: &'a Mesh, v: &Vertex) -> &'a Group {
        match v.seam {
            Some(key) => &self.replacements[&key],
            None => &mesh.groups[v.source_group],
        }
    }
}

pub(super) fn read_meshes(base: &Path, armor: &Path) -> Result<Vec<Mesh>> {
    let base_receipt: Value =
        serde_json::from_slice(&read(&base.join("resources.json"), 262_144)?)?;
    let armor_receipt: Value =
        serde_json::from_slice(&read(&armor.join("resources.json"), 262_144)?)?;
    let base_rows = base_receipt["resources"]
        .as_array()
        .ok_or("missing CAT base resources")?;
    let armor_rows = armor_receipt["resources"]
        .as_array()
        .ok_or("missing CAT armor resources")?;
    let mut meshes = Vec::new();
    // Component order from CpsPlayer. The helm replaces the hairstyle in component 2.
    for key in [17810, 40883, 40879, 40881, 40885, 40877] {
        let (geometry, rows) = if key == 17810 {
            (base, base_rows)
        } else {
            (armor, armor_rows)
        };
        let item = rows
            .iter()
            .find(|row| row["key"] == json!(key))
            .ok_or("missing geometry key")?;
        let bytes = read(&geometry.join(format!("{key}.bin")), 65_536)?;
        let sha = sha256(&bytes);
        require(
            item["decoded_sha256"] == sha && item["ffna_type"] == 2,
            "CAT resource pin mismatch",
        )?;
        let rows = item["meshes"]
            .as_array()
            .ok_or("missing CAT mesh observations")?;
        for (ordinal, row) in rows.iter().enumerate() {
            require(
                numeric(&row["ordinal"])? == ordinal && row["dat_fvf"] == 23,
                "mesh ordinal or declaration differs",
            )?;
            meshes.push(read_mesh(&bytes, key, ordinal, &sha, row)?);
        }
    }
    require(meshes.len() == 9, "expected nine Ascalon meshes")?;
    Ok(meshes)
}

fn read_mesh(bytes: &[u8], key: usize, ordinal: usize, sha: &str, row: &Value) -> Result<Mesh> {
    let header = numeric(&row["header_offset"])?;
    let count = numeric(&row["vertex_count"])?;
    let start = numeric(&row["vertices_offset"])?;
    let index_offset = numeric(&row["indices_offset"])?;
    let index_count = numeric(&row["lod_counts"][0])?;
    require(
        index_offset <= start
            && index_count > 0
            && index_count <= (start - index_offset) / 2
            && index_count % 3 == 0,
        "invalid LOD 0 index interval",
    )?;
    require(
        header < bytes.len() && start < bytes.len(),
        "mesh offset outside resource",
    )?;
    require(
        numeric(&row["stride"])? == 36 && count <= 4096,
        "mesh extent differs",
    )?;
    require(
        word(bytes, header + 16)? as usize == count,
        "vertex count differs from header",
    )?;
    let group_count = word(bytes, header + 24)? as usize;
    let bone_count = word(bytes, header + 28)? as usize;
    let seam_count = word(bytes, header + 32)? as usize;
    require(
        group_count <= 256 && bone_count <= 1024 && seam_count <= count,
        "invalid skin table counts",
    )?;
    let end = start + 36 * count;
    let bones_start = end + 4 * group_count;
    let seams_start = bones_start + 4 * bone_count;
    let final_end = seams_start + 12 * seam_count;
    require(
        final_end == numeric(&row["end_offset"])? && final_end <= bytes.len(),
        "mesh tail size differs",
    )?;
    let mut groups = Vec::with_capacity(group_count);
    let mut next = bones_start;
    for i in 0..group_count {
        let size = word(bytes, end + 4 * i)? as usize;
        require(
            (1..=4).contains(&size) && next + 4 * size <= seams_start,
            "invalid bone list extent",
        )?;
        let mut ids = (0..size)
            .map(|j| Ok(word(bytes, next + 4 * j)? as usize))
            .collect::<Result<Group>>()?;
        require(ids.iter().all(|id| *id < 86), "source bone out of range")?;
        ids.sort_unstable();
        require(
            ids.windows(2).all(|pair| pair[0] != pair[1]),
            "repeated source bone in group",
        )?;
        groups.push(ids);
        next += 4 * size;
    }
    require(next == seams_start, "unused bone index entries")?;

    let mut vertices = Vec::with_capacity(count);
    for offset in (start..end).step_by(36) {
        let source_group = word(bytes, offset + 12)? as usize;
        require(source_group < group_count, "vertex group out of range")?;
        let position = [
            f32::from_bits(word(bytes, offset)?),
            f32::from_bits(word(bytes, offset + 4)?),
            f32::from_bits(word(bytes, offset + 8)?),
        ];
        let normal = [
            f32::from_bits(word(bytes, offset + 16)?),
            f32::from_bits(word(bytes, offset + 20)?),
            f32::from_bits(word(bytes, offset + 24)?),
        ];
        let uv = [
            f32::from_bits(word(bytes, offset + 28)?),
            f32::from_bits(word(bytes, offset + 32)?),
        ];
        require(
            position
                .iter()
                .chain(&normal)
                .chain(&uv)
                .all(|v| v.is_finite()),
            "invalid vertex attribute",
        )?;
        vertices.push(Vertex {
            source_group,
            position,
            normal,
            uv,
            seam: None,
        });
    }
    let mut last = None;
    for offset in (seams_start..final_end).step_by(12) {
        let vertex_id = word(bytes, offset)? as usize;
        require(
            vertex_id < count && last.is_none_or(|previous| previous < vertex_id),
            "seam records not in vertex order",
        )?;
        vertices[vertex_id].seam = Some((word(bytes, offset + 4)?, word(bytes, offset + 8)?));
        last = Some(vertex_id);
    }
    let indices = bytes
        .get(index_offset..index_offset + index_count * 2)
        .ok_or("truncated LOD 0 indices")?
        .chunks_exact(2)
        .map(|index| u32::from(u16::from_le_bytes([index[0], index[1]])))
        .collect::<Vec<_>>();
    require(
        indices
            .iter()
            .all(|&index| (index as usize) < vertices.len()),
        "invalid point index",
    )?;
    Ok(Mesh {
        key,
        ordinal,
        sha256: sha.into(),
        groups,
        vertices,
        indices,
    })
}

pub(super) fn join_seams(meshes: &[Mesh]) -> Result<Seams> {
    // The restricted specimen requires no fallback or truncation. This keeps
    // the result independent of the client's hash/insertion order.
    let mut marks = BTreeSet::new();
    let mut seams: BTreeMap<SeamKey, BTreeSet<usize>> = BTreeMap::new();
    let mut raw = BTreeSet::new();
    for mesh in meshes {
        for vertex in &mesh.vertices {
            let group = &mesh.groups[vertex.source_group];
            raw.extend(group.iter().copied());
            match vertex.seam {
                Some(key) => seams.entry(key).or_default().extend(group.iter().copied()),
                None => marks.extend(group.iter().copied()),
            }
        }
    }
    require(
        marks == raw,
        "premarking beyond ordinary vertices could change the result",
    )?;
    let mut replacements = BTreeMap::new();
    for (key, group) in seams {
        require(
            (1..=4).contains(&group.len()),
            "seam has an order-dependent union",
        )?;
        replacements.insert(key, group.into_iter().collect());
    }
    Ok(Seams {
        replacements,
        marks,
    })
}
