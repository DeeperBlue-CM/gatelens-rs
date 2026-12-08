//! Native OpenGL scene renderer. Geometry/materials come from the extracted scene;
//! no generated world, actors, terrain or replacement meshes are inserted.
use glow::HasContext;

pub type Mat4 = [f32; 16];
pub type Vec3 = [f32; 3];
pub fn camera_movement(yaw: f32, [right, forward]: [f32; 2]) -> [f32; 2] {
    let (s, c) = yaw.sin_cos();
    [-right * c - forward * s, right * s - forward * c]
}
pub const MAX_MESHES: usize = 4096;
pub const MAX_VERTICES: usize = 2_000_000;
pub const MAX_INDICES: usize = 6_000_000;
pub const MAX_IMAGES: usize = 128;
pub const MAX_IMAGE_SIDE: u32 = 4096;
pub const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_TARGET_SIDE:i32=8192;
pub const MAX_TARGET_PIXELS:u64=8_388_608;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}
impl Camera {
    pub fn from_bounds(min: Vec3, max: Vec3) -> Result<Self, String> {
        if !min.iter().chain(max.iter()).all(|v| v.is_finite()) || (0..3).any(|i| min[i] > max[i]) {
            return Err("invalid camera bounds".into());
        }
        let target = std::array::from_fn(|i| min[i] * 0.5 + max[i] * 0.5);
        let radius = length(sub(max, min)) * 0.5;
        if !radius.is_finite() || radius <= 0.0 { return Err("empty camera bounds".into()); }
        let distance = radius * 2.6;
        let camera=Self {target,yaw:0.65,pitch:0.45,distance,fov_y:std::f32::consts::FRAC_PI_3,near:(radius*0.001).max(0.001),far:radius*12.0};
        if ![camera.distance,camera.near,camera.far].iter().all(|v|v.is_finite()){return Err("camera bounds overflow".into());}Ok(camera)
    }
    pub fn eye(&self) -> Result<Vec3, String> {
        if !self.target.iter().all(|v| v.is_finite()) || ![self.yaw,self.pitch,self.distance,self.fov_y,self.near,self.far].iter().all(|v|v.is_finite()) || self.distance<=0.0 || self.pitch.abs()>1.55 {
            return Err("invalid orbit camera".into());
        }
        let eye=[self.target[0]+self.yaw.sin()*self.distance*self.pitch.cos(),self.target[1]+self.distance*self.pitch.sin(),self.target[2]+self.yaw.cos()*self.distance*self.pitch.cos()];
        if !eye.iter().all(|v|v.is_finite()) { return Err("camera overflow".into()); }
        Ok(eye)
    }
    pub fn project_point(&self, point: Vec3, aspect: f32) -> Result<Vec3,String> {
        transform(self.matrix(aspect)?,point)
    }

    pub fn screen_ray(&self, ndc: [f32;2], aspect: f32) -> Result<(Vec3,Vec3),String> {
        let eye = self.eye()?;
        let view = look_at(eye,self.target)?;
        let spread = (self.fov_y * 0.5).tan();
        // The projection reverses screen X to preserve east on the right.
        let ray = std::array::from_fn(|i|
            -view[i*4+2] - view[i*4]*ndc[0]*spread*aspect + view[i*4+1]*ndc[1]*spread);
        Ok((eye,normalized(ray)?))
    }

    pub fn matrix(&self, aspect:f32) -> Result<Mat4,String> {
        // GW's horizontal coordinates are east (+X) and north (+Z).
        // With Y up, a conventional OpenGL view puts east on the left when looking north.
        let mut projection = perspective(self.fov_y,aspect,self.near,self.far)?;
        projection[0] = -projection[0];
        Ok(multiply(projection,look_at(self.eye()?,self.target)?))
    }
}
#[derive(Clone, Copy, Debug)]
pub struct RenderSettings {
    pub fog_density: f32,
    /// Display-space RGB, also used for the viewport background.
    pub fog_color: Vec3,
    pub lighting: bool,
    pub textures: bool,
    /// Explicit preview override for alpha-bearing PNG under inherited Opaque material.
    pub preview_cutout: bool,
}
impl Default for RenderSettings {
    fn default()->Self { Self {fog_density:0.0,fog_color:[0.24,0.29,0.33],lighting:false,textures:true,preview_cutout:true} }
}
fn sub(a:Vec3,b:Vec3)->Vec3 { std::array::from_fn(|i|a[i]-b[i]) }
fn dot(a:Vec3,b:Vec3)->f32 { a[0]*b[0]+a[1]*b[1]+a[2]*b[2] }
fn cross(a:Vec3,b:Vec3)->Vec3 { [a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]] }
fn length(a:Vec3)->f32 { a[0].hypot(a[1]).hypot(a[2]) }
fn normalized(a:Vec3)->Result<Vec3,String> { let d=length(a);if !d.is_finite()||d<=1e-12 {return Err("zero/nonfinite normal".into());} Ok(a.map(|v|v/d)) }
fn identity()->Mat4 { [1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.] }
pub(crate) fn multiply(a:Mat4,b:Mat4)->Mat4 {
    let mut out=[0.;16];for c in 0..4 {for r in 0..4 {out[c*4+r]=a[r]*b[c*4]+a[4+r]*b[c*4+1]+a[8+r]*b[c*4+2]+a[12+r]*b[c*4+3];}}out
}
fn transform(m:Mat4,p:Vec3)->Result<Vec3,String> {
    let w=m[3]*p[0]+m[7]*p[1]+m[11]*p[2]+m[15];
    if !w.is_finite()||w.abs()<1e-12{return Err("point transform w".into());}
    let out=std::array::from_fn(|i|(m[i]*p[0]+m[i+4]*p[1]+m[i+8]*p[2]+m[i+12])/w);
    if !out.iter().all(|v|v.is_finite()){return Err("point transform overflow".into());}Ok(out)
}
fn perspective(fov:f32,aspect:f32,near:f32,far:f32)->Result<Mat4,String> {
    if ![fov,aspect,near,far].iter().all(|v|v.is_finite())||fov<=0.||fov>=std::f32::consts::PI||aspect<=0.||near<=0.||far<=near {return Err("invalid perspective".into());}
    let f=1.0/(fov*0.5).tan();let nf=1.0/(near-far);let mut m=[0.;16];m[0]=f/aspect;m[5]=f;m[10]=(far+near)*nf;m[11]=-1.;m[14]=2.*far*near*nf;
    if !m.iter().all(|v|v.is_finite()){return Err("perspective overflow".into());}Ok(m)
}
fn look_at(eye:Vec3,target:Vec3)->Result<Mat4,String> {
    let z=normalized(sub(eye,target))?;let up=if z[1].abs()>0.95 {[1.,0.,0.]}else{[0.,1.,0.]};
    let x=normalized(cross(up,z))?;let y=cross(z,x);
    Ok([x[0],y[0],z[0],0.,x[1],y[1],z[1],0.,x[2],y[2],z[2],0.,-dot(x,eye),-dot(y,eye),-dot(z,eye),1.])
}
fn normal_matrix(m:Mat4)->Result<[f32;9],String> {
    if !m.iter().all(|v|v.is_finite()) || m[3].abs()>1e-6||m[7].abs()>1e-6||m[11].abs()>1e-6||(m[15]-1.).abs()>1e-6 {return Err("non-affine model matrix".into());}
    let (a,b,c,d,e,f,g,h,i)=(m[0]as f64,m[4]as f64,m[8]as f64,m[1]as f64,m[5]as f64,m[9]as f64,m[2]as f64,m[6]as f64,m[10]as f64);
    let (aa,bb,cc)=(e*i-f*h,f*g-d*i,d*h-e*g);let det=a*aa+b*bb+c*cc;
    if !det.is_finite()||det.abs()<1e-24{return Err("singular model matrix".into());}
    let out=[aa,c*h-b*i,b*f-c*e,bb,a*i-c*g,c*d-a*f,cc,b*g-a*h,a*e-b*d].map(|v|(v/det)as f32);
    if !out.iter().all(|v|v.is_finite()){return Err("normal matrix overflow".into());}Ok(out)
}
fn image_bytes(width:u32,height:u32)->Result<usize,String> {
    if width==0||height==0||width>MAX_IMAGE_SIDE||height>MAX_IMAGE_SIDE{return Err("image dimension bound".into());}
    (width as usize).checked_mul(height as usize).and_then(|n|n.checked_mul(4)).ok_or_else(||"image overflow".into())
}

const VERTEX_BODY:&str=r#"
in vec3 aPosition; in vec3 aNormal; in vec2 aUV;
uniform mat4 uModel; uniform mat4 uVP; uniform mat3 uNormal;
out vec3 vNormal; out vec3 vWorld; out vec2 vUV;
void main(){vec4 p=uModel*vec4(aPosition,1.0);vWorld=p.xyz;vNormal=uNormal*aNormal;vUV=aUV;gl_Position=uVP*p;}
"#;
const FRAGMENT_BODY:&str=r#"
in vec3 vNormal; in vec3 vWorld; in vec2 vUV;
uniform vec4 uColor; uniform sampler2D uDiffuse; uniform bool uTextured;
uniform bool uGround;
uniform bool uLighting; uniform int uAlphaMode; uniform float uCutoff;
uniform vec3 uEye; uniform vec3 uFogColor; uniform float uFogDensity;
out vec4 fragColor;
vec3 toLinear(vec3 c){return mix(c/12.92,pow((c+0.055)/1.055,vec3(2.4)),step(vec3(0.04045),c));}
vec3 toSrgb(vec3 c){return mix(c*12.92,1.055*pow(c,vec3(1.0/2.4))-0.055,step(vec3(0.0031308),c));}
vec3 groundCorner(ivec2 cell, vec2 uv, vec2 dx, vec2 dy){
 ivec2 sampleCell=clamp(cell,ivec2(0),ivec2(415,511));
 int slot=int(round(texelFetch(uDiffuse,sampleCell+ivec2(0,2048),0).a*255.0));
 vec2 origin=vec2(slot%8,slot/8)*256.0;
 vec2 size=vec2(2048.0,2560.0);
 return textureGrad(uDiffuse,(origin+vec2(1.0)+126.0*uv)/size,dx,dy).rgb;
}
void main(){
 vec4 base=uColor;
 if(uTextured && uGround){
    vec2 grid=vUV*vec2(416.0,512.0);
    ivec2 cell=ivec2(floor(grid));
    vec2 uv=fract(grid);
    vec2 scale=126.0/vec2(2048.0,2560.0);
    vec2 dx=dFdx(grid)*scale, dy=dFdy(grid)*scale;
    vec3 top=mix(groundCorner(cell,uv,dx,dy),groundCorner(cell+ivec2(1,0),uv,dx,dy),uv.x);
    vec3 bottom=mix(groundCorner(cell+ivec2(0,1),uv,dx,dy),groundCorner(cell+ivec2(1,1),uv,dx,dy),uv.x);
    base.rgb*=mix(top,bottom,uv.y);
 }else if(uTextured){base*=texture(uDiffuse,vUV);}
 if(uAlphaMode==1 && base.a<uCutoff)discard;
 vec3 face=-cross(dFdx(vWorld),dFdy(vWorld));
 vec3 n=vec3(0.0,1.0,0.0);
 if(length(vNormal)>0.00001)n=normalize(vNormal);else if(length(face)>0.00001)n=normalize(face);
 if(!gl_FrontFacing)n=-n;
 float lit=uLighting?(0.65+0.35*max(dot(n,normalize(vec3(-0.4,0.8,0.3))),0.0)):1.0;
 vec3 linearColor=base.rgb*lit;
 float fog=clamp(1.0-exp(-uFogDensity*length(vWorld-uEye)),0.0,1.0);
 linearColor=mix(linearColor,toLinear(uFogColor),fog);
 fragColor=vec4(toSrgb(max(linearColor,vec3(0.0))),uAlphaMode==2?base.a:1.0);
}
"#;
const COMPOSITE_VERTEX:&str=r#"
out vec2 vUV;
void main(){vec2 p=gl_VertexID==0?vec2(-1.0,-1.0):(gl_VertexID==1?vec2(3.0,-1.0):vec2(-1.0,3.0));vUV=p*0.5+0.5;gl_Position=vec4(p,0.0,1.0);}
"#;
const COMPOSITE_FRAGMENT:&str=r#"
in vec2 vUV; uniform sampler2D uScene; out vec4 fragColor;
void main(){fragColor=texture(uScene,vUV);}
"#;

struct Uniforms {
    ground:glow::UniformLocation,
    model:glow::UniformLocation,vp:glow::UniformLocation,normal:glow::UniformLocation,
    color:glow::UniformLocation,diffuse:glow::UniformLocation,textured:glow::UniformLocation,
    lighting:glow::UniformLocation,alpha_mode:glow::UniformLocation,cutoff:glow::UniformLocation,
    eye:glow::UniformLocation,fog_color:glow::UniformLocation,fog_density:glow::UniformLocation,
}
struct GpuMesh {
    vao:glow::VertexArray,vbo:glow::Buffer,ibo:glow::Buffer,count:i32,vertex_count:usize,
    model:Mat4,normal:[f32;9],center:Vec3,material:usize,mirrored:bool,
    landmark_bounds:Option<[Vec3;2]>,
}
/// Owns GPU handles, never the context/thread. destroy must run with its context current.
pub struct Renderer {
    program:Option<glow::Program>, uniforms:Uniforms,
    composite_program:Option<glow::Program>,composite_sampler:glow::UniformLocation,composite_vao:Option<glow::VertexArray>,
    target:std::sync::Mutex<Option<RenderTarget>>,
    meshes:Vec<GpuMesh>,textures:Vec<glow::Texture>,image_has_alpha:Vec<bool>,materials:Vec<crate::data::Material>,
}

/// Validate the complete CPU scene before allocating any OpenGL object.
pub fn validate_scene(scene:&crate::data::Scene)->Result<(),String> {
    if scene.meshes.is_empty()||scene.meshes.len()>MAX_MESHES||scene.materials.is_empty()||scene.materials.len()>MAX_MESHES||scene.images.len()>MAX_IMAGES{return Err("scene count bound".into());}
    Camera::from_bounds(scene.bounds.min,scene.bounds.max)?;
    let mut rgba_total=0usize;
    for image in &scene.images {
        if image.name.len()>1024{return Err("image name bound".into());}
        let size=image_bytes(image.width,image.height)?;
        if image.rgba.len()!=size{return Err(format!("RGBA length mismatch: {}",image.name));}
        rgba_total=rgba_total.checked_add(size).ok_or("RGBA total overflow")?;
        if rgba_total>MAX_RGBA_BYTES{return Err("RGBA total bound".into());}
    }
    for mat in &scene.materials {
        if mat.name.len()>1024{return Err("material name bound".into());}
        if mat.base_color.iter().any(|v|!v.is_finite()||*v<0.||*v>1.)||!mat.alpha_cutoff.is_finite()||!(0.0..=1.0).contains(&mat.alpha_cutoff)||mat.image.is_some_and(|i|i>=scene.images.len()){return Err(format!("invalid material: {}",mat.name));}
    }
    let(mut vertices,mut indices)=(0usize,0usize);
    for mesh in &scene.meshes {
        if mesh.name.len()>1024{return Err("mesh name bound".into());}
        vertices=vertices.checked_add(mesh.vertices.len()).ok_or("vertex count overflow")?;
        indices=indices.checked_add(mesh.indices.len()).ok_or("index count overflow")?;
        if vertices>MAX_VERTICES||indices>MAX_INDICES||mesh.vertices.is_empty()||mesh.indices.is_empty()||mesh.indices.len()%3!=0||mesh.material>=scene.materials.len(){return Err(format!("mesh shape/count bound: {}",mesh.name));}
        normal_matrix(mesh.world_matrix)?;
        for v in &mesh.vertices {if v.position.iter().chain(v.normal.iter()).chain(v.uv.iter()).any(|x|!x.is_finite()){return Err(format!("nonfinite vertex: {}",mesh.name));}transform(mesh.world_matrix,v.position)?;}
        if mesh.indices.iter().any(|i|*i as usize>=mesh.vertices.len()){return Err(format!("mesh index out of bounds: {}",mesh.name));}
    }
    Ok(())
}

fn vertex_bytes(vertices: &[crate::data::Vertex]) -> Vec<u8> {
    // Preserve extracted vertices including zero sentinel normals. Lighting derivatives
    // are a shader preview option, not a new native normal attribute.
    let mut bytes=Vec::with_capacity(vertices.len()*32);
    for v in vertices {
        for f in v.position.iter().chain(v.normal.iter()).chain(v.uv.iter()){bytes.extend_from_slice(&f.to_ne_bytes());}
    }
    bytes
}
fn mesh_center(mesh:&crate::data::Mesh)->Result<Vec3,String> {
    let mut min=[f32::INFINITY;3];let mut max=[f32::NEG_INFINITY;3];
    for vertex in &mesh.vertices {for j in 0..3 {min[j]=min[j].min(vertex.position[j]);max[j]=max[j].max(vertex.position[j]);}}
    transform(mesh.world_matrix,std::array::from_fn(|j|min[j]*0.5+max[j]*0.5))
}
fn landmark_bounds(mesh: &crate::data::Mesh) -> Result<Option<[Vec3;2]>, String> {
    if !mesh.name.starts_with("Route landmark ") {return Ok(None);}
    let mut bounds=[[f32::INFINITY;3],[f32::NEG_INFINITY;3]];
    for v in &mesh.vertices {
        let p=transform(mesh.world_matrix,v.position)?;
        for i in 0..3 {
            bounds[0][i]=bounds[0][i].min(p[i]);
            bounds[1][i]=bounds[1][i].max(p[i]);
        }
    }
    Ok(Some(bounds))
}

// Hide architecture that falls between the camera and its subject. The margin keeps
// the Warrior's shoulders visible when the centre line just grazes a wall.
fn obscures_subject(bounds:[Vec3;2], eye:Vec3, target:Vec3) -> bool {
    let (mut near,mut far)=(0f32,1f32);
    for i in 0..3 {
        let lo=bounds[0][i]-30.;
        let hi=bounds[1][i]+30.;
        let delta=target[i]-eye[i];
        if delta.abs()<0.0001 {
            if eye[i]<lo || eye[i]>hi {return false;}
        } else {
            let a=(lo-eye[i])/delta;
            let b=(hi-eye[i])/delta;
            near=near.max(a.min(b));
            far=far.min(a.max(b));
            if near>far {return false;}
        }
    }
    true
}

fn mirrored(m:Mat4)->bool {dot([m[0],m[1],m[2]],cross([m[4],m[5],m[6]],[m[8],m[9],m[10]]))<0.}
fn alpha_profile(mat:&crate::data::Material,has_alpha:bool,settings:&RenderSettings)->(i32,f32){
    let preview=settings.preview_cutout&&settings.textures&&!mat.alpha_blend&&mat.alpha_cutoff==0.&&has_alpha;
    (if mat.alpha_blend{2}else if mat.alpha_cutoff>0.||preview{1}else{0},if preview{0.5}else{mat.alpha_cutoff})
}

impl Renderer {
    /// Requires current desktop OpenGL>=3.2 or OpenGL ES>=3.0 context.
    pub fn new(gl:&glow::Context,scene:&crate::data::Scene)->Result<Self,String> {
        validate_scene(scene)?;
        let version=gl.version();
        if (!version.is_embedded&&(version.major<3||(version.major==3&&version.minor<2)))||(version.is_embedded&&version.major<3){return Err("OpenGL3.2 / ES3.0 required".into());}
        unsafe {
            let state=GlState::capture(gl);
            let result=Self::create_gpu(gl,scene);
            state.restore(gl);
            result
        }
    }
    unsafe fn create_gpu(gl:&glow::Context,scene:&crate::data::Scene)->Result<Self,String> {
        let max_side=gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).max(0)as u32;
        if scene.images.iter().any(|i|i.width>max_side||i.height>max_side){return Err("texture exceeds GPU limit".into());}
        let program=make_program(gl)?;
        let uniforms=match Uniforms::new(gl,program){Ok(u)=>u,Err(e)=>{gl.delete_program(program);return Err(e);}};
        let composite=match make_program_sources(gl,COMPOSITE_VERTEX,COMPOSITE_FRAGMENT){Ok(p)=>p,Err(e)=>{gl.delete_program(program);return Err(e);}};
        let sampler=match gl.get_uniform_location(composite,"uScene"){Some(l)=>l,None=>{gl.delete_program(composite);gl.delete_program(program);return Err("missing composite sampler".into());}};
        let composite_vao=match gl.create_vertex_array(){Ok(v)=>v,Err(e)=>{gl.delete_program(composite);gl.delete_program(program);return Err(e);}};
        let mut out=Self{program:Some(program),uniforms,composite_program:Some(composite),composite_sampler:sampler,composite_vao:Some(composite_vao),target:std::sync::Mutex::new(None),meshes:Vec::new(),textures:Vec::new(),image_has_alpha:scene.images.iter().map(|i|i.rgba.chunks_exact(4).any(|p|p[3]<255)).collect(),materials:scene.materials.clone()};
        let loaded=(||->Result<(),String>{
            gl.active_texture(glow::TEXTURE0);gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER,None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT,1);gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH,0);gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS,0);gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS,0);
            for image in &scene.images {
                let texture=gl.create_texture()?;out.textures.push(texture);gl.bind_texture(glow::TEXTURE_2D,Some(texture));
                // PNG RGBA row order and GLB UV values retained: no arbitrary image/UV flip.
                gl.tex_image_2d(glow::TEXTURE_2D,0,glow::SRGB8_ALPHA8 as i32,image.width as i32,image.height as i32,0,glow::RGBA,glow::UNSIGNED_BYTE,glow::PixelUnpackData::Slice(Some(&image.rgba)));
                gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_MIN_FILTER,glow::LINEAR_MIPMAP_LINEAR as i32);gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_MAG_FILTER,glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_WRAP_S,glow::REPEAT as i32);gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_WRAP_T,glow::REPEAT as i32);gl.generate_mipmap(glow::TEXTURE_2D);
            }
            for mesh in &scene.meshes {
                let bytes=vertex_bytes(&mesh.vertices);let center=mesh_center(mesh)?;
                let vao=gl.create_vertex_array()?;
                let vbo=match gl.create_buffer(){Ok(v)=>v,Err(e)=>{gl.delete_vertex_array(vao);return Err(e);}};
                let ibo=match gl.create_buffer(){Ok(v)=>v,Err(e)=>{gl.delete_vertex_array(vao);gl.delete_buffer(vbo);return Err(e);}};
                let gpu=GpuMesh{landmark_bounds:landmark_bounds(mesh)?,vao,vbo,ibo,count:mesh.indices.len()as i32,vertex_count:mesh.vertices.len(),model:mesh.world_matrix,normal:normal_matrix(mesh.world_matrix)?,center,material:mesh.material,mirrored:mirrored(mesh.world_matrix)};
                out.meshes.push(gpu);
                gl.bind_vertex_array(Some(vao));gl.bind_buffer(glow::ARRAY_BUFFER,Some(vbo));gl.buffer_data_u8_slice(glow::ARRAY_BUFFER,&bytes,glow::STATIC_DRAW);
                let mut index_bytes=Vec::with_capacity(mesh.indices.len()*4);for index in &mesh.indices{index_bytes.extend_from_slice(&index.to_ne_bytes());}
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER,Some(ibo));gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER,&index_bytes,glow::STATIC_DRAW);
                for (slot,size,offset) in [(0,3,0),(1,3,12),(2,2,24)]{gl.enable_vertex_attrib_array(slot);gl.vertex_attrib_pointer_f32(slot,size,glow::FLOAT,false,32,offset);}
            }
            let error=gl.get_error();if error!=glow::NO_ERROR{return Err(format!("OpenGL scene upload error 0x{error:04x}"));}
            Ok(())
        })();
        if let Err(error)=loaded{out.destroy(gl);return Err(error);}Ok(out)
    }
    /// Viewport [left,bottom,width,height] in framebuffer pixels, from the egui callback.
    // Dynamic prototype parts use meshes centred on their local origins.
    pub fn update_models(&mut self, start: usize, models: &[Mat4]) -> Result<(), String> {
        let end = start.checked_add(models.len()).ok_or("dynamic mesh range overflow")?;
        let meshes = self.meshes.get_mut(start..end).ok_or("dynamic mesh range")?;
        for (mesh, model) in meshes.iter_mut().zip(models) {
            mesh.normal = normal_matrix(*model)?;
            mesh.model = *model;
            mesh.center = [model[12], model[13], model[14]];
            mesh.mirrored = mirrored(*model);
        }
        Ok(())
    }

    pub fn update_skinned(
        &mut self,
        gl: &glow::Context,
        start: usize,
        parts: &[Vec<crate::data::Vertex>],
        model: Mat4,
    ) -> Result<(), String> {
        let end = start.checked_add(parts.len()).ok_or("skinned mesh range overflow")?;
        let meshes = self.meshes.get_mut(start..end).ok_or("skinned mesh range")?;
        let normal = normal_matrix(model)?;
        for (mesh, vertices) in meshes.iter().zip(parts) {
            if vertices.len() != mesh.vertex_count {
                return Err("skinned vertex count changed".into());
            }
        }
        unsafe {
            let previous = gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING);
            for (mesh, vertices) in meshes.iter_mut().zip(parts) {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh.vbo));
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, &vertex_bytes(vertices));
                mesh.normal = normal;
                mesh.model = model;
                mesh.center = [model[12], model[13], model[14]];
                mesh.mirrored = mirrored(model);
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, previous);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                return Err(format!("OpenGL skin upload error 0x{error:04x}"));
            }
        }
        Ok(())
    }

    pub fn render(&self,gl:&glow::Context,camera:&Camera,viewport:[i32;4],settings:&RenderSettings)->Result<(),String> {
        let program=self.program.ok_or("renderer destroyed")?;
        if viewport[2]<=0||viewport[3]<=0{return Ok(());}
        target_bytes(viewport[2],viewport[3])?;
        if !settings.fog_density.is_finite()||settings.fog_density<0.||settings.fog_density>10.||settings.fog_color.iter().any(|v|!v.is_finite()||*v<0.||*v>1.){return Err("invalid render settings".into());}
        let eye=camera.eye()?;let vp=camera.matrix(viewport[2]as f32/viewport[3]as f32)?;
        let composite=self.composite_program.ok_or("composite renderer destroyed")?;
        let composite_vao=self.composite_vao.ok_or("composite VAO destroyed")?;
        let mut target=self.target.lock().map_err(|_|"render target lock poisoned")?;
        unsafe {
            let state=GlState::capture(gl);
            let clip=if state.enabled[3]{intersect_rect(viewport,state.scissor)}else{viewport};
            if clip[2]<=0||clip[3]<=0{return Ok(());}
            if target.as_ref().is_none_or(|t|t.width!=viewport[2]||t.height!=viewport[3]){
                let replacement=match RenderTarget::new(gl,viewport[2],viewport[3]){Ok(t)=>t,Err(e)=>{state.restore(gl);return Err(e);}};
                if let Some(old)=target.replace(replacement){old.destroy(gl);}
            }
            let target=target.as_ref().ok_or("missing render target")?;
            gl.bind_framebuffer(glow::FRAMEBUFFER,Some(target.fbo));
            if gl.check_framebuffer_status(glow::FRAMEBUFFER)!=glow::FRAMEBUFFER_COMPLETE||target.depth_bits<24{state.restore(gl);return Err("private framebuffer/depth validation failed".into());}
            gl.viewport(0,0,viewport[2],viewport[3]);gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::DEPTH_TEST);gl.depth_func(glow::LEQUAL);gl.depth_mask(true);gl.depth_range_f32(0.,1.);
            gl.disable(glow::STENCIL_TEST);gl.disable(glow::POLYGON_OFFSET_FILL);gl.disable(glow::SAMPLE_ALPHA_TO_COVERAGE);gl.disable(glow::BLEND);
            if !gl.version().is_embedded{gl.disable(glow::FRAMEBUFFER_SRGB);}
            gl.color_mask(true,true,true,true);gl.clear_color(settings.fog_color[0],settings.fog_color[1],settings.fog_color[2],1.);gl.clear_depth_f32(1.);gl.clear(glow::COLOR_BUFFER_BIT|glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(program));gl.active_texture(glow::TEXTURE0);
            let u=&self.uniforms;gl.uniform_matrix_4_f32_slice(Some(&u.vp),false,&vp);gl.uniform_3_f32_slice(Some(&u.eye),&eye);
            gl.uniform_3_f32_slice(Some(&u.fog_color),&settings.fog_color);gl.uniform_1_f32(Some(&u.fog_density),settings.fog_density);gl.uniform_1_i32(Some(&u.lighting),i32::from(settings.lighting));gl.uniform_1_i32(Some(&u.diffuse),0);
            let visible=|m:&&GpuMesh| !m.landmark_bounds.is_some_and(|b|obscures_subject(b,eye,camera.target));
            for mesh in self.meshes.iter().filter(visible).filter(|m|!self.materials[m.material].alpha_blend){self.draw(gl,mesh,settings);}
            let mut blended:Vec<&GpuMesh>=self.meshes.iter().filter(visible).filter(|m|self.materials[m.material].alpha_blend).collect();
            blended.sort_by(|a,b|length(sub(b.center,eye)).total_cmp(&length(sub(a.center,eye))));
            gl.enable(glow::BLEND);gl.blend_equation_separate(glow::FUNC_ADD,glow::FUNC_ADD);gl.blend_func_separate(glow::SRC_ALPHA,glow::ONE_MINUS_SRC_ALPHA,glow::ONE,glow::ONE_MINUS_SRC_ALPHA);gl.depth_mask(false);
            for mesh in blended{self.draw(gl,mesh,settings);}
            // Compose into the exact target active on entry, including screenshot/offscreen targets.
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER,state.draw_fbo);
            gl.viewport(viewport[0],viewport[1],viewport[2],viewport[3]);gl.enable(glow::SCISSOR_TEST);gl.scissor(clip[0],clip[1],clip[2],clip[3]);
            gl.disable(glow::DEPTH_TEST);gl.depth_mask(false);gl.disable(glow::BLEND);gl.disable(glow::CULL_FACE);
            gl.use_program(Some(composite));gl.bind_vertex_array(Some(composite_vao));gl.bind_texture(glow::TEXTURE_2D,Some(target.color));gl.uniform_1_i32(Some(&self.composite_sampler),0);gl.draw_arrays(glow::TRIANGLES,0,3);
            let error=gl.get_error();state.restore(gl);
            if error!=glow::NO_ERROR{return Err(format!("OpenGL render error 0x{error:04x}"));}
        }Ok(())
    }
    unsafe fn draw(&self,gl:&glow::Context,mesh:&GpuMesh,settings:&RenderSettings){
        let mat=&self.materials[mesh.material];let u=&self.uniforms;
        gl.uniform_1_i32(Some(&u.ground),i32::from(mat.name==crate::shared_terrain::GROUND_MATERIAL));
        if mat.double_sided{gl.disable(glow::CULL_FACE);}else{gl.enable(glow::CULL_FACE);gl.cull_face(glow::BACK);}
        gl.front_face(if mesh.mirrored{glow::CCW}else{glow::CW});
        gl.bind_vertex_array(Some(mesh.vao));gl.uniform_matrix_4_f32_slice(Some(&u.model),false,&mesh.model);gl.uniform_matrix_3_f32_slice(Some(&u.normal),false,&mesh.normal);gl.uniform_4_f32_slice(Some(&u.color),&mat.base_color);
        let (alpha_mode,cutoff)=alpha_profile(mat,mat.image.is_some_and(|i|self.image_has_alpha[i]),settings);
        gl.uniform_1_i32(Some(&u.alpha_mode),alpha_mode);gl.uniform_1_f32(Some(&u.cutoff),cutoff);
        let texture=if settings.textures{mat.image.map(|i|self.textures[i])}else{None};
        gl.uniform_1_i32(Some(&u.textured),i32::from(texture.is_some()));gl.bind_texture(glow::TEXTURE_2D,texture);gl.draw_elements(glow::TRIANGLES,mesh.count,glow::UNSIGNED_INT,0);
    }
    pub fn destroy(&mut self,gl:&glow::Context){unsafe{if let Some(t)=self.target.get_mut().unwrap_or_else(|p|p.into_inner()).take(){t.destroy(gl);}if let Some(v)=self.composite_vao.take(){gl.delete_vertex_array(v);}if let Some(p)=self.composite_program.take(){gl.delete_program(p);}for m in self.meshes.drain(..){gl.delete_vertex_array(m.vao);gl.delete_buffer(m.vbo);gl.delete_buffer(m.ibo);}for t in self.textures.drain(..){gl.delete_texture(t);}if let Some(p)=self.program.take(){gl.delete_program(p);}}}
}

struct RenderTarget {fbo:glow::Framebuffer,color:glow::Texture,depth:glow::Renderbuffer,width:i32,height:i32,depth_bits:i32}
impl RenderTarget {
    unsafe fn new(gl:&glow::Context,width:i32,height:i32)->Result<Self,String>{
        target_bytes(width,height)?;
        let max=gl.get_parameter_i32(glow::MAX_RENDERBUFFER_SIZE).min(gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE));
        if width>max||height>max{return Err("private framebuffer exceeds GPU limit".into());}
        let fbo=gl.create_framebuffer()?;
        let color=match gl.create_texture(){Ok(t)=>t,Err(e)=>{gl.delete_framebuffer(fbo);return Err(e);}};
        let depth=match gl.create_renderbuffer(){Ok(r)=>r,Err(e)=>{gl.delete_texture(color);gl.delete_framebuffer(fbo);return Err(e);}};
        let mut out=Self{fbo,color,depth,width,height,depth_bits:0};
        let complete=(||->Result<(),String>{
            gl.bind_framebuffer(glow::FRAMEBUFFER,Some(fbo));gl.active_texture(glow::TEXTURE0);gl.bind_texture(glow::TEXTURE_2D,Some(color));
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER,None);
            gl.tex_image_2d(glow::TEXTURE_2D,0,glow::RGBA8 as i32,width,height,0,glow::RGBA,glow::UNSIGNED_BYTE,glow::PixelUnpackData::Slice(None));
            gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_MIN_FILTER,glow::LINEAR as i32);gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_MAG_FILTER,glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_WRAP_S,glow::CLAMP_TO_EDGE as i32);gl.tex_parameter_i32(glow::TEXTURE_2D,glow::TEXTURE_WRAP_T,glow::CLAMP_TO_EDGE as i32);
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER,glow::COLOR_ATTACHMENT0,glow::TEXTURE_2D,Some(color),0);
            gl.bind_renderbuffer(glow::RENDERBUFFER,Some(depth));gl.renderbuffer_storage(glow::RENDERBUFFER,glow::DEPTH_COMPONENT24,width,height);
            out.depth_bits=gl.get_renderbuffer_parameter_i32(glow::RENDERBUFFER,glow::RENDERBUFFER_DEPTH_SIZE);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER,glow::DEPTH_ATTACHMENT,glow::RENDERBUFFER,Some(depth));
            let status=gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status!=glow::FRAMEBUFFER_COMPLETE{return Err(format!("private framebuffer incomplete0x{status:04x}"));}
            if out.depth_bits<24{return Err(format!("private depth buffer has {}bits;24required",out.depth_bits));}
            let error=gl.get_error();if error!=glow::NO_ERROR{return Err(format!("private framebuffer allocation error0x{error:04x}"));}Ok(())
        })();
        if let Err(error)=complete{out.destroy(gl);return Err(error);}Ok(out)
    }
    unsafe fn destroy(self,gl:&glow::Context){gl.delete_framebuffer(self.fbo);gl.delete_texture(self.color);gl.delete_renderbuffer(self.depth);}
}
fn target_bytes(width:i32,height:i32)->Result<u64,String>{
    if width<=0||height<=0||width>MAX_TARGET_SIDE||height>MAX_TARGET_SIDE{return Err("private framebuffer dimension bound".into());}
    let pixels=(width as u64)*(height as u64);if pixels>MAX_TARGET_PIXELS{return Err("private framebuffer pixel bound".into());}
    Ok(pixels*8) // RGBA8 + conservative4bytes/pixel DEPTH24 storage estimate.
}

unsafe fn make_program(gl:&glow::Context)->Result<glow::Program,String>{
    make_program_sources(gl,VERTEX_BODY,FRAGMENT_BODY)
}
unsafe fn make_program_sources(gl:&glow::Context,vertex:&str,fragment:&str)->Result<glow::Program,String>{
    let prefix=if gl.version().is_embedded{"#version 300 es\nprecision highp float;\n"}else{"#version 150\n"};
    let mut shaders=Vec::new();
    for (kind,body) in [(glow::VERTEX_SHADER,vertex),(glow::FRAGMENT_SHADER,fragment)] {
        let shader=match gl.create_shader(kind){Ok(s)=>s,Err(e)=>{for s in shaders{gl.delete_shader(s);}return Err(e);}};
        gl.shader_source(shader,&format!("{prefix}{body}"));gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader){let e=gl.get_shader_info_log(shader);gl.delete_shader(shader);for s in shaders{gl.delete_shader(s);}return Err(format!("scene shader compilation: {e}"));}shaders.push(shader);
    }
    let program=match gl.create_program(){Ok(p)=>p,Err(e)=>{for s in shaders{gl.delete_shader(s);}return Err(e);}};
    for &shader in &shaders{gl.attach_shader(program,shader);}for (i,name)in[(0,"aPosition"),(1,"aNormal"),(2,"aUV")]{gl.bind_attrib_location(program,i,name);}gl.link_program(program);
    let valid=gl.get_program_link_status(program);let log=gl.get_program_info_log(program);for s in shaders{gl.detach_shader(program,s);gl.delete_shader(s);}
    if !valid{gl.delete_program(program);return Err(format!("scene shader link: {log}"));}Ok(program)
}
impl Uniforms {
    unsafe fn new(gl:&glow::Context,p:glow::Program)->Result<Self,String>{
        let loc=|name:&str|gl.get_uniform_location(p,name).ok_or_else(||format!("missing shader uniform {name}"));
        Ok(Self{ground:loc("uGround")?,model:loc("uModel")?,vp:loc("uVP")?,normal:loc("uNormal")?,color:loc("uColor")?,diffuse:loc("uDiffuse")?,textured:loc("uTextured")?,lighting:loc("uLighting")?,alpha_mode:loc("uAlphaMode")?,cutoff:loc("uCutoff")?,eye:loc("uEye")?,fog_color:loc("uFogColor")?,fog_density:loc("uFogDensity")?})
    }
}

const CAPS:[u32;7]=[glow::DEPTH_TEST,glow::BLEND,glow::CULL_FACE,glow::SCISSOR_TEST,glow::STENCIL_TEST,glow::POLYGON_OFFSET_FILL,glow::SAMPLE_ALPHA_TO_COVERAGE];
struct GlState {
    draw_fbo:Option<glow::Framebuffer>,read_fbo:Option<glow::Framebuffer>,renderbuffer:Option<glow::Renderbuffer>,
    program:Option<glow::Program>,vao:Option<glow::VertexArray>,array:Option<glow::Buffer>,element:Option<glow::Buffer>,unpack:Option<glow::Buffer>,texture:Option<glow::Texture>,active:i32,
    viewport:[i32;4],scissor:[i32;4],enabled:[bool;7],srgb:Option<bool>,color_mask:[bool;4],depth_mask:bool,depth_func:i32,front:i32,cull:i32,
    blend:[i32;6],pixel:[i32;4],clear_color:[f32;4],clear_depth:f32,depth_range:[f32;2],
}
impl GlState {
    unsafe fn capture(gl:&glow::Context)->Self{
        let active=gl.get_parameter_i32(glow::ACTIVE_TEXTURE);gl.active_texture(glow::TEXTURE0);let texture=gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);gl.active_texture(active as u32);
        let mut viewport=[0;4];let mut scissor=[0;4];let mut clear_color=[0.;4];let mut depth_range=[0.;2];
        gl.get_parameter_i32_slice(glow::VIEWPORT,&mut viewport);gl.get_parameter_i32_slice(glow::SCISSOR_BOX,&mut scissor);gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE,&mut clear_color);gl.get_parameter_f32_slice(glow::DEPTH_RANGE,&mut depth_range);
        Self{draw_fbo:gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),read_fbo:gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),renderbuffer:gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING),program:gl.get_parameter_program(glow::CURRENT_PROGRAM),vao:gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),array:gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),element:gl.get_parameter_buffer(glow::ELEMENT_ARRAY_BUFFER_BINDING),unpack:gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING),texture,active,viewport,scissor,enabled:CAPS.map(|c|gl.is_enabled(c)),srgb:if gl.version().is_embedded{None}else{Some(gl.is_enabled(glow::FRAMEBUFFER_SRGB))},color_mask:gl.get_parameter_bool_array(glow::COLOR_WRITEMASK),depth_mask:gl.get_parameter_bool(glow::DEPTH_WRITEMASK),depth_func:gl.get_parameter_i32(glow::DEPTH_FUNC),front:gl.get_parameter_i32(glow::FRONT_FACE),cull:gl.get_parameter_i32(glow::CULL_FACE_MODE),blend:[glow::BLEND_SRC_RGB,glow::BLEND_DST_RGB,glow::BLEND_SRC_ALPHA,glow::BLEND_DST_ALPHA,glow::BLEND_EQUATION_RGB,glow::BLEND_EQUATION_ALPHA].map(|p|gl.get_parameter_i32(p)),pixel:[glow::UNPACK_ALIGNMENT,glow::UNPACK_ROW_LENGTH,glow::UNPACK_SKIP_ROWS,glow::UNPACK_SKIP_PIXELS].map(|p|gl.get_parameter_i32(p)),clear_color,clear_depth:gl.get_parameter_f32(glow::DEPTH_CLEAR_VALUE),depth_range}
    }
    unsafe fn restore(&self,gl:&glow::Context){
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER,self.draw_fbo);gl.bind_framebuffer(glow::READ_FRAMEBUFFER,self.read_fbo);gl.bind_renderbuffer(glow::RENDERBUFFER,self.renderbuffer);
        for (i,cap) in CAPS.into_iter().enumerate(){if self.enabled[i]{gl.enable(cap);}else{gl.disable(cap);}}
        if let Some(enabled)=self.srgb{if enabled{gl.enable(glow::FRAMEBUFFER_SRGB);}else{gl.disable(glow::FRAMEBUFFER_SRGB);}}
        gl.use_program(self.program);gl.bind_vertex_array(self.vao);gl.bind_buffer(glow::ARRAY_BUFFER,self.array);if self.vao.is_some(){gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER,self.element);}gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER,self.unpack);
        gl.active_texture(glow::TEXTURE0);gl.bind_texture(glow::TEXTURE_2D,self.texture);gl.active_texture(self.active as u32);
        gl.viewport(self.viewport[0],self.viewport[1],self.viewport[2],self.viewport[3]);gl.scissor(self.scissor[0],self.scissor[1],self.scissor[2],self.scissor[3]);
        gl.color_mask(self.color_mask[0],self.color_mask[1],self.color_mask[2],self.color_mask[3]);gl.depth_mask(self.depth_mask);gl.depth_func(self.depth_func as u32);gl.depth_range_f32(self.depth_range[0],self.depth_range[1]);gl.front_face(self.front as u32);gl.cull_face(self.cull as u32);
        gl.blend_func_separate(self.blend[0]as u32,self.blend[1]as u32,self.blend[2]as u32,self.blend[3]as u32);gl.blend_equation_separate(self.blend[4]as u32,self.blend[5]as u32);
        for (i,param) in [glow::UNPACK_ALIGNMENT,glow::UNPACK_ROW_LENGTH,glow::UNPACK_SKIP_ROWS,glow::UNPACK_SKIP_PIXELS].into_iter().enumerate(){gl.pixel_store_i32(param,self.pixel[i]);}
        gl.clear_color(self.clear_color[0],self.clear_color[1],self.clear_color[2],self.clear_color[3]);gl.clear_depth_f32(self.clear_depth);
    }
}
fn intersect_rect(a:[i32;4],b:[i32;4])->[i32;4]{
    let x=i64::from(a[0]).max(i64::from(b[0]));let y=i64::from(a[1]).max(i64::from(b[1]));
    let right=(i64::from(a[0])+i64::from(a[2])).min(i64::from(b[0])+i64::from(b[2]));let top=(i64::from(a[1])+i64::from(a[3])).min(i64::from(b[1])+i64::from(b[3]));
    [x as i32,y as i32,(right-x).max(0).min(i64::from(i32::MAX))as i32,(top-y).max(0).min(i64::from(i32::MAX))as i32]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Bounds,Image,Material,Mesh,Scene,Vertex};
    fn near(a:f32,b:f32){assert!((a-b).abs()<1e-4,"{a} != {b}");}
    #[test]
    fn east_projects_right_when_facing_north_and_controls_follow_orbit() {
        let mut cam=Camera::from_bounds([-100.;3],[100.;3]).unwrap();
        cam.yaw=std::f32::consts::PI;
        let east=transform(cam.matrix(1.).unwrap(),[10.,0.,0.]).unwrap();
        assert!(east[0]>0.);
        for deg in [0_f32,35.,90.,180.,270.] {
            cam.yaw=deg.to_radians();
            let m=cam.matrix(1.).unwrap();
            let [rx,rz]=camera_movement(cam.yaw,[1.,0.]);
            let [fx,fz]=camera_movement(cam.yaw,[0.,1.]);
            let right=transform(m,[rx*10.,0.,rz*10.]).unwrap();
            let ahead=transform(m,[fx*10.,0.,fz*10.]).unwrap();
            assert!(right[0]>0. && right[1].abs()<0.0001 && ahead[1]>0. && ahead[0].abs()<0.0001);
        }
    }
    fn vector(a:Vec3,b:Vec3){for i in 0..3{near(a[i],b[i]);}}
    fn scene()->Scene {
        Scene {map_mft:0,source_sha256:"synthetic-test-only".into(),meshes:vec![Mesh{name:"test triangle only".into(),vertices:vec![Vertex{position:[0.,0.,0.],normal:[0.;3],uv:[0.,0.]},Vertex{position:[0.,0.,2.],normal:[0.;3],uv:[0.,1.]},Vertex{position:[2.,0.,0.],normal:[0.;3],uv:[1.,0.]}],indices:vec![0,1,2],world_matrix:identity(),material:0}],materials:vec![Material{name:"test material".into(),base_color:[1.;4],image:None,alpha_cutoff:0.,alpha_blend:false,double_sided:true}],images:vec![],bounds:Bounds{min:[0.,0.,0.],max:[2.,1.,2.]},notes:vec!["unit fixture, never inserted into app".into()]}
    }
    #[test]fn column_major_composition(){let mut t=identity();t[12]=3.;t[13]=4.;t[14]=5.;let mut s=identity();s[0]=2.;s[5]=3.;s[10]=4.;vector(transform(multiply(t,s),[1.,2.,3.]).unwrap(),[5.,10.,17.]);}
    #[test]fn camera_view_negative_z(){let eye=[3.,4.,8.];let target=[1.,2.,0.];let m=look_at(eye,target).unwrap();vector(transform(m,eye).unwrap(),[0.;3]);let p=transform(m,target).unwrap();near(p[0],0.);near(p[1],0.);assert!(p[2]<0.);}
    #[test]fn vertical_camera_and_degenerate_rejection(){assert!(look_at([0.,4.,0.],[0.;3]).unwrap().iter().all(|v|v.is_finite()));assert!(look_at([0.;3],[0.;3]).is_err());}
    #[test]
    fn screen_rays_invert_the_drawn_projection() {
        let mut camera=Camera::from_bounds([-100.;3],[100.;3]).unwrap();
        camera.target=[9240.,700.,-1190.];
        for yaw in [-2.4,0.,1.37] {
            camera.yaw=yaw;
            for aspect in [0.8,1.77] {
                for ndc in [[0.,0.],[-0.65,0.28],[0.8,-0.75]] {
                    let (eye,ray)=camera.screen_ray(ndc,aspect).unwrap();
                    let point=std::array::from_fn(|i|eye[i]+ray[i]*500.);
                    let projected=transform(camera.matrix(aspect).unwrap(),point).unwrap();
                    assert!((projected[0]-ndc[0]).abs()<0.00002 && (projected[1]-ndc[1]).abs()<0.00002);
                }
            }
        }
    }

    #[test]fn perspective_planes(){let p=perspective(1.,1.8,0.1,100.).unwrap();near(transform(p,[0.,0.,-0.1]).unwrap()[2],-1.);near(transform(p,[0.,0.,-100.]).unwrap()[2],1.);assert!(perspective(0.,1.,0.1,100.).is_err());assert!(perspective(1.,1.,2.,1.).is_err());}
    #[test]fn normal_nonuniform_perpendicular(){let m=[2.,0.,0.,0.,0.,3.,0.,0.,0.,0.,0.5,0.,7.,8.,9.,1.];let n=normal_matrix(m).unwrap();let t=[2.,3.,0.];let normal=[n[0]-n[3],n[1]-n[4],n[2]-n[5]];near(dot(t,normal),0.);let mut zero=identity();zero[0]=0.;assert!(normal_matrix(zero).is_err());}
    #[test]fn mirrored_handedness(){assert!(!mirrored(identity()));let mut m=identity();m[0]=-1.;assert!(mirrored(m));assert!(normal_matrix(m).is_ok());}
    #[test]fn camera_keeps_actual_scene_units(){let c=Camera::from_bounds([100.,20.,-80.],[140.,30.,-20.]).unwrap();vector(c.target,[120.,25.,-50.]);assert!(c.distance>60.);assert!(c.matrix(1.8).unwrap().iter().all(|v|v.is_finite()));}
    #[test]fn camera_bad_bounds_and_overflow(){assert!(Camera::from_bounds([0.;3],[0.;3]).is_err());assert!(Camera::from_bounds([3.,0.,0.],[1.;3]).is_err());assert!(Camera::from_bounds([-1e38;3],[1e38;3]).is_err());let mut c=Camera::from_bounds([0.;3],[1.;3]).unwrap();c.yaw=f32::NAN;assert!(c.eye().is_err());}
    #[test]fn viewport_clip_intersection(){assert_eq!(intersect_rect([10,10,50,50],[0,0,20,20]),[10,10,10,10]);assert_eq!(intersect_rect([0,0,4,4],[8,8,3,3]),[8,8,0,0]);let r=intersect_rect([i32::MAX-2,0,10,10],[i32::MAX-1,0,8,8]);assert_eq!(r,[i32::MAX-1,0,8,8]);}
    #[test]fn image_dimensions_include_real_terrain(){assert_eq!(image_bytes(2300,1020).unwrap(),9_384_000);assert!(image_bytes(0,1).is_err());assert!(image_bytes(4097,1).is_err());}
    #[test]
    fn valid_scene_and_stride_preserve_zero_normals() {
        let scene = scene();
        validate_scene(&scene).unwrap();
        let bytes = vertex_bytes(&scene.meshes[0].vertices);
        assert_eq!(bytes.len(), 96);
        for channel in bytes[12..24].chunks_exact(4) {
            assert_eq!(f32::from_ne_bytes(channel.try_into().unwrap()), 0.);
        }
        assert_eq!(f32::from_ne_bytes(bytes[60..64].try_into().unwrap()), 1.);
    }
    #[test]fn index_out_of_bounds_and_partial_triangle(){let mut s=scene();s.meshes[0].indices[2]=99;assert!(validate_scene(&s).is_err());s.meshes[0].indices=vec![0,1];assert!(validate_scene(&s).is_err());}
    #[test]fn nonfinite_vertices_and_projective_matrix(){let mut s=scene();s.meshes[0].vertices[0].uv[0]=f32::NAN;assert!(validate_scene(&s).is_err());s.meshes[0].vertices[0].uv[0]=0.;s.meshes[0].world_matrix[3]=1.;assert!(validate_scene(&s).is_err());}
    #[test]fn world_transform_overflow_rejected(){let mut s=scene();s.meshes[0].world_matrix[0]=1e38;s.meshes[0].vertices[2].position[0]=100.;assert!(validate_scene(&s).is_err());}
    #[test]fn rgba_mismatch_and_count_bounds(){let mut s=scene();s.images.push(Image{name:"bad".into(),width:1,height:1,rgba:vec![0;3]});assert!(validate_scene(&s).is_err());s.images=vec![Image{name:"tiny".into(),width:1,height:1,rgba:vec![255;4]};MAX_IMAGES+1];assert!(validate_scene(&s).is_err());}
    #[test]fn material_bad_reference_cutoff_and_missing_material(){let mut s=scene();s.materials[0].image=Some(0);assert!(validate_scene(&s).is_err());s.materials[0].image=None;s.materials[0].alpha_cutoff=f32::NAN;assert!(validate_scene(&s).is_err());s.materials.clear();assert!(validate_scene(&s).is_err());}
    #[test]fn shader_alpha_is_explicit_preview_policy(){let s=scene();let m=&s.materials[0];let mut settings=RenderSettings::default();assert!(!settings.lighting);assert_eq!(alpha_profile(m,false,&settings),(0,0.));assert_eq!(alpha_profile(m,true,&settings),(1,0.5));settings.preview_cutout=false;assert_eq!(alpha_profile(m,true,&settings),(0,0.));}
    #[test]fn material_mask_blend_and_texture_disabled(){let s=scene();let mut m=s.materials[0].clone();let mut settings=RenderSettings::default();m.alpha_cutoff=0.3;assert_eq!(alpha_profile(&m,true,&settings),(1,0.3));m.alpha_blend=true;assert_eq!(alpha_profile(&m,true,&settings),(2,0.3));m.alpha_cutoff=0.;m.alpha_blend=false;settings.textures=false;assert_eq!(alpha_profile(&m,true,&settings),(0,0.));}
    #[test]fn wall_between_player_and_camera_is_hidden(){
        let wall=[[-40.,0.,250.],[40.,160.,275.]];
        assert!(obscures_subject(wall,[0.,130.,600.],[0.,80.,0.]));
        assert!(!obscures_subject(wall,[0.,130.,200.],[0.,80.,0.]));
        assert!(!obscures_subject(wall,[300.,130.,600.],[300.,80.,0.]));
    }
    #[test]fn transformed_sort_center_without_scene_normalization(){let mut s=scene();s.meshes[0].world_matrix[12]=100.;s.meshes[0].world_matrix[14]=-40.;vector(mesh_center(&s.meshes[0]).unwrap(),[101.,0.,-39.]);}
    #[test]fn shader_sources_distinguish_alpha_and_derived_preview_normals(){assert!(FRAGMENT_BODY.contains("dFdx(vWorld)"));assert!(FRAGMENT_BODY.contains("base.a<uCutoff"));assert!(VERTEX_BODY.contains("vUV=aUV"));assert!(!VERTEX_BODY.contains("sin("));}
    #[test]fn target_size_accounts_color_and_depth(){assert_eq!(target_bytes(1920,1080).unwrap(),16_588_800);assert_eq!(target_bytes(3840,2160).unwrap(),66_355_200);}
    #[test]fn target_dimension_and_pixel_budget_reject_bad_resize(){assert!(target_bytes(0,480).is_err());assert!(target_bytes(-1,480).is_err());assert!(target_bytes(8193,1).is_err());assert!(target_bytes(8192,8192).is_err());assert!(target_bytes(i32::MAX,i32::MAX).is_err());}
    #[test]fn composite_is_image_copy_not_scene_or_camera(){assert!(COMPOSITE_VERTEX.contains("gl_VertexID"));assert!(!COMPOSITE_VERTEX.contains("uModel"));assert!(!COMPOSITE_VERTEX.contains("uVP"));assert!(COMPOSITE_FRAGMENT.contains("fragColor=texture(uScene,vUV)"));assert!(!COMPOSITE_FRAGMENT.contains("discard"));}
}
