use crate::{data::{Image,Material,Scene},renderer::{Mat4,multiply},ground::{Terrain,Point},warrior::ani};
use gw1_dat_inspector::models::parse_model;
use sha2::{Digest,Sha256};

pub struct GroundMarker {
    rotation: ani::Channel<4>,
    pivot:Point,
    duration_ticks:i32,
}

impl GroundMarker {
    pub fn append(scene:&mut Scene)->Result<Self,String> {
        let data = crate::local_data::art("9097.bin")?;
        let bytes = data.as_slice();
        if format!("{:x}",Sha256::digest(bytes))!="2a22dadc5e42689ad1a275cd5c5e4b0f6e0f03045790c27c5f9b30e80f64b15a" {return Err("Ground marker model hash mismatch".into());}
        let model=parse_model(bytes)?;
        if model.meshes.len()!=3 || model.meshes[0].positions.len()!=14 {return Err("Unexpected marker mesh".into());}
        let mut cursor=ani::Cursor::new(&bytes[5..]);
        let animation=loop {
            let tag=cursor.u32().map_err(|e|e.to_string())?;
            let n=cursor.u32().map_err(|e|e.to_string())?;
            let chunk=cursor.take(n as usize).map_err(|e|e.to_string())?;
            if tag==4001 {break chunk;}
        };
        // Version 38, one prelude, three pivot records, followed by three channel sets.
        let mut c=ani::Cursor::new(animation);
        c.take(88+16).map_err(|e|e.to_string())?;
        let mut origin=[0.;3];
        for value in &mut origin {*value=f32::from_bits(c.u32().map_err(|e|e.to_string())?);}
        let pivot=[origin[0],-origin[2],origin[1]];
        c.take(4+2*16).map_err(|e|e.to_string())?;
        if c.take(6).map_err(|e|e.to_string())? != [0,0,16,0,0,0] {return Err("Unexpected marker channels".into());}
        let rotation=ani::read_channel::<4>(&mut c,16).map_err(|e|e.to_string())?;
        let clip=&animation[1190..1213];
        let duration_ticks=i32::from_le_bytes(clip[9..13].try_into().unwrap())-i32::from_le_bytes(clip[5..9].try_into().unwrap());
        if rotation.times.last()!=Some(&duration_ticks) || duration_ticks!=73333 {return Err("Unexpected marker clip duration".into());}
        let rgba=image::load_from_memory(&crate::local_data::art("31186.png")?).map_err(|e|e.to_string())?.into_rgba8();
        let image=scene.images.len();let material=scene.materials.len();
        scene.images.push(Image{name:"Green arrow 31186".into(),width:rgba.width(),height:rgba.height(),rgba:rgba.into_raw()});
        scene.materials.push(Material{name:"Animated destination arrow".into(),base_color:[1.;4],image:Some(image),alpha_cutoff:0.,alpha_blend:true,double_sided:true});
        let mut mesh=crate::skale::textured_part(bytes,&model.meshes[0],"Destination arm 9097".into(),material)?;
        for vertex in &mut mesh.vertices {
            for (p,center) in vertex.position.iter_mut().zip(pivot) {*p-=center;}
        }
        for _ in 0..4 {scene.meshes.push(mesh.clone());}
        Ok(Self{rotation,pivot,duration_ticks})
    }

    pub fn expired(&self,ms:u64)->bool {ms*100>=self.duration_ticks as u64}

    pub fn matrices(&self,terrain:&Terrain,marker:Option<(Point,u64)>,now:u64)->[Mat4;4] {
        let hidden=[1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.,0.,-20000.,0.,1.];
        let Some(([cx,_,cz],start))=marker else{return [hidden;4]};
        let time=(now.saturating_sub(start)*100).min(self.duration_ticks as u64) as i64;
        let Some([rx,ry,rz,w])=self.rotation.quaternion(time).ok().flatten() else{return [hidden;4]};
        // Exported basis (x,-z,y) with the source rotation convention.
        let (x,y,z)=(-rx,rz,-ry);
        let rot=[1.-2.*(y*y+z*z),2.*(x*y+z*w),2.*(x*z-y*w),0.,
            2.*(x*y-z*w),1.-2.*(x*x+z*z),2.*(y*z+x*w),0.,
            2.*(x*z+y*w),2.*(y*z-x*w),1.-2.*(x*x+y*y),0.,0.,0.,0.,1.];
        let scale=1.6;
        [(0.,1.),(1.,0.),(0.,-1.),(-1.,0.)].map(|(s,c)| {
            let x=cx+scale*(c*self.pivot[0]+s*self.pivot[2]);
            let z=cz+scale*(c*self.pivot[2]-s*self.pivot[0]);
            let Some([_,floor,_])=terrain.point([x,z]) else{return hidden};
            multiply([c*scale,0.,-s*scale,0.,0.,scale,0.,0.,s*scale,0.,c*scale,0.,x,floor+scale*self.pivot[1]+1.,z,1.],rot)
        })
    }
}
