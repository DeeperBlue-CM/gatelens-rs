use super::{
    ani::{self, Animation, Matrix},
    require,
    source::Source,
    Result,
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Remap {
    pub(super) record: Option<usize>,
    pub(super) publication: Option<usize>,
    pub(super) runtime_control: Option<u32>,
}

pub(super) struct Rig {
    pub(super) map: Vec<Remap>,
    pub(super) source_bones: Vec<usize>,
    pub(super) animation: Animation,
}

pub(super) fn remap(
    source: &Source,
    published: &BTreeSet<usize>,
    standard_attachments: bool,
) -> Result<Rig> {
    let mut retained = published.clone();
    let mut attachments = vec![0u32; source.bones.len()];
    if standard_attachments {
        for row in &source.aux_rows {
            let index = row[4] as usize;
            require(
                index < source.bones.len(),
                "attachment bone is out of range",
            )?;
            retained.insert(index);
            attachments[index] += 1;
        }
    }
    for (id, parent) in source.parents.iter().enumerate().rev() {
        if let Some(parent) = parent.filter(|_| retained.contains(&id)) {
            retained.insert(parent);
        }
    }

    let mut map = (0..source.bones.len())
        .map(|_| Remap::default())
        .collect::<Vec<_>>();
    let mut path = Vec::new();
    let mut bones = Vec::new();
    let mut publication = 0;
    let source_bones = retained.into_iter().collect::<Vec<_>>();
    for &id in &source_bones {
        let keep = match source.parents[id] {
            Some(parent) => {
                path.iter()
                    .position(|&entry| entry == parent)
                    .ok_or("parent absent from compact path")?
                    + 1
            }
            None => 0,
        };
        let pops = path.len() - keep;
        require(
            pops <= 255 && attachments[id] <= 30,
            "control fields exceed native range",
        )?;
        path.truncate(keep);
        path.push(id);
        let slot = published.contains(&id).then(|| {
            let slot = publication;
            publication += 1;
            slot
        });
        let mut bone = source.bones[id].clone();
        let control = bone.control & 0xc000_0000
            | if slot.is_some() { 0 } else { 0x1000_0000 }
            | (attachments[id] << 8)
            | pops as u32;
        map[id] = Remap {
            record: Some(bones.len()),
            publication: slot,
            runtime_control: Some(control),
        };
        // Attachment flags are kept in the map. The accepted identity/no-override
        // evaluator handles transforms independently of the attachment callbacks.
        bone.control = control & !0x1f00;
        bones.push(bone);
    }
    let parents = ani::parents_from_pops(&bones)?;
    for (&id, parent) in source_bones.iter().zip(parents) {
        require(
            source.parents[id] == parent.map(|p| source_bones[p]),
            "pop stream differs from source parent",
        )?;
    }
    let animation = Animation {
        bones,
        markers: source.markers.clone(),
        clips: source.clips.clone(),
        extensions: Vec::new(),
        opaque_tail: Vec::new(),
    };
    Ok(Rig {
        map,
        source_bones,
        animation,
    })
}

pub(super) fn blend(matrices: &[&Matrix], coefficients: &[f64; 5]) -> Result<Matrix> {
    require((1..=4).contains(&matrices.len()), "unsupported group size")?;
    let factor = coefficients[matrices.len()];
    let rows = std::array::from_fn(|i| {
        (matrices
            .iter()
            .rev()
            .map(|m| f64::from(m.rows[i]))
            .sum::<f64>()
            * factor) as f32
    });
    let result = Matrix {
        rows,
        state_flags: matrices.iter().fold(0, |flags, m| flags | m.state_flags),
    };
    result.validate()?;
    Ok(result)
}
