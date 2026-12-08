use crate::{data::{Image, Material, Mesh, Scene, Vertex}, game::Fighter, ground::IDENTITY};
use gw1_dat_inspector::{model_attributes::layout, models::parse_model};

pub fn append(scene: &mut Scene) -> Result<usize,String> {
    let data = crate::local_data::art("82023.bin")?;
    let bytes = data.as_slice();
    let model = parse_model(bytes)?;
    let rgba = image::load_from_memory(&crate::local_data::art("82021.png")?)
        .map_err(|e|e.to_string())?.into_rgba8();
    let image = scene.images.len();
    scene.images.push(Image {name:"Skale diffuse 82021".into(),width:rgba.width(),height:rgba.height(),rgba:rgba.into_raw()});
    let material = scene.materials.len();
    scene.materials.push(Material {name:"River Skale Tad".into(),base_color:[1.;4], image:Some(image),
        alpha_cutoff:0.1, alpha_blend:false,double_sided:true});
    let mut parts = Vec::new();
    for (part, geo) in model.meshes.iter().enumerate() {
        parts.push(textured_part(bytes,geo,format!("River Skale Tad 82023/{part}"),material)?);
    }
    for _ in 0..3 {scene.meshes.extend_from_slice(&parts);}
    Ok(parts.len())
}

pub fn matrix(body:&Fighter) -> [f32;16] {
    let [x,y,z] = body.position;
    let (s,c) = body.yaw.sin_cos();
    let size = 1.65;
    [size*c,0.,-size*s,0.,0.,size,0.,0.,size*s,0.,size*c,0.,x,y,z,1.]
}

pub(crate) fn textured_part(bytes:&[u8],geo:&gw1_dat_inspector::models::Geometry,name:String,material:usize)->Result<Mesh,String> {
    let desc = layout(geo.dat_fvf)?;
    let mut vertices = Vec::with_capacity(geo.positions.len());
    for (i,&position) in geo.positions.iter().enumerate() {
        let base = geo.vertices_offset+i*desc.stride;
        let float = |n:usize| -> Result<f32,String> {
            let raw = bytes.get(base+n..base+n+4).ok_or("Skale vertex out of bounds")?;
            Ok(f32::from_le_bytes(raw.try_into().unwrap()))
        };
        let normal = desc.normal_offset.ok_or("Missing skale normals")?;
        vertices.push(Vertex {position, normal:[float(normal)?,-float(normal+8)?,float(normal+4)?],
            uv:[float(desc.uv_offset)?,float(desc.uv_offset+4)?]});
    }
    Ok(Mesh {name, vertices,
        indices:geo.indices[..geo.lod_counts[0]].iter().map(|&i|u32::from(i)).collect(),
        world_matrix:IDENTITY,material})
}

