//! Serialized extracted scene data. No synthetic geometry or live GW inputs.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}
#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub world_matrix: [f32; 16],
    pub material: usize,
}
#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub image: Option<usize>,
    pub alpha_cutoff: f32,
    pub alpha_blend: bool,
    pub double_sided: bool,
}
#[derive(Clone, Debug)]
pub struct Image {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}
#[derive(Clone, Debug)]
pub struct Scene {
    pub map_mft: u32,
    pub source_sha256: String,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub images: Vec<Image>,
    pub bounds: Bounds,
    pub notes: Vec<String>,
}

// Camera and GL settings are owned by renderer.rs; coordinates stay in GLB units.
