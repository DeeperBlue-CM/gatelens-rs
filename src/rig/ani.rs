//! Exposed private implementation of the published animation-pose-v1 finite contract.
//! No full model loader, real palette association, stored weights, GPU or server claim.
pub const CLIENT_SHA256: &str = "8e50edfb83515fabfec50bfd9d17968e8635a39b4c3e796e311bbc5cd15e5878";
pub const CONTRACT_SHA256: &str =
    "3a5fa506c86ce8d7a180cd5cc43aef5009b31ff953a5a9064aa4104327e6da55";
pub const SOURCE_EXPOSURE: &str = "native_analysis_exposed";
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Bounds,
    Magic,
    DuplicateChunk,
    MissingAnimation,
    UnsupportedPrefix,
    BoneCount,
    PopUnderflow,
    Depth,
    MissingBone,
    ParentCycle,
    ParentOrder,
    ChannelShape,
    Singleton,
    DescendingTime,
    TimeWidth,
    TimeOverflow,
    NonFinite,
    ZeroQuaternion,
    UnsupportedControl,
    NonPositiveScale,
    ExtensionCount,
    MarkerRange,
    MissingPalette,
    PaletteIndex,
    GroupByte,
    PaletteProvenance,
    UnsupportedWeights,
    UnknownRetailMapping,
    InvalidClip,
    LoopPeriod,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}
#[derive(Clone, Debug)]
pub struct Cursor<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}
impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(Error::Bounds)?;
        let b = self.data.get(self.pos..end).ok_or(Error::Bounds)?;
        self.pos = end;
        Ok(b)
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
}
fn word(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        d.get(o..o + 4).ok_or(Error::Bounds)?.try_into().unwrap(),
    ))
}
fn finite(v: &[f32]) -> Result<()> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(Error::NonFinite)
    }
}
#[derive(Clone, Debug)]
pub struct Channel<const D: usize> {
    pub times: Vec<i32>,
    pub values: Vec<[f32; D]>,
}
impl<const D: usize> Default for Channel<D> {
    fn default() -> Self {
        Self {
            times: vec![],
            values: vec![],
        }
    }
}
impl<const D: usize> Channel<D> {
    pub fn validate(&self) -> Result<()> {
        let n = self.times.len();
        if n > 65535 || n != self.values.len() {
            return Err(Error::ChannelShape);
        }
        if n == 1 {
            return Err(Error::Singleton);
        }
        if self.times.windows(2).any(|w| w[0] > w[1]) {
            return Err(Error::DescendingTime);
        }
        if n > 0 && i64::from(self.times[n - 1]) - i64::from(self.times[0]) > i64::from(i32::MAX) {
            return Err(Error::TimeWidth);
        }
        for v in &self.values {
            finite(v)?;
        }
        Ok(())
    }
    pub fn selector(&self, query: i64) -> Result<Option<(usize, f32)>> {
        self.validate()?;
        let q = i32::try_from(query).map_err(|_| Error::TimeOverflow)?;
        let n = self.times.len();
        if n == 0 {
            return Ok(None);
        }
        if q <= self.times[0] {
            return Ok(Some((0, 0.)));
        }
        if q >= self.times[n - 1] {
            return Ok(Some((n - 2, 1.)));
        }
        let mut lo = 0;
        let mut hi = n - 1;
        while hi - lo > 1 {
            let m = (lo + hi) / 2;
            if self.times[m] <= q {
                lo = m;
            } else {
                hi = m;
            }
        }
        let numerator = (i64::from(q) - i64::from(self.times[lo])) as f32;
        let denominator = (i64::from(self.times[lo + 1]) - i64::from(self.times[lo])) as f32;
        if denominator <= 0. {
            return Err(Error::DescendingTime);
        }
        Ok(Some((lo, numerator / denominator)))
    }
    pub fn linear(&self, query: i64) -> Result<Option<[f32; D]>> {
        let Some((i, a)) = self.selector(query)? else {
            return Ok(None);
        };
        let v = std::array::from_fn(|k| {
            (f64::from(self.values[i][k])
                + (f64::from(self.values[i + 1][k]) - f64::from(self.values[i][k])) * f64::from(a))
                as f32
        });
        finite(&v)?;
        Ok(Some(v))
    }
}
impl Channel<4> {
    pub fn quaternion(&self, query: i64) -> Result<Option<[f32; 4]>> {
        let Some((i, a)) = self.selector(query)? else {
            return Ok(None);
        };
        for v in [&self.values[i], &self.values[i + 1]] {
            if v.iter().all(|x| *x == 0.) {
                return Err(Error::ZeroQuaternion);
            }
        }
        let left = self.values[i];
        let right = self.values[i + 1];
        let dot = (0..4)
            .map(|k| f64::from(left[k]) * f64::from(right[k]))
            .sum::<f64>() as f32;
        let sign = if dot < 0. { -1. } else { 1. };
        let wl = 1. - a;
        let wr = sign * a;
        let v: [f32; 4] = std::array::from_fn(|k| {
            (f64::from(wl) * f64::from(left[k]) + f64::from(wr) * f64::from(right[k])) as f32
        });
        let norm = v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() as f32;
        if !norm.is_finite() {
            return Err(Error::NonFinite);
        }
        if norm <= 0. {
            return Err(Error::ZeroQuaternion);
        }
        let factor = if !(0.9f32..=1.1f32).contains(&norm) {
            1.0f32 / ((f64::from(norm).sqrt()) as f32)
        } else {
            let r = 3.0f32 - norm;
            ((12. - f64::from(r) * f64::from(r) * f64::from(norm)) * 0.0625 * f64::from(r)) as f32
        };
        let out = std::array::from_fn(|k| (f64::from(v[k]) * f64::from(factor)) as f32);
        finite(&out)?;
        Ok(Some(out))
    }
}
pub fn read_channel<const D: usize>(c: &mut Cursor<'_>, n: usize) -> Result<Channel<D>> {
    if n > 65535 {
        return Err(Error::ChannelShape);
    }
    c.data
        .get(
            c.pos
                ..c.pos
                    .checked_add(n.checked_mul(4 + D * 4).ok_or(Error::Bounds)?)
                    .ok_or(Error::Bounds)?,
        )
        .ok_or(Error::Bounds)?;
    let mut times = Vec::with_capacity(n);
    for _ in 0..n {
        times.push(c.i32()?);
    }
    let mut values = Vec::with_capacity(n);
    for _ in 0..n {
        let mut v = [0.; D];
        for x in &mut v {
            *x = f32::from_bits(c.u32()?);
        }
        values.push(v);
    }
    let ch = Channel { times, values };
    ch.validate()?;
    Ok(ch)
}
#[derive(Clone, Debug)]
pub struct Bone {
    pub point: [f32; 3],
    pub control: u32,
    pub translation: Channel<3>,
    pub rotation: Channel<4>,
    pub scale: Channel<3>,
}
#[derive(Clone, Debug)]
pub struct Clip {
    pub raw: [u8; 23],
}
impl Clip {
    pub fn start(&self) -> i32 {
        i32::from_le_bytes(self.raw[5..9].try_into().unwrap())
    }
    pub fn end(&self) -> i32 {
        i32::from_le_bytes(self.raw[9..13].try_into().unwrap())
    }
    pub fn loop_offset(&self) -> i32 {
        i32::from_le_bytes(self.raw[15..19].try_into().unwrap())
    }
}
#[derive(Clone, Debug)]
pub struct Animation {
    pub bones: Vec<Bone>,
    pub markers: Vec<(i32, u8)>,
    pub clips: Vec<Clip>,
    pub extensions: Vec<Vec<u8>>,
    pub opaque_tail: Vec<u8>,
}
pub fn parents_from_pops(bones: &[Bone]) -> Result<Vec<Option<usize>>> {
    if bones.is_empty() || bones.len() > 4096 {
        return Err(Error::BoneCount);
    }
    let mut path = Vec::new();
    let mut out = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let pop = (b.control & 255) as usize;
        if pop > path.len() {
            return Err(Error::PopUnderflow);
        }
        path.truncate(path.len() - pop);
        out.push(path.last().copied());
        path.push(i);
        if path.len() >= 30 {
            return Err(Error::Depth);
        }
    }
    Ok(out)
}
/// Explicit caller parent graphs are policy-checked; native cycle diagnostics are unknown.
pub fn validate_parent_graph(parents: &[Option<usize>]) -> Result<()> {
    if parents.is_empty() || parents.len() > 4096 {
        return Err(Error::BoneCount);
    }
    if parents.iter().flatten().any(|p| *p >= parents.len()) {
        return Err(Error::MissingBone);
    }
    for (i, p) in parents.iter().enumerate() {
        if p.is_some_and(|p| p >= parents.len()) {
            return Err(Error::MissingBone);
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut k = Some(i);
        while let Some(j) = k {
            if !seen.insert(j) {
                return Err(Error::ParentCycle);
            }
            k = parents[j];
        }
    }
    let mut path = Vec::new();
    for (i, p) in parents.iter().enumerate() {
        let keep = match p {
            None => 0,
            Some(p) => path.iter().position(|v| v == p).ok_or(Error::ParentOrder)? + 1,
        };
        path.truncate(keep);
        path.push(i);
        if path.len() >= 30 {
            return Err(Error::Depth);
        }
    }
    Ok(())
}
pub fn parse_chunk4001(data: &[u8]) -> Result<Animation> {
    if data.len() > MAX_BYTES {
        return Err(Error::Bounds);
    }
    let mut c = Cursor::new(data);
    let h = c.take(88)?;
    if word(h, 0)? != 38 {
        return Err(Error::UnsupportedPrefix);
    }
    let n = word(h, 44)? as usize;
    if n == 0 || n > 4096 {
        return Err(Error::BoneCount);
    }
    let pre = (word(h, 20)? as usize)
        .checked_mul(16)
        .and_then(|a| {
            (word(h, 52).ok()? as usize)
                .checked_mul(24)
                .and_then(|b| a.checked_add(b))
        })
        .ok_or(Error::Bounds)?;
    c.take(pre)?;
    let records = c.take(n.checked_mul(16).ok_or(Error::Bounds)?)?;
    let mut bones = Vec::with_capacity(n);
    for row in records.chunks_exact(16) {
        let point = std::array::from_fn(|i| {
            f32::from_bits(u32::from_le_bytes(
                row[i * 4..i * 4 + 4].try_into().unwrap(),
            ))
        });
        finite(&point)?;
        let control = word(row, 12)?;
        let ns = [
            usize::from(c.u16()?),
            usize::from(c.u16()?),
            usize::from(c.u16()?),
        ];
        bones.push(Bone {
            point,
            control,
            translation: read_channel(&mut c, ns[0])?,
            rotation: read_channel(&mut c, ns[1])?,
            scale: read_channel(&mut c, ns[2])?,
        });
    }
    parents_from_pops(&bones)?;
    let nx = word(h, 56)? as usize;
    if nx > 4096 {
        return Err(Error::ExtensionCount);
    }
    let mut extensions = Vec::with_capacity(nx);
    for _ in 0..nx {
        let start = c.pos;
        let hdr = c.take(12)?;
        let size = (word(hdr, 4)? as usize)
            .checked_mul(4)
            .ok_or(Error::Bounds)?;
        c.take(size)?;
        extensions.push(data[start..c.pos].to_vec());
    }
    let nm = u16::from_le_bytes(h[60..62].try_into().unwrap()) as usize;
    let times = c.take(nm.checked_mul(4).ok_or(Error::Bounds)?)?;
    let codes = c.take(nm)?;
    let markers = times
        .chunks_exact(4)
        .zip(codes)
        .map(|(t, code)| (i32::from_le_bytes(t.try_into().unwrap()), *code))
        .collect();
    let nc = word(h, 24)? as usize;
    let raw_clips = c.take(nc.checked_mul(23).ok_or(Error::Bounds)?)?;
    let mut clips = Vec::with_capacity(nc);
    for raw in raw_clips.chunks_exact(23) {
        if raw[13] > raw[14] || usize::from(raw[14]) > nm {
            return Err(Error::MarkerRange);
        }
        clips.push(Clip {
            raw: raw.try_into().unwrap(),
        });
    }
    Ok(Animation {
        bones,
        markers,
        clips,
        extensions,
        opaque_tail: data[c.pos..].to_vec(),
    })
}
pub fn parse_ffna(data: &[u8]) -> Result<Animation> {
    if data.len() > MAX_BYTES {
        return Err(Error::Bounds);
    }
    if data.get(..5) != Some(b"ffna\x02") {
        return Err(Error::Magic);
    }
    let mut c = Cursor { data, pos: 5 };
    let mut ids = std::collections::BTreeSet::new();
    let mut found = None;
    while c.pos < data.len() {
        if ids.len() >= 10000 {
            return Err(Error::Bounds);
        }
        let id = c.u32()?;
        let n = c.u32()? as usize;
        if !ids.insert(id) {
            return Err(Error::DuplicateChunk);
        }
        let b = c.take(n)?;
        if id == 4001 {
            found = Some(b);
        }
    }
    parse_chunk4001(found.ok_or(Error::MissingAnimation)?)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Matrix {
    pub rows: [f32; 12],
    pub state_flags: u32,
}
impl Matrix {
    pub fn identity() -> Self {
        Self {
            rows: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            state_flags: 0,
        }
    }
    pub fn validate(&self) -> Result<()> {
        finite(&self.rows)
    }
    pub fn compose(&self, b: &Self) -> Result<Self> {
        self.validate()?;
        b.validate()?;
        let rows = std::array::from_fn(|i| {
            let r = i / 4;
            let c = i % 4;
            ((0..3)
                .map(|k| f64::from(self.rows[r * 4 + k]) * f64::from(b.rows[k * 4 + c]))
                .sum::<f64>()
                + if c == 3 {
                    f64::from(self.rows[r * 4 + 3])
                } else {
                    0.
                }) as f32
        });
        finite(&rows)?;
        Ok(Self {
            rows,
            state_flags: self.state_flags | b.state_flags,
        })
    }
    pub fn translation(p: [f32; 3]) -> Self {
        let mut m = Self::identity();
        for (i, x) in p.iter().enumerate() {
            m.rows[i * 4 + 3] = *x;
        }
        m
    }
    pub fn point(&self, p: [f32; 3]) -> Result<[f32; 3]> {
        self.action(p, true)
    }
    pub fn normal(&self, n: [f32; 3]) -> Result<[f32; 3]> {
        self.action(n, false)
    }
    fn action(&self, v: [f32; 3], translation: bool) -> Result<[f32; 3]> {
        self.validate()?;
        finite(&v)?;
        let out = std::array::from_fn(|r| {
            ((0..3)
                .map(|k| f64::from(self.rows[r * 4 + k]) * f64::from(v[k]))
                .sum::<f64>()
                + if translation {
                    f64::from(self.rows[r * 4 + 3])
                } else {
                    0.
                }) as f32
        });
        finite(&out)?;
        Ok(out)
    }
    pub fn project_export_basis(&self) -> Result<Self> {
        self.validate()?;
        let ids = [0, 2, 1];
        let signs = [1., -1., 1.];
        let rows = std::array::from_fn(|i| {
            let r = i / 4;
            let c = i % 4;
            if c == 3 {
                signs[r] * self.rows[ids[r] * 4 + 3]
            } else {
                signs[r] * self.rows[ids[r] * 4 + ids[c]] * signs[c]
            }
        });
        Ok(Self {
            rows,
            state_flags: self.state_flags,
        })
    }
}
pub fn export_vector(v: [f32; 3]) -> Result<[f32; 3]> {
    finite(&v)?;
    Ok([v[0], -v[2], v[1]])
}
fn rotation(q: [f32; 4], p: [f32; 3]) -> Result<Matrix> {
    finite(&q)?;
    finite(&p)?;
    let [x, y, z, w] = q.map(f64::from);
    let xx = f64::from((x * 2.) as f32);
    let yy = f64::from((y * 2.) as f32);
    let zz = f64::from((z * 2.) as f32);
    let rows = [
        (1. - (yy * y + zz * z)) as f32,
        (x * yy + w * zz) as f32,
        (x * zz - w * yy) as f32,
        p[0],
        (x * yy - w * zz) as f32,
        (1. - (zz * z + xx * x)) as f32,
        (y * zz + w * xx) as f32,
        p[1],
        (x * zz + w * yy) as f32,
        (y * zz - xx * w) as f32,
        (1. - (yy * y + xx * x)) as f32,
        p[2],
    ];
    finite(&rows)?;
    Ok(Matrix {
        rows,
        state_flags: 1,
    })
}
#[derive(Clone, Debug)]
pub struct BonePose {
    pub record_index: usize,
    pub parent: Option<usize>,
    pub logical_publication_index: Option<usize>,
    pub matrix: Matrix,
}
#[derive(Clone, Copy)]
pub struct LocalPose {
    translation: [f32; 3],
    rotation: Option<[f32; 4]>,
    scale: Option<[f32; 3]>,
}

pub fn sample_locals(animation: &Animation, query: i64) -> Result<Vec<LocalPose>> {
    i32::try_from(query).map_err(|_| Error::TimeOverflow)?;
    animation.bones.iter().map(|b| Ok(LocalPose {
        translation: b.translation.linear(query)?.unwrap_or([0.; 3]),
        rotation: b.rotation.quaternion(query)?,
        scale: b.scale.linear(query)?,
    })).collect()
}

impl LocalPose {
    pub fn toward(self, other: Self, w: f32) -> Self {
        if w <= 0. {return self;}
        if w >= 1. {return other;}
        let mix = |a:f32,b:f32| a + (b-a)*w;
        let a = self.rotation.unwrap_or([0.,0.,0.,1.]);
        let mut b = other.rotation.unwrap_or([0.,0.,0.,1.]);
        if a.iter().zip(b).map(|(x,y)| x*y).sum::<f32>() < 0. {b=b.map(|v| -v);}
        let q: [f32;4] = std::array::from_fn(|i| mix(a[i],b[i]));
        let length = q.iter().map(|x| x*x).sum::<f32>().sqrt();
        let sa=self.scale.unwrap_or([1.;3]);
        let sb=other.scale.unwrap_or([1.;3]);
        Self {
            translation: std::array::from_fn(|i| mix(self.translation[i],other.translation[i])),
            rotation: Some(q.map(|v| v/length)),
            scale: if self.scale.is_some() || other.scale.is_some() {
                Some(std::array::from_fn(|i| mix(sa[i],sb[i])))
            } else {None},
        }
    }
}

pub fn evaluate_seeded_pose(animation: &Animation, query: i64) -> Result<Vec<BonePose>> {
    compose_locals(animation, &sample_locals(animation,query)?)
}

pub fn compose_locals(animation: &Animation, locals: &[LocalPose]) -> Result<Vec<BonePose>> {
    if locals.len() != animation.bones.len() {return Err(Error::MissingPalette);}
    let parents = parents_from_pops(&animation.bones)?;
    let mut poses: Vec<BonePose> = Vec::with_capacity(animation.bones.len());
    let mut logical = 0;
    for (i, b) in animation.bones.iter().enumerate() {
        finite(&b.point)?;
        if b.control & !0x100000ff != 0 {
            return Err(Error::UnsupportedControl);
        }
          let t = locals[i].translation;
        let p = std::array::from_fn(|j| b.point[j] + t[j]);
        let parent = parents[i]
            .map(|p| poses[p].matrix.clone())
            .unwrap_or_else(Matrix::identity);
          let q = locals[i].rotation;
        let mut m = parent.compose(&if let Some(q) = q {
            rotation(q, p)?
        } else {
            Matrix::translation(p)
        })?;
          if let Some(s) = locals[i].scale {
            if s.iter().any(|x| *x <= 0.) {
                return Err(Error::NonPositiveScale);
            }
            let mut scale = Matrix::identity();
            for j in 0..3 {
                scale.rows[j * 5] = s[j];
            }
            let a = s[0] - s[1];
            let z = s[1] - s[2];
            let dist =
                ((f64::from(a) * f64::from(a)) as f32) + ((f64::from(z) * f64::from(z)) as f32);
            scale.state_flags = if f64::from(dist) >= f64::from_bits(0x3f1a36e2e0000000) {
                6
            } else {
                2
            };
            m = m.compose(&scale)?;
        }
        m = m.compose(&Matrix::translation(b.point.map(|v| 0. - v)))?;
        let pub_index = if b.control & 0x10000000 == 0 {
            let n = logical;
            logical += 1;
            Some(n)
        } else {
            None
        };
        poses.push(BonePose {
            record_index: i,
            parent: parents[i],
            logical_publication_index: pub_index,
            matrix: m,
        });
    }
    Ok(poses)
}
#[derive(Clone, Debug)]
pub struct ExplicitCpuPalette {
    matrices: Vec<Matrix>,
    pub provenance: String,
}
impl ExplicitCpuPalette {
    pub fn synthetic(matrices: Vec<Matrix>, provenance: &str) -> Result<Self> {
        if matrices.is_empty() {
            return Err(Error::MissingPalette);
        }
        if matrices.len() > 256 {
            return Err(Error::PaletteIndex);
        }
        if provenance.trim().is_empty() {
            return Err(Error::PaletteProvenance);
        }
        for m in &matrices {
            m.validate()?;
        }
        Ok(Self {
            matrices,
            provenance: provenance.into(),
        })
    }
    pub fn infer_from_retail_bones(_: &[BonePose]) -> Result<Self> {
        Err(Error::UnknownRetailMapping)
    }
}
#[derive(Clone, Debug)]
pub struct Influence {
    pub matrix_index: u32,
    pub coefficient: f32,
}
pub fn rigid_cpu(
    position: [f32; 3],
    normal: Option<[f32; 3]>,
    group: u32,
    palette: Option<&ExplicitCpuPalette>,
    influences: Option<&[Influence]>,
) -> Result<([f32; 3], Option<[f32; 3]>)> {
    if group > 255 {
        return Err(Error::GroupByte);
    }
    let palette = palette.ok_or(Error::MissingPalette)?;
    let m = palette
        .matrices
        .get(group as usize)
        .ok_or(Error::PaletteIndex)?;
    if let Some(weights) = influences {
        if weights.len() != 1 || weights[0].matrix_index != group || weights[0].coefficient != 1. {
            return Err(Error::UnsupportedWeights);
        }
    }
    let p = m.point(position)?;
    let n = normal.map(|n| m.normal(n)).transpose()?;
    Ok((p, n))
}
pub fn converted_marker_time(t: i32) -> f32 {
    (f64::from(t as f32) * f64::from_bits(0x3ee4f8b580000000)) as f32
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchRange {
    pub relative: bool,
    pub begin: i32,
    pub end: i32,
}
pub fn step_clip(
    current: i32,
    delta: i32,
    start: i32,
    end: i32,
    offset: i32,
    flags: u32,
) -> Result<(i32, bool, Vec<DispatchRange>)> {
    if flags & !12 != 0 {
        return Err(Error::InvalidClip);
    }
    if start > end {
        return Err(Error::InvalidClip);
    }
    if flags & 8 != 0 {
        return Ok((current, start != end, vec![]));
    }
    let next = current.checked_add(delta).ok_or(Error::TimeOverflow)?;
    let mut calls = Vec::new();
    let rel = |a: i32, b: i32| -> Result<DispatchRange> {
        Ok(DispatchRange {
            relative: true,
            begin: a.checked_sub(start).ok_or(Error::TimeOverflow)?,
            end: b.checked_sub(start).ok_or(Error::TimeOverflow)?,
        })
    };
    if start <= next && next < end {
        calls.push(rel(current, next)?);
        calls.push(DispatchRange {
            relative: false,
            begin: current,
            end: next,
        });
        return Ok((next, true, calls));
    }
    if start == end {
        return Ok((next, false, calls));
    }
    if flags & 4 != 0 {
        if current < end {
            calls.push(rel(current, end)?);
            calls.push(DispatchRange {
                relative: false,
                begin: current,
                end,
            });
        }
        return Ok((end, current < end, calls));
    }
    let loop_start = start.checked_add(offset).ok_or(Error::TimeOverflow)?;
    let period = end.checked_sub(loop_start).ok_or(Error::TimeOverflow)?;
    if period <= 0 {
        return Err(Error::LoopPeriod);
    }
    let after = if next > end {
        next.checked_sub(loop_start).ok_or(Error::TimeOverflow)? % period + loop_start
    } else if next < loop_start {
        end - (end.checked_sub(next).ok_or(Error::TimeOverflow)? % period)
    } else {
        next
    };
    calls.push(rel(current, end)?);
    calls.push(DispatchRange {
        relative: true,
        begin: offset,
        end: after.checked_sub(start).ok_or(Error::TimeOverflow)?,
    });
    calls.push(DispatchRange {
        relative: false,
        begin: current,
        end,
    });
    calls.push(DispatchRange {
        relative: false,
        begin: loop_start,
        end: after,
    });
    Ok((after, true, calls))
}
