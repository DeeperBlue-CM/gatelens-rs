use super::{ani, read, require, sha256, word, Result, SCALE};
use crate::{
    data::{Image, Material, Mesh, Scene, Vertex},
    ground::IDENTITY,
};
use serde_json::{json, Value};
use std::path::Path;

pub(super) struct Profile {
    pub key: u32,
    pub attachment: u32,
    pub slot: u32,
    pub bone: usize,
    composite_slot: u32,
    name: &'static str,
    mft: u32,
    model_sha: &'static str,
    vertex_start: usize,
    vertices: usize,
    indices: usize,
    texture_chunk: usize,
    texture_key: u32,
    texture_mft: u32,
    texture_sha: &'static str,
    texture_height: u32,
}

// CpsBase 0082f570 selects table slot 1 for sword (0x1b) and 3 for
// shield (0x18). Table 00a9c818 maps those slots to the actor's aux IDs.
pub(super) const LOADOUT: [Profile; 2] = [
    Profile {
        key: 9451,
        attachment: 0x5f19_ea9b,
        slot: 3,
        bone: 69,
        composite_slot: 1,
        name: "Épée",
        mft: 83957,
        model_sha: "371048a7fa8e0e5e867e67e111b7d6ce3afd563a0cc0f0e0247a70252afbb983",
        vertex_start: 2687,
        vertices: 169,
        indices: 483,
        texture_chunk: 8111,
        texture_key: 14307,
        texture_mft: 15839,
        texture_sha: "3edbd624ec294a150476dbd635a782ba951a16f2a118bccc557df5281279afeb",
        texture_height: 64,
    },
    Profile {
        key: 9528,
        attachment: 0x002a_e38f,
        slot: 2,
        bone: 46,
        composite_slot: 3,
        name: "Bouclier",
        mft: 14770,
        model_sha: "3a7a04184a36b64d6bd3de3ecde1297c6cd3a7b17d23c5d37b4f1310ac4b4fda",
        vertex_start: 545,
        vertices: 66,
        indices: 192,
        texture_chunk: 2673,
        texture_key: 14369,
        texture_mft: 15738,
        texture_sha: "198c980da3e585ef464ff7f57d48b3825c257d3e03fbf5c61d64a1b5a9f29b19",
        texture_height: 256,
    },
];

pub(super) struct Weapon {
    profile: &'static Profile,
    record: usize,
    pivot: [f32; 3],
    vertices: Vec<Vertex>,
}

pub(super) struct Surface {
    image: Image,
    indices: Vec<u32>,
}

impl Weapon {
    pub(super) fn load(
        profile: &'static Profile,
        record: usize,
        pivot: [f32; 3],
        models: &Path,
        textures: &Path,
    ) -> Result<(Self, Surface)> {
        let model = read(&models.join(format!("{}.bin", profile.key)), 32 * 1024)?;
        require(
            sha256(&model) == profile.model_sha,
            "empreinte du modèle de l’arme différente",
        )?;
        let offset = profile.texture_chunk;
        require(
            word(&model, offset - 8)? == 4005 && word(&model, offset)? == 3,
            "liste de textures de l’arme différente",
        )?;
        // The second six-byte filename is the UV-mapped diffuse texture.
        let diffuse = word(&model, offset + 4 + 6)?;
        let (low, high) = (diffuse & 0xffff, diffuse >> 16);
        require(
            low + high * 0xff00 == profile.texture_key + 0xff00ff,
            "référence diffuse FFNA différente",
        )?;
        let png = read(
            &textures.join(format!("{}.png", profile.texture_key)),
            512 * 1024,
        )?;
        require(
            sha256(&png) == profile.texture_sha,
            "empreinte de la texture diffuse de l’arme différente",
        )?;
        let mut image =
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.into_rgba8();
        require(
            image.dimensions() == (256, profile.texture_height),
            "dimensions de la texture de l’arme différentes",
        )?;
        // The geometry is solid. Keep the original diffuse RGB and use opaque alpha.
        for pixel in image.pixels_mut() {
            pixel.0[3] = 255;
        }

        const INDEX_START: usize = 161;
        const STRIDE: usize = 32;
        require(
            word(&model, 129)? as usize == profile.indices
                && word(&model, 141)? as usize == profile.vertices
                && word(&model, 145)? == 21,
            "format de géométrie du modèle différent",
        )?;
        let indices = model[INDEX_START..INDEX_START + profile.indices * 2]
            .chunks_exact(2)
            .map(|bytes| u32::from(u16::from_le_bytes([bytes[0], bytes[1]])))
            .collect::<Vec<_>>();
        require(
            indices
                .iter()
                .all(|&index| (index as usize) < profile.vertices),
            "indice de l’arme hors limites",
        )?;
        let vertices = (0..profile.vertices)
            .map(|index| {
                let start = profile.vertex_start + index * STRIDE;
                let float = |offset| word(&model, start + offset).map(f32::from_bits);
                let vertex = Vertex {
                    position: [float(0)?, float(4)?, float(8)?],
                    normal: [float(12)?, float(16)?, float(20)?],
                    uv: [float(24)?, float(28)?],
                };
                require(
                    vertex
                        .position
                        .iter()
                        .chain(&vertex.normal)
                        .chain(&vertex.uv)
                        .all(|value| value.is_finite()),
                    "sommet d’arme non fini",
                )?;
                Ok(vertex)
            })
            .collect::<Result<Vec<_>>>()?;
        let surface = Surface {
            image: Image {
                name: format!("GW1 / {} / {}", profile.name, profile.texture_key),
                width: 256,
                height: profile.texture_height,
                rgba: image.into_raw(),
            },
            indices,
        };
        Ok((
            Self {
                profile,
                record,
                pivot,
                vertices,
            },
            surface,
        ))
    }

    pub(super) fn append(&self, scene: &mut Scene, surface: Surface, vertices: Vec<Vertex>) {
        let name = format!("15018 / {} / {}", self.profile.name, self.profile.key);
        let image = scene.images.len();
        let material = scene.materials.len();
        scene.images.push(surface.image);
        scene.materials.push(Material {
            name: name.clone(),
            base_color: [1.; 4],
            image: Some(image),
            alpha_cutoff: 0.,
            alpha_blend: false,
            double_sided: true,
        });
        scene.meshes.push(Mesh {
            name,
            vertices,
            indices: surface.indices,
            world_matrix: IDENTITY,
            material,
        });
    }

    pub(super) fn frame(&self, matrices: &[ani::BonePose]) -> Result<Vec<Vertex>> {
        let socket = self.socket(matrices)?;
        self.vertices
            .iter()
            .map(|vertex| {
                Ok(Vertex {
                    position: ani::export_vector(socket.point(vertex.position)?)?
                        .map(|value| value * SCALE),
                    normal: ani::export_vector(socket.normal(vertex.normal)?)?,
                    uv: vertex.uv,
                })
            })
            .collect()
    }

    fn socket(&self, matrices: &[ani::BonePose]) -> Result<ani::Matrix> {
        // The evaluator returns a skin matrix about the bind pivot. Attach
        // equipment modeled around its own origin at that animated pivot.
        Ok(matrices[self.record]
            .matrix
            .compose(&ani::Matrix::translation(self.pivot))?)
    }

    pub(super) fn socket_origin(&self, matrices: &[ani::BonePose]) -> Result<[f32; 3]> {
        Ok(ani::export_vector(self.socket(matrices)?.point([0.; 3])?)?.map(|value| value * SCALE))
    }

    pub(super) fn report(&self) -> Value {
        json!({
            "nom": self.profile.name,
            "ressource": self.profile.key,
            "mft": self.profile.mft,
            "sha256_ffna": self.profile.model_sha,
            "sommets": self.profile.vertices,
            "triangles": self.profile.indices / 3,
            "texture_diffuse": self.profile.texture_key,
            "mft_texture": self.profile.texture_mft,
            "sha256_png": self.profile.texture_sha,
            "attache": format!("{:08x}", self.profile.attachment),
            "slot_composite": self.profile.composite_slot,
            "slot_ffna": self.profile.slot,
            "os_source": self.profile.bone,
            "os_compact": self.record,
            "pivot_source": self.pivot,
        })
    }
}
