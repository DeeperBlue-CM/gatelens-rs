use crate::data::{Material, Mesh, Scene, Vertex};
use gw1_dat_inspector::{model_matrix, models, parse_map};
use sha2::{Digest, Sha256};
use std::path::Path;

const MODEL_IDS: [u32; 3] = [43045, 112483, 112545];

pub fn attach(scene: &mut Scene, path: &Path) -> Result<crate::surfaces::Surfaces, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|e| e.to_string())?
        .take(crate::shared_terrain::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&bytes)) != scene.source_sha256 {return Err("Map changed during load".into());}
    let map = parse_map(&bytes)?;
    let table = map.references.iter().find(|t| t.chunk_id == 0x21000004).ok_or("Missing prop references")?;
    let props = map.placements.ok_or("Missing placements")?.props;
    let mut gate_count = 0;
    for key in MODEL_IDS {
        let data = crate::local_data::art(&format!("{key}.bin"))?;
        let model = models::parse_model(&data)?;
        let material = scene.materials.len();
        scene.materials.push(Material {name: format!("Local model {key} · preview shading"),
            base_color: if key == 43045 {[0.32, 0.67, 0.78, 0.35]} else {[0.29, 0.24, 0.18, 1.]},
            image: None, alpha_cutoff: 0., alpha_blend: key==43045, double_sided:true});
        for (index, p) in props.iter().enumerate() {
            let [x, _, z] = p.position();
            if !(5750. ..=12500.).contains(&x) || !(-1250. ..=6600.).contains(&z)
                || table.entries[p.filename_index as usize].file_id != key {continue;}
            if key == 43045 && [x,z] == crate::crossing::GATE {gate_count += 1;}
            let f = p.raw_floats;
            let rows = model_matrix::build([f[0], f[1], f[2]], [f[6], f[7], f[8]], [f[3], f[4], f[5]], f[9], true)?.offline_rows();
            for (part,g) in model.meshes.iter().enumerate() {
                if g.lod_counts[0] == 0 {continue;}
                scene.meshes.push(Mesh {name:format!("Route landmark {index}/{key}/{part}"),
                    vertices:g.positions.iter().map(|&position|Vertex {position, normal:[0.;3], uv:[0.;2]}).collect(),
                    indices:g.indices[..g.lod_counts[0]].iter().map(|&i|u32::from(i)).collect(),
                    world_matrix:std::array::from_fn(|i| rows[i%4][i/4]),material});
            }
        }
    }
    if gate_count != 1 {return Err(format!("Expected one placed portal at {:?}, found {gate_count}",crate::crossing::GATE));}
    Ok(crate::surfaces::Surfaces::from_nav(map.navigation.ok_or("Missing map navigation")?))
}
