use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::PathBuf};

/// Private data can live outside the checkout and the build directory.
pub fn root() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("GATELENS_DATA") {
        return Ok(PathBuf::from(dir));
    }
    std::env::current_exe().map_err(|e| e.to_string())?
        .parent().map(|dir| dir.to_owned()).ok_or_else(|| "Missing executable directory".into())
}

pub fn art(name: &str) -> Result<Vec<u8>, String> {
    let (size, digest): (u64, &str) = match name {
        "43045.bin" => (10827, "69ad6e52580974a38f7d2ffc6eb500c461ab974168f477d63c996008f3f59213"),
        "112483.bin" => (117030, "8e2cf2fb3f423df43c0088aeedb5610f292f218ba9d98623b86c2e862502a6f7"),
        "112545.bin" => (53684, "53dea29acd451bfccebc12fabc9559388c8361baf3b08b1a32b73af5870b8c85"),
        "9097.bin" => (3171, "2a22dadc5e42689ad1a275cd5c5e4b0f6e0f03045790c27c5f9b30e80f64b15a"),
        "82023.bin" => (401395, "0502b97bf32d2f5a730787037928128d02ca5219a3d34113f6c06ad97330a7ec"),
        "82021.png" => (400559, "db94f6d79adda96d3c0baf2d17b696c85f53f3ccaa150a9a97197b70b2524ff5"),
        "31186.png" => (7497, "07c0d730b3511525ad086d7fdb8513f548e6fb25a098f60a302be4ad7b7f08c5"),
        "8957.png" => (471, "95d06ee30ba1c684cda20ecd6de6a2d881e70d9a74d931e7393360fc417496df"),
        "9077.png" => (654, "b2738a5b20740dd116a1891e33bae2ee97a5d002736321edda3d8dc7363b5481"),
        _ => return Err(format!("Unknown art resource {name}")),
    };
    let path = root()?.join("art").join(name);
    let mut bytes = Vec::new();
    File::open(&path).and_then(|file| file.take(size + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 != size || format!("{:x}", Sha256::digest(&bytes)) != digest {
        return Err(format!("Unexpected resource contents: {}", path.display()));
    }
    Ok(bytes)
}
