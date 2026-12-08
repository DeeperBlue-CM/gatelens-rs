//! Bounded terrain-only FFNA adapter. No archive, props, NAV or synthetic fallback.
//! Chunk offsets and tile reordering adapted from pinned rust-dat-inspector/lib.rs.
use crate::data::{Bounds,Material,Mesh,Scene,Vertex};
use sha2::{Digest,Sha256};
use std::{fs::File,io::Read,path::Path};
pub const SOURCE_SHA:&str="5d79721154e52558bc98cb56cb5a2c27624b3be2cda6bcefbc6a564ea5617256";
pub const MAX_BYTES:usize=2_925_267;
pub const MAX_VERTICES:usize=212_992;
pub const MAX_INDICES:usize=1_272_390;
pub const GROUND_MATERIAL: &str = "113021 terrain layers";

pub fn attach_ground_atlas(scene: &mut Scene, path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("Ground atlas: {e}"))?;
    let mut bytes = Vec::new();
    file.take(11_257_407).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    need(bytes.len() == 11_257_406 && format!("{:x}", Sha256::digest(&bytes))
        == "b9092b4c4f83c04e7b67d88e8bf3988d5b384bf98155c1d174064c4c878dfdc4", "ground atlas pin")?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?.into_rgba8();
    need(image.dimensions() == (2048, 2560), "ground atlas dimensions")?;
    let surface = scene.materials.first_mut().ok_or("missing terrain material")?;
    surface.image = Some(scene.images.len());
    surface.name = GROUND_MATERIAL.into();
    surface.base_color = [1.; 4];
    scene.images.push(crate::data::Image {name: GROUND_MATERIAL.into(), width: 2048,
        height: 2560, rgba: image.into_raw()});
    Ok(())
}
fn need(ok:bool,message:&str)->Result<(),String>{if ok{Ok(())}else{Err(format!("terrain: {message}"))}}
fn word(data:&[u8],at:usize)->Result<u32,String>{let end=at.checked_add(4).ok_or("terrain offset overflow")?;Ok(u32::from_le_bytes(data.get(at..end).ok_or("terrain truncated u32")?.try_into().map_err(|_|"terrain u32")?))}
fn float(data:&[u8],at:usize)->Result<f32,String>{let v=f32::from_bits(word(data,at)?);need(v.is_finite(),"nonfinite height/bounds")?;Ok(v)}
#[derive(Debug)]
pub struct Terrain {pub width:usize,pub height:usize,pub heights:Vec<f32>,pub source_bounds:[f32;4]}
// Exact traversal pattern of the admitted tile_to_row_major, with this mission's cap.
fn tile_to_row_major(data:&[f32],width:usize,height:usize)->Result<Vec<f32>,String>{
    let cells=width.checked_mul(height).ok_or("terrain grid overflow")?;
    need(width>0&&height>0&&width%32==0&&height%32==0&&cells<=MAX_VERTICES&&data.len()==cells,"tiled dimensions/count")?;
    let mut result=vec![data[0];cells];let mut pos=0;
    for by in (0..height).step_by(32){for bx in (0..width).step_by(32){for y in 0..32{let start=(by+y)*width+bx;result[start..start+32].copy_from_slice(&data[pos..pos+32]);pos+=32;}}}Ok(result)
}
pub fn parse(data:&[u8])->Result<Terrain,String>{
    need(data.len()<=MAX_BYTES&&data.get(..5)==Some(b"ffna\x03"),"bounded FFNA type3")?;
    let(mut pos,mut count)=(5usize,0usize);let mut terrain=None;let mut bounds=None;
    while pos<data.len(){
        count+=1;need(count<=10000,"chunk count")?;
        let id=word(data,pos)?;let size=word(data,pos.checked_add(4).ok_or("chunk offset")?)? as usize;
        pos=pos.checked_add(8).ok_or("chunk header overflow")?;
        let end=pos.checked_add(size).ok_or("chunk length overflow")?;let p=data.get(pos..end).ok_or("terrain chunk exceeds file")?;
        match id {
            0x20000002=>{
                need(terrain.is_none(),"duplicate required terrain chunk")?;
                let w=word(p,13)? as usize;let h=word(p,17)? as usize;
                let cells=w.checked_mul(h).ok_or("grid size overflow")?;
                need(w>0&&h>0&&w%32==0&&h%32==0&&cells<=MAX_VERTICES,"grid dimensions/cap")?;
                let bytes=cells.checked_mul(4).ok_or("height byte overflow")?;
                need(word(p,40)? as usize==bytes,"contradictory height length")?;
                let stop=44usize.checked_add(bytes).ok_or("height end overflow")?;need(stop<=p.len(),"truncated heights")?;
                let mut raw=Vec::with_capacity(cells);for n in 0..cells{raw.push(float(p,44+n*4)?);}
                terrain=Some((w,h,tile_to_row_major(&raw,w,h)?));
                // Remaining opaque terrain fields stay inside the validated chunk range.
            },
            0x2000000c=>{need(bounds.is_none(),"duplicate required bounds chunk")?;let b=[float(p,5)?,float(p,9)?,float(p,13)?,float(p,17)?];need(b[2]>b[0]&&b[3]>b[1],"source bounds ordering")?;bounds=Some(b);},
            _=>{} // Framing checked, opaque content not parsed or followed.
        }
        pos=end;
    }
    need(pos==data.len(),"exact FFNA end")?;let(width,height,heights)=terrain.ok_or("missing required terrain")?;
    Ok(Terrain{width,height,heights,source_bounds:bounds.ok_or("missing required bounds")?})
}
fn cross(a:[f32;3],b:[f32;3])->[f32;3]{[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]}
fn sub(a:[f32;3],b:[f32;3])->[f32;3]{std::array::from_fn(|i|a[i]-b[i])}
pub fn make_scene(t:&Terrain,source_sha256:String)->Result<Scene,String>{
    let(w,h)=(t.width,t.height);let cells=w.checked_mul(h).ok_or("mesh size")?;
    need(w>=2&&h>=2&&cells==t.heights.len()&&cells<=MAX_VERTICES,"mesh grid cap")?;
    let count=(w-1).checked_mul(h-1).and_then(|v|v.checked_mul(6)).ok_or("index count overflow")?;need(count<=MAX_INDICES,"index cap")?;
    let b=t.source_bounds;let mut vertices=Vec::with_capacity(cells);let mut lo=[f32::INFINITY;3];let mut hi=[f32::NEG_INFINITY;3];
    for row in 0..h{for col in 0..w{
        let p=[b[0]+(b[2]-b[0])*col as f32/w as f32,-t.heights[row*w+col],b[3]-(b[3]-b[1])*row as f32/h as f32];
        need(p.iter().all(|v|v.is_finite()),"mesh finite positions")?;for j in 0..3{lo[j]=lo[j].min(p[j]);hi[j]=hi[j].max(p[j]);}
        vertices.push(Vertex{position:p,normal:[0.;3],uv:[col as f32/w as f32,row as f32/h as f32]});
    }}
    let mut indices=Vec::with_capacity(count);
    for row in 0..h-1{for col in 0..w-1{let a=(row*w+col)as u32;let b=a+1;let c=a+w as u32;let d=c+1;indices.extend_from_slice(&[a,b,c,b,d,c]);}}
    for tri in indices.chunks_exact(3){let [a,b,c]=[tri[0]as usize,tri[1]as usize,tri[2]as usize];let n=cross(sub(vertices[b].position,vertices[a].position),sub(vertices[c].position,vertices[a].position));need(n.iter().all(|x|x.is_finite())&&n[1]>0.,"upward nondegenerate triangle")?;for i in [a,b,c]{for j in 0..3{vertices[i].normal[j]+=n[j];}}}
    for v in &mut vertices{let len=v.normal.iter().map(|x|x*x).sum::<f32>().sqrt();need(len.is_finite()&&len>0.,"finite geometric normal")?;v.normal=v.normal.map(|x|x/len);}
    Ok(Scene{map_mft:179673,source_sha256,meshes:vec![Mesh{name:"Terrain113021 · real heights, diagnostic surface".into(),vertices,indices,world_matrix:[1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.],material:0}],materials:vec![Material{name:"Neutral diagnostic material; not recovered game shading".into(),base_color:[0.58,0.62,0.56,1.],image:None,alpha_cutoff:0.,alpha_blend:false,double_sided:false}],images:vec![],bounds:Bounds{min:lo,max:hi},notes:vec!["Real decoded FFNA source_key113021 / MFT179673; catalogue candidates146/148/164, exact partition and spawn unknown.".into(),"Full416x512 shared-vertex grid, stride1; provisional display X=bounds span*col/width, Z=maxZ-span*row/height, Y=-raw height.".into(),format!("Source rectangle {:?}; mesh bounds {:?}..{:?}; border uses dimension denominator, not dimension-1.",t.source_bounds,lo,hi),"One neutral diagnostic material and area-weighted geometric normals. No textures, props, actor, animation, collision or gameplay claim.".into(),"No original client, DAT, server or network access; native_analysis_exposed; no native rendering parity.".into()]})
}
pub fn load_scene(path:&Path)->Result<Scene,String>{
    let file=File::open(path).map_err(|e|format!("terrain open: {e}"))?;
    need(file.metadata().map_err(|e|e.to_string())?.len()==MAX_BYTES as u64,"exact admitted input size")?;
    let mut bytes=Vec::new();file.take((MAX_BYTES+1)as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    need(bytes.len()==MAX_BYTES,"bounded input read")?;load_pinned_bytes(&bytes)
}
pub fn load_pinned_bytes(bytes:&[u8])->Result<Scene,String>{
    need(bytes.len()==MAX_BYTES,"exact admitted byte count")?;
    let digest=format!("{:x}",Sha256::digest(bytes));need(digest==SOURCE_SHA,"input SHA lock mismatch")?;
    let t=parse(bytes)?;need(t.width==416&&t.height==512,"admitted grid dimensions")?;
    let scene=make_scene(&t,digest)?;crate::renderer::validate_scene(&scene)?;Ok(scene)
}
pub fn audit_scene(scene:&Scene)->serde_json::Value{
    let mut hash=Sha256::new();hash.update(b"GW1-terrain-position-index-bounds-v1\0");
    let mut degenerates=0;let mut non_upward=0;let mut invalid=0;
    for m in &scene.meshes{
        hash.update((m.vertices.len()as u64).to_le_bytes());hash.update((m.indices.len()as u64).to_le_bytes());
        for v in &m.vertices{for f in v.position{hash.update(f.to_bits().to_le_bytes());}}
        for i in &m.indices{hash.update(i.to_le_bytes());if *i as usize>=m.vertices.len(){invalid+=1;}}
        for tri in m.indices.chunks_exact(3){if tri.iter().any(|i|*i as usize>=m.vertices.len()){continue}let a=m.vertices[tri[0]as usize].position;let b=m.vertices[tri[1]as usize].position;let c=m.vertices[tri[2]as usize].position;let n=cross(sub(b,a),sub(c,a));if n.iter().map(|x|x*x).sum::<f32>()<=0.{degenerates+=1;}if n[1]<=0.{non_upward+=1;}}
    }
    for f in scene.bounds.min.into_iter().chain(scene.bounds.max){hash.update(f.to_bits().to_le_bytes());}
    serde_json::json!({"canonical_sha256":format!("{:x}",hash.finalize()),"canonical_encoding":"domain NUL, per-mesh LEu64 counts, row-major positions LEf32 bits, triangle indices LEu32, mesh bounds min/max LEf32 bits","vertices":scene.meshes.iter().map(|m|m.vertices.len()).sum::<usize>(),"indices":scene.meshes.iter().map(|m|m.indices.len()).sum::<usize>(),"triangles":scene.meshes.iter().map(|m|m.indices.len()/3).sum::<usize>(),"invalid_indices":invalid,"degenerate_triangles":degenerates,"non_upward_triangles":non_upward,"source_bounds":[-18432.,-24576.,21504.,24576.],"mesh_bounds":{"min":scene.bounds.min,"max":scene.bounds.max},"source_key":113021,"catalogue_candidates":[146,148,164],"precise_identity_spawn_units_unknown":true,"diagnostic_material":true})
}
#[cfg(test)] mod tests{
 use super::*;
 fn real_map() -> Vec<u8> {
    std::fs::read(crate::local_data::root().unwrap().join("assets/terrain-113021.ffna")).expect("private terrain fixture")
 }
 fn chunk(data:&[u8],wanted:u32)->(usize,usize,usize){let mut p=5;loop{let n=word(data,p+4).unwrap()as usize;if word(data,p).unwrap()==wanted{return(p,p+8,n)};p+=8+n;}}
 #[test]
 #[ignore = "requires the local terrain fixture under GATELENS_DATA"]
 fn real_all_samples_independent_inverse_permutation_and_signed_witness(){
  let fixture_bytes = real_map();
  let real = fixture_bytes.as_slice();
  let scene=load_pinned_bytes(real).unwrap();let t=parse(real).unwrap();let(_,start,_)=chunk(real,0x20000002);let m=&scene.meshes[0];
  assert_eq!((t.width,t.height,m.vertices.len(),m.indices.len()),(416,512,212992,1272390));
  // Independent algebraic inverse index; does not call production tile traversal.
  for row in 0..512{for col in 0..416{let stored=((row/32)*13+col/32)*1024+(row%32)*32+col%32;let raw=float(real,start+44+stored*4).unwrap();assert_eq!(m.vertices[row*416+col].position[1].to_bits(),(-raw).to_bits());}}
  for (col,row,p) in [(0,0,[-18432.,1136.,24576.]),(31,31,[-15456.,151.,21600.]),(32,31,[-15360.,152.,21600.]),(31,32,[-15456.,106.,21504.]),(32,32,[-15360.,115.,21504.]),(415,511,[21408.,-85.,-24480.])]{assert_eq!(m.vertices[row*416+col].position,p);}
  assert_eq!(scene.bounds.min,[-18432.,-799.,-24480.]);assert_eq!(scene.bounds.max,[21408.,4966.,24576.]);
  for v in &m.vertices{assert!(v.normal[1]>0.);assert!((v.normal.iter().map(|n|n*n).sum::<f32>()-1.).abs()<1e-5);}
  let report=audit_scene(&scene);assert_eq!(report["degenerate_triangles"],0);assert_eq!(report["non_upward_triangles"],0);assert_eq!(report["invalid_indices"],0);assert_eq!(report["triangles"],424130);assert_eq!(scene.materials.len(),1);assert!(scene.images.is_empty());
 }
 #[test]
 #[ignore = "requires the local terrain fixture under GATELENS_DATA"]
 fn parser_failure_cases_have_no_fallback(){
  let fixture_bytes = real_map();
  let real = fixture_bytes.as_slice();
  assert!(parse(&real[..real.len()-1]).is_err());let mut bad=real.to_vec();let(_,p,_)=chunk(&bad,0x20000002);bad[p+40..p+44].copy_from_slice(&4u32.to_le_bytes());assert!(parse(&bad).is_err());
  let mut bad=real.to_vec();bad[p+44..p+48].copy_from_slice(&f32::NAN.to_le_bytes());assert!(parse(&bad).is_err());
  // Private small fixture exercises duplicate rejection, not merely the file cap.
  let(_,tp,_)=chunk(real,0x20000002);let(_,bp,bn)=chunk(real,0x2000000c);
  let mut terrain=real[tp..tp+44+4096].to_vec();terrain[13..17].copy_from_slice(&32u32.to_le_bytes());terrain[17..21].copy_from_slice(&32u32.to_le_bytes());terrain[40..44].copy_from_slice(&4096u32.to_le_bytes());
  let mut fixture=b"ffna\x03".to_vec();
  for(id,payload)in [(0x20000002u32,terrain.as_slice()),(0x2000000c,&real[bp..bp+bn])]{fixture.extend(id.to_le_bytes());fixture.extend((payload.len()as u32).to_le_bytes());fixture.extend(payload);}
  assert!(parse(&fixture).is_ok());
  for (id,payload) in [(0x20000002u32,terrain.as_slice()),(0x2000000c,&real[bp..bp+bn])]{let mut bad=fixture.clone();bad.extend(id.to_le_bytes());bad.extend((payload.len()as u32).to_le_bytes());bad.extend(payload);assert!(parse(&bad).unwrap_err().contains("duplicate required"));}
 }
 #[test]
 #[ignore = "requires the local terrain fixture under GATELENS_DATA"]
 fn pin_lock_distinct_from_parser(){
  let fixture_bytes = real_map();
  let real = fixture_bytes.as_slice();let mut bad=real.to_vec();bad[13]^=1;assert!(load_pinned_bytes(&bad).unwrap_err().contains("SHA lock"));assert!(load_pinned_bytes(&real[..real.len()-1]).is_err());}
 #[test]
 #[ignore = "requires the local terrain fixture under GATELENS_DATA"]
 fn invalid_indices_rejected_in_actual_mesh(){
  let fixture_bytes = real_map();
  let real = fixture_bytes.as_slice();let mut scene=load_pinned_bytes(real).unwrap();scene.meshes[0].indices[0]=212992;assert!(crate::renderer::validate_scene(&scene).is_err());}

}
