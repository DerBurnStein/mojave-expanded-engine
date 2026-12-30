//! Surface detail [design]: a fine picture by kind of surface (stone, concrete, brick, wood,
//! metal, asphalt), shared by every shape of that kind and drawn over the shape's own
//! pictures close to the camera. The shape's own picture may cover several metres, so an arm's
//! length away it has no grain left; the shared one covers about half a metre to a metre and
//! has.
//!
//! **Off unless the run asks for it** ([`start`], before the app is built): then no file is
//! read, no material carries a kind, no pipeline has the shader definition
//! ([`SURFACE_DETAIL_DEF`]) and no view layout has the bindings.
//!
//! **Files**, all under `textures\pbr\detail\` of the game's data or a mod:
//! - `layers.txt`: a line for each picture, its fields parted by tabs: the kinds it serves
//!   (parted by commas), its file, its true size in metres, then any of `turn=` (degrees),
//!   `colour=`, `normal=` and `smooth=` (strengths, 0 to 2, 1 unless given).
//! - the pictures: DDS, square or not, all of one size and one format (BC7, or uncompressed),
//!   stored linear, at most [`MAX_LAYERS`]. Red is the brightness, green the normal's y (down
//!   the picture, as in the game's normal maps), blue the smoothness, alpha the normal's x;
//!   128 changes nothing in each. The mean of every channel is to be 128: the layer then adds
//!   grain and moves neither the surface's mean colour nor its mean roughness.
//! - `classes.txt`: a line for each surface, its fields parted by tabs: the diffuse texture's
//!   path first, its kind last (fields between are not read). The kind is a name, and after it
//!   may follow, parted by `;`, rectangles of the picture with another kind:
//!   `plaster; wood 0 0.5 0.5 1` (left, top, right, bottom, as shares of the picture). A
//!   rectangle further on lies over those before it. `wood@90` turns the shared picture by a
//!   quarter, for a surface whose fibres run across its picture. A kind no layer serves
//!   (`glass`) leaves the surface as it is.
//!
//! **Size.** The shared picture is laid out in metres: the shape's texture coordinates times
//! the size its own picture has on it ([`crate::picture_size`]) times the scale it is placed
//! at. So the grain is as coarse on a boulder as on a pebble.
//!
//! **Not on** unlit, refracting or blended shapes, skin, hair, eyes, skinned shapes, windows
//! with an environment map, object LOD and particles ([`takes_detail`]), nor on the
//! first-person arms and the Pip-Boy's screen ([`crate::nif_material::NifSurface::detail_drawn`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::render_resource::{
    BufferInitDescriptor, BufferUsages, Extent3d, FilterMode, MipmapFilterMode, AddressMode, Sampler, SamplerDescriptor, ShaderType, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
    TextureView, TextureViewDimension, WgpuFeatures,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{RenderApp, RenderStartup};
use fnv_dds::{to_rgba8, Dds, Format};

use crate::picture_size::{PictureSize, UNITS_PER_METRE};

/// `surface_detail.wesl`, loaded by [`crate::nif_material::NifMaterialPlugin`].
pub const DETAIL_SHADER: Handle<Shader> = uuid_handle!("9b0f6f0e-6f0c-4d8b-8a35-6f2f3d6f7c21");

/// The main-pass fragment definition of a shape with a shared picture.
pub const SURFACE_DETAIL_DEF: &str = "NVF_SURFACE_DETAIL";

pub const FOLDER: &str = "textures\\pbr\\detail\\";

/// The most shared pictures (`surface_detail.wesl` `LAYERS`): their number and "none" share
/// four bits.
pub const MAX_LAYERS: usize = 15;

/// The most rectangles of another kind on one picture.
pub const MAX_REGIONS: usize = 4;

/// Steps across a picture in which a rectangle is stored.
const REGION_STEPS: f32 = 64.0;

/// Camera distances in metres between which the layer fades out. Beyond the second it is not
/// read at all.
pub const FADE_METRES: [f32; 2] = [6.0, 12.0];

/// True sizes in metres that are taken for a shared picture.
const LAYER_METRES: std::ops::RangeInclusive<f32> = 0.05..=10.0;

/// One shared picture as `layers.txt` describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub kinds: Vec<String>,
    pub file: String,
    pub metres: f32,
    /// Degrees by which it is turned on every surface, so that its repeats do not line up
    /// with the surface's own picture.
    pub turn: f32,
    pub colour: f32,
    pub normal: f32,
    pub smoothness: f32,
}

/// The kind of a surface or of a rectangle on it: the layer's number from 1, 0 for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Kind {
    layer: u8,
    /// Turned by a quarter (`wood@90`).
    quarter: bool,
}

/// What a line of `classes.txt` says of a surface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceKinds {
    whole: Kind,
    /// Left, top, right, bottom as shares of the picture; a later one lies over earlier ones.
    regions: Vec<(Kind, [f32; 4])>,
}

/// The shared picture on one shape, as its material carries it
/// ([`crate::nif_material::NifSurface::detail`]).
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
pub struct SurfaceDetail {
    /// Game units the shape's own picture covers across and down, in the shape's own units.
    size: Vec2,
    /// Four bits each: the layer (from 1, 0 none) of the whole surface, then of the rectangles.
    layers: u32,
    /// One bit each, in the same order: turned by a quarter.
    quarters: u32,
    /// Six bits each: left, top, last column, last row, in [`REGION_STEPS`]; negative: none.
    regions: [i32; MAX_REGIONS],
}

impl SurfaceDetail {
    fn new(size: PictureSize, kinds: &SurfaceKinds) -> Option<Self> {
        let mut detail = SurfaceDetail { size: Vec2::new(size.across, size.down), layers: u32::from(kinds.whole.layer), quarters: u32::from(kinds.whole.quarter), regions: [-1; MAX_REGIONS] };
        for (i, (kind, rect)) in kinds.regions.iter().take(MAX_REGIONS).enumerate() {
            detail.regions[i] = pack_region(*rect).unwrap_or(-1);
            detail.layers |= u32::from(kind.layer) << (4 * (i + 1));
            detail.quarters |= u32::from(kind.quarter) << (i + 1);
        }
        (detail.layers != 0).then_some(detail)
    }

    /// The numbers as the surface uniform carries them (`surface_detail.wesl` reads them back).
    /// Whole numbers below 2^24, which a 32-bit float holds exactly.
    pub fn lanes(&self) -> (Vec4, Vec4) {
        let region = |i: usize| self.regions[i] as f32;
        (Vec4::new(self.size.x, self.size.y, self.layers as f32, self.quarters as f32), Vec4::new(region(0), region(1), region(2), region(3)))
    }
}

/// A rectangle in whole steps; `None` for one that covers none.
fn pack_region([left, top, right, bottom]: [f32; 4]) -> Option<i32> {
    let step = |share: f32| (share.clamp(0.0, 1.0) * REGION_STEPS).round() as i32;
    let (left, top, right, bottom) = (step(left), step(top), step(right), step(bottom));
    (left < right && top < bottom).then_some(left | (top << 6) | ((right - 1) << 12) | ((bottom - 1) << 18))
}

/// What decides whether a shape may take the layer, from its model and its final alpha mode.
#[derive(Clone, Copy, Debug)]
pub struct ShapeFacts {
    pub unlit: bool,
    pub refracts: bool,
    pub hair: bool,
    pub skin: bool,
    pub eye: bool,
    pub skinned: bool,
    /// The window flag with an environment map: glass.
    pub window: bool,
    /// Object LOD and particles.
    pub no_authored: bool,
    pub alpha_mode: AlphaMode,
}

/// Whether a shape may take the layer at all (module notes).
pub fn takes_detail(f: &ShapeFacts) -> bool {
    let solid = matches!(f.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage);
    solid && !(f.unlit || f.refracts || f.hair || f.skin || f.eye || f.skinned || f.window || f.no_authored)
}

/// The run's shared pictures and the surfaces that take them.
#[derive(Debug, Default)]
pub struct DetailTable {
    pub layers: Vec<Layer>,
    surfaces: HashMap<String, SurfaceKinds>,
    pictures: Pictures,
}

impl DetailTable {
    /// The layer for a shape whose diffuse texture resolved to `key`, on `mesh`; `None` for a
    /// surface without a kind, or without a size.
    pub fn for_surface(&self, key: &str, mesh: &Mesh) -> Option<SurfaceDetail> {
        let kinds = self.surfaces.get(&fold(key))?;
        SurfaceDetail::new(crate::picture_size::picture_size(mesh)?, kinds)
    }

    /// The number of the shared picture (from 1, 0 none) for the whole of the surface whose
    /// diffuse texture resolved to `key`: for the ground, whose textures lie side by side in one
    /// material (nvforever terrain.rs), and whose rectangles are not looked at.
    pub fn kind_of(&self, key: &str) -> u32 {
        self.surfaces.get(&fold(key)).map_or(0, |kinds| u32::from(kinds.whole.layer))
    }

    /// Read the three kinds of files through `read`. The notes say what was left out and why;
    /// an error means there is nothing to draw.
    pub fn read(read: impl Fn(&str) -> Option<Vec<u8>>) -> Result<(Self, Vec<String>), String> {
        let text = |name: &str| read(&format!("{FOLDER}{name}")).map(|b| String::from_utf8_lossy(&b).into_owned()).ok_or_else(|| format!("no {FOLDER}{name}"));
        let mut notes = Vec::new();
        let layers = parse_layers(&text("layers.txt")?, &mut notes);
        if layers.is_empty() {
            return Err(format!("{FOLDER}layers.txt names no picture ({})", notes.join("; ")));
        }
        let surfaces = parse_surfaces(&text("classes.txt")?, &layers, &mut notes);
        let mut files = Vec::with_capacity(layers.len());
        for layer in &layers {
            files.push(read(&format!("{FOLDER}{}", layer.file)).ok_or_else(|| format!("no {FOLDER}{}", layer.file))?);
        }
        let named: Vec<(&str, &[u8])> = layers.iter().map(|l| l.file.as_str()).zip(files.iter().map(Vec::as_slice)).collect();
        let pictures = Pictures::from_files(&named, &mut |name, rgba| note_mean(name, rgba, &mut notes))?;
        Ok((Self { layers, surfaces, pictures }, notes))
    }

    /// Surfaces that have a kind some layer serves.
    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    fn uniform(&self) -> DetailUniform {
        let mut out = DetailUniform { fade: Vec4::new(FADE_METRES[0] * UNITS_PER_METRE, FADE_METRES[1] * UNITS_PER_METRE, 0.0, 0.0), ..default() };
        for (slot, layer) in out.layers.iter_mut().zip(&self.layers) {
            let (sin, cos) = layer.turn.to_radians().sin_cos();
            *slot = LayerUniform { strength: Vec4::new(1.0 / (layer.metres * UNITS_PER_METRE), layer.colour, layer.normal, layer.smoothness), turn: Vec4::new(cos, sin, 0.0, 0.0) };
        }
        out
    }
}

/// Texture keys as they are compared: lower case, backslashes.
pub(crate) fn fold(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace('/', "\\")
}

/// The lines of a list with their numbers: neither empty ones nor comments (`#`).
pub(crate) fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_start_matches('\u{feff}').trim())).filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
}

fn parse_layers(text: &str, notes: &mut Vec<String>) -> Vec<Layer> {
    let mut out: Vec<Layer> = Vec::new();
    for (number, line) in lines(text) {
        match parse_layer(line) {
            Ok(_) if out.len() == MAX_LAYERS => notes.push(format!("layers.txt line {number}: more than {MAX_LAYERS} pictures")),
            Ok(layer) => out.push(layer),
            Err(why) => notes.push(format!("layers.txt line {number}: {why}")),
        }
    }
    out
}

fn parse_layer(line: &str) -> Result<Layer, String> {
    let mut fields = line.split('\t').map(str::trim).filter(|f| !f.is_empty());
    let kinds: Vec<String> = fields.next().unwrap_or("").split(',').map(|k| k.trim().to_ascii_lowercase()).filter(|k| !k.is_empty()).collect();
    let file = fields.next().ok_or("no file")?.to_string();
    let metres: f32 = fields.next().and_then(|m| m.parse().ok()).filter(|m| LAYER_METRES.contains(m)).ok_or("no true size in metres")?;
    if kinds.is_empty() {
        return Err("no kind".into());
    }
    let mut layer = Layer { kinds, file, metres, turn: 0.0, colour: 1.0, normal: 1.0, smoothness: 1.0 };
    for field in fields {
        let (name, value) = field.split_once('=').ok_or_else(|| format!("`{field}` is no name=value"))?;
        let value: f32 = value.trim().parse().ok().filter(|v: &f32| v.is_finite()).ok_or_else(|| format!("`{field}` has no number"))?;
        match name.trim() {
            "turn" => layer.turn = value,
            "colour" => layer.colour = value.clamp(0.0, 2.0),
            "normal" => layer.normal = value.clamp(0.0, 2.0),
            "smooth" => layer.smoothness = value.clamp(0.0, 2.0),
            other => return Err(format!("`{other}` is not known")),
        }
    }
    Ok(layer)
}

fn parse_surfaces(text: &str, layers: &[Layer], notes: &mut Vec<String>) -> HashMap<String, SurfaceKinds> {
    let mut out = HashMap::new();
    let mut unserved: Vec<String> = Vec::new();
    for (number, line) in lines(text) {
        let Some((path, spec)) = line.split_once('\t').map(|(path, rest)| (path, rest.rsplit('\t').next().unwrap_or(rest))) else {
            notes.push(format!("classes.txt line {number}: no kind"));
            continue;
        };
        match parse_kinds(spec, layers, &mut unserved) {
            Ok((kinds, dropped)) => {
                if dropped > 0 {
                    notes.push(format!("classes.txt line {number}: {dropped} rectangle(s) over {MAX_REGIONS}, the smallest left out"));
                }
                if kinds.whole.layer != 0 || kinds.regions.iter().any(|(k, _)| k.layer != 0) {
                    out.insert(fold(path), kinds);
                }
            }
            Err(why) => notes.push(format!("classes.txt line {number}: {why}")),
        }
    }
    if !unserved.is_empty() {
        notes.push(format!("no picture for: {}", unserved.join(", ")));
    }
    out
}

fn parse_kinds(spec: &str, layers: &[Layer], unserved: &mut Vec<String>) -> Result<(SurfaceKinds, usize), String> {
    let mut kind = |name: &str| -> Result<Kind, String> {
        let (name, turn) = name.split_once('@').unwrap_or((name, "0"));
        let quarter = match turn {
            "0" => false,
            "90" => true,
            other => return Err(format!("a turn of `{other}` (0 or 90)")),
        };
        let name = name.to_ascii_lowercase();
        let layer = layers.iter().position(|l| l.kinds.contains(&name)).map_or(0, |i| i as u8 + 1);
        if layer == 0 && !unserved.contains(&name) {
            unserved.push(name);
        }
        Ok(Kind { layer, quarter })
    };
    let mut parts = spec.split(';').map(str::trim).filter(|p| !p.is_empty());
    let whole = kind(parts.next().ok_or("no kind")?)?;
    let mut regions = Vec::new();
    for part in parts {
        let mut words = part.split_whitespace();
        let of = kind(words.next().unwrap_or(""))?;
        let sides: Vec<f32> = words.map(|w| w.parse().map_err(|_| format!("`{part}` has a side that is no number"))).collect::<Result<_, _>>()?;
        let rect: [f32; 4] = sides.try_into().map_err(|_| format!("`{part}` has not four sides"))?;
        if pack_region(rect).is_none() {
            return Err(format!("`{part}` covers nothing"));
        }
        regions.push((of, rect));
    }
    let mut dropped = 0;
    while regions.len() > MAX_REGIONS {
        let area = |r: &[f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
        let smallest = (0..regions.len()).min_by(|&a, &b| area(&regions[a].1).total_cmp(&area(&regions[b].1))).unwrap_or(0);
        regions.remove(smallest);
        dropped += 1;
    }
    Ok((SurfaceKinds { whole, regions }, dropped))
}

/// The shared pictures as one texture of several layers, each with its whole chain of smaller
/// copies in turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pictures {
    width: u32,
    height: u32,
    mips: u32,
    layers: u32,
    /// BC7, else RGBA8.
    bc7: bool,
    data: Vec<u8>,
}

/// How far a picture's mean may lie from 128 before it is noted.
const MEAN_SLACK: f32 = 4.0;

impl Pictures {
    /// `note` is told of a picture whose mean moves what it is laid over.
    pub(crate) fn from_files(files: &[(&str, &[u8])], note: &mut impl FnMut(&str, &[u8])) -> Result<Self, String> {
        let mut out = Pictures::default();
        for (name, bytes) in files {
            let dds = Dds::parse(bytes).map_err(|e| format!("{name}: {e}"))?;
            let levels = dds.levels.first().filter(|_| dds.levels.len() == 1).ok_or_else(|| format!("{name}: not one plain picture"))?;
            let (width, height) = (dds.header.width, dds.header.height);
            let bc7 = dds.format == Format::Bc7;
            let (mips, data) = if bc7 {
                // A block-compressed picture must bring its smaller copies along: without them
                // the grain flickers as soon as it is finer than the screen.
                let mips = levels.len() as u32;
                let (w, h) = dds.header.level_dims(mips.saturating_sub(1));
                if w.max(h) > 4 || width % 4 != 0 || height % 4 != 0 {
                    return Err(format!("{name}: a BC7 picture needs sides that are multiples of 4 and smaller copies down to 4 texels"));
                }
                (mips, levels.concat())
            } else {
                let top = to_rgba8(dds.format, levels.first().ok_or_else(|| format!("{name}: empty"))?).ok_or_else(|| format!("{name}: neither BC7 nor uncompressed"))?;
                if top.len() != width as usize * height as usize * 4 {
                    return Err(format!("{name}: {} bytes for {width}x{height}", top.len()));
                }
                note(name, &top);
                smaller_copies(width, height, top)
            };
            if out.layers == 0 {
                out = Pictures { width, height, mips, layers: 0, bc7, data: Vec::new() };
            }
            if (out.width, out.height, out.mips, out.bc7) != (width, height, mips, bc7) {
                return Err(format!("{name}: all pictures must be of one size and one format"));
            }
            out.layers += 1;
            out.data.extend(data);
        }
        Ok(out)
    }

    /// The pictures on the graphics card as one array, stored values linear or sRGB. A card
    /// without BC7 gets middle grey instead ([`Self::readable`]).
    pub(crate) fn upload(&self, device: &RenderDevice, queue: &RenderQueue, label: &str, srgb: bool) -> TextureView {
        let grey;
        let pictures = if self.readable(device) {
            self
        } else {
            grey = Pictures { width: 1, height: 1, mips: 1, layers: self.layers, bc7: false, data: vec![128; 4 * self.layers as usize] };
            &grey
        };
        let format = if pictures.bc7 { TextureFormat::Bc7RgbaUnorm } else { TextureFormat::Rgba8Unorm };
        let texture = device.create_texture_with_data(
            queue,
            &TextureDescriptor {
                label: Some(label),
                size: Extent3d { width: pictures.width, height: pictures.height, depth_or_array_layers: pictures.layers },
                mip_level_count: pictures.mips,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: if srgb { format.add_srgb_suffix() } else { format },
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &pictures.data,
        );
        texture.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() })
    }

    /// Whether the card can read them as they are.
    pub(crate) fn readable(&self, device: &RenderDevice) -> bool {
        !self.bc7 || device.features().contains(WgpuFeatures::TEXTURE_COMPRESSION_BC)
    }
}

/// The sampler of a shared picture: it repeats, between its texels and its smaller copies, and
/// stays sharp on a surface seen at a slant.
pub(crate) fn repeating_sampler(device: &RenderDevice, label: &str) -> Sampler {
    device.create_sampler(&SamplerDescriptor {
        label: Some(label),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    })
}

fn note_mean(name: &str, rgba: &[u8], notes: &mut Vec<String>) {
    let texels = (rgba.len() / 4).max(1) as f32;
    for (c, channel) in ["brightness", "normal y", "smoothness", "normal x"].iter().enumerate() {
        let mean = rgba.iter().skip(c).step_by(4).map(|&v| f64::from(v)).sum::<f64>() as f32 / texels;
        if (mean - 128.0).abs() > MEAN_SLACK {
            notes.push(format!("{name}: the mean {channel} is {mean:.0}, not 128: it shifts the surfaces"));
        }
    }
}

/// An RGBA8 picture with all its smaller copies behind it, each texel the mean of the four
/// (two at an odd edge) it covers: the values are stored linear, so the mean stays.
fn smaller_copies(width: u32, height: u32, top: Vec<u8>) -> (u32, Vec<u8>) {
    let (mut w, mut h, mut level, mut mips) = (width as usize, height as usize, top.clone(), 1);
    let mut out = top;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| u32::from(level[((2 * y + dy).min(h - 1) * w + (2 * x + dx).min(w - 1)) * 4 + c]);
                    next.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
                }
            }
        }
        out.extend_from_slice(&next);
        (w, h, level) = (nw, nh, next);
        mips += 1;
    }
    (mips, out)
}

#[derive(Clone, Copy, Default, ShaderType)]
struct LayerUniform {
    /// x 1 / true size in game units, y colour, z normal, w smoothness.
    strength: Vec4,
    /// xy cosine and sine of the turn.
    turn: Vec4,
}

/// `surface_detail.wesl` `DetailUniform`: the same fields in the same order.
#[derive(Clone, Copy, Default, ShaderType)]
struct DetailUniform {
    /// xy the camera distances between which the layer fades out, game units.
    fade: Vec4,
    layers: [LayerUniform; MAX_LAYERS],
}

static TABLE: OnceLock<DetailTable> = OnceLock::new();

/// The run's table, `None` with the layer off.
pub fn table() -> Option<&'static DetailTable> {
    TABLE.get()
}

/// The definition of the layer on the ground (nvforever terrain.wesl): on the fragment stage,
/// which reads the pictures, and on the vertex stage, which hands it the way from the eye
/// (`bevy_pbr`'s `forward_io.wesl`, `mesh.wesl`).
pub const GROUND_DETAIL_DEF: &str = "NVF_GROUND_DETAIL";

/// Whether this run draws the layer.
pub fn enabled() -> bool {
    TABLE.get().is_some()
}

/// Turn the layer on for this run, from the files in `data`. To be called once, before the app
/// and its renderer are built: the mesh view layouts are made with or without the bindings.
/// The table's notes, or why the run goes on without the layer.
pub fn start(data: &crate::data::GameData) -> Result<Vec<String>, String> {
    let (table, notes) = DetailTable::read(|path| data.read(path))?;
    TABLE.set(table).map_err(|_| "started twice".to_string())?;
    bevy::pbr::set_nvf_surface_detail(true);
    Ok(notes)
}

/// The run's table in a few words, for the log.
pub fn describe() -> String {
    table().map_or_else(|| "off".into(), |t| format!("{} picture(s) of {}x{}, {} surface(s)", t.layers.len(), t.pictures.width, t.pictures.height, t.surface_count()))
}

/// Makes the shared texture and its numbers when the renderer starts. Added by
/// [`crate::nif_material::NifMaterialPlugin`]; does nothing with the layer off.
pub struct SurfaceDetailPlugin;

impl Plugin for SurfaceDetailPlugin {
    fn build(&self, app: &mut App) {
        if !enabled() {
            return;
        }
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(RenderStartup, make_bindings);
        }
    }
}

fn make_bindings(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    let Some(table) = table() else { return };
    // Every view layout has the bindings by now, so a device without BC7 gets pictures that
    // change nothing.
    if !table.pictures.readable(&device) {
        warn!("surface detail: the graphics card reads no BC7 pictures, so nothing is added");
    }
    let mut bytes = bevy::render::render_resource::encase::UniformBuffer::new(Vec::<u8>::new());
    if let Err(e) = bytes.write(&table.uniform()) {
        error!("surface detail: {e}");
        return;
    }
    commands.insert_resource(bevy::pbr::NvfSurfaceDetailBindings {
        uniform: device.create_buffer_with_data(&BufferInitDescriptor { label: Some("nvf surface detail"), contents: &bytes.into_inner(), usage: BufferUsages::UNIFORM }),
        texture: table.pictures.upload(&device, &queue, "nvf surface detail", false),
        sampler: repeating_sampler(&device, "nvf surface detail"),
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::PrimitiveTopology;

    /// An uncompressed DDS (A8R8G8B8, no smaller copies) of `side`² texels by `texel`, which
    /// gives red, green, blue and alpha.
    fn dds(side: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut out = b"DDS ".to_vec();
        let mut words = [0u32; 31];
        words[0] = 124;
        words[1] = 0x100f;
        words[2] = side;
        words[3] = side;
        words[4] = side * 4;
        words[18] = 32;
        words[19] = 0x41;
        words[21] = 32;
        words[22] = 0x00ff_0000;
        words[23] = 0x0000_ff00;
        words[24] = 0x0000_00ff;
        words[25] = 0xff00_0000;
        words[26] = 0x1000;
        out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        for y in 0..side {
            for x in 0..side {
                let [r, g, b, a] = texel(x, y);
                out.extend([b, g, r, a]);
            }
        }
        out
    }

    fn checks(x: u32, y: u32) -> [u8; 4] {
        if (x + y) % 2 == 0 { [98, 128, 118, 128] } else { [158, 128, 138, 128] }
    }

    const LAYERS: &str = "# made up\nstone,rock\tstone.dds\t0.8\tturn=23\tnormal=0.5\nwood\twood.dds\t0.5\n";

    fn table(classes: &str) -> (DetailTable, Vec<String>) {
        let files = HashMap::from([
            (format!("{FOLDER}layers.txt"), LAYERS.as_bytes().to_vec()),
            (format!("{FOLDER}classes.txt"), classes.as_bytes().to_vec()),
            (format!("{FOLDER}stone.dds"), dds(8, checks)),
            (format!("{FOLDER}wood.dds"), dds(8, checks)),
        ]);
        DetailTable::read(|p| files.get(p).cloned()).unwrap()
    }

    /// A board of 700 by 350 units with one picture on it.
    fn board() -> Mesh {
        let corners = [([0.0, 0.0, 0.0], [0.0, 0.0]), ([700.0, 0.0, 0.0], [1.0, 0.0]), ([700.0, 350.0, 0.0], [1.0, 1.0]), ([0.0, 350.0, 0.0], [0.0, 1.0])];
        let pick = [0, 1, 2, 0, 2, 3];
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pick.map(|i: usize| corners[i].0).to_vec())
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, pick.map(|i: usize| corners[i].1).to_vec())
    }

    /// `surface_detail.wesl` `detail_slot`, in Rust: layer (0 none) and quarter turn at `uv`.
    fn slot_at(detail: &SurfaceDetail, uv: Vec2) -> (u32, bool) {
        let (a, b) = detail.lanes();
        let cell = ((uv - uv.floor()) * REGION_STEPS).as_uvec2().min(UVec2::splat(63));
        let mut slot = 0;
        for i in 0..MAX_REGIONS {
            if b[i] >= 0.0 {
                let r = b[i] as u32;
                let inside = cell.x >= (r & 63) && cell.y >= ((r >> 6) & 63) && cell.x <= ((r >> 12) & 63) && cell.y <= ((r >> 18) & 63);
                if inside {
                    slot = i + 1;
                }
            }
        }
        (((a.z as u32) >> (4 * slot)) & 15, ((a.w as u32) >> slot) & 1 == 1)
    }

    /// A detail for other modules' tests.
    pub(crate) fn made_up() -> SurfaceDetail {
        table("w.dds\tstone; wood@90 0 0 0.5 0.5\n").0.for_surface("w.dds", &board()).unwrap()
    }

    fn facts() -> ShapeFacts {
        ShapeFacts { unlit: false, refracts: false, hair: false, skin: false, eye: false, skinned: false, window: false, no_authored: false, alpha_mode: AlphaMode::Opaque }
    }

    #[test]
    fn a_listed_surface_takes_its_layer_and_its_size() {
        let (t, notes) = table("Textures/Rocks/A.dds\tx\t3.1\trock\ntextures\\walls\\b.dds\twood@90\n");
        assert_eq!(notes, Vec::<String>::new());
        assert_eq!(t.surface_count(), 2);
        let a = t.for_surface("textures\\rocks\\a.dds", &board()).unwrap();
        assert!((a.size - Vec2::new(700.0, 350.0)).length() < 0.01, "{a:?}");
        assert_eq!(slot_at(&a, Vec2::new(0.3, 0.9)), (1, false));
        let b = t.for_surface("textures\\walls\\b.dds", &board()).unwrap();
        assert_eq!(slot_at(&b, Vec2::new(-3.2, 7.5)), (2, true));
        assert!(t.for_surface("textures\\walls\\other.dds", &board()).is_none());
    }

    #[test]
    fn a_ground_texture_has_the_kind_of_its_whole_picture() {
        let (t, _) = table("textures\\landscape\\a.dds\twood; stone 0 0 0.5 0.5\nb.dds\tglass; wood 0 0 0.5 0.5\n");
        assert_eq!(t.kind_of("Textures/Landscape/A.dds"), 2);
        assert_eq!((t.kind_of("b.dds"), t.kind_of("c.dds")), (0, 0), "a kind without a picture, and a texture that is not in the list");
    }

    #[test]
    fn rectangles_lie_over_the_whole_and_later_ones_over_earlier() {
        let (t, _) = table("w.dds\tstone; wood 0 0.5 0.5 1; glass 0.25 0.75 0.5 1; wood@90 0.9 0 1 0.1\n");
        let d = t.for_surface("w.dds", &board()).unwrap();
        assert_eq!(slot_at(&d, Vec2::new(0.6, 0.6)), (1, false));
        assert_eq!(slot_at(&d, Vec2::new(0.1, 0.6)), (2, false));
        assert_eq!(slot_at(&d, Vec2::new(0.49, 0.99)), (0, false), "glass has no layer and hides the wood under it");
        assert_eq!(slot_at(&d, Vec2::new(0.5, 0.99)), (1, false), "a rectangle ends where the next begins");
        assert_eq!(slot_at(&d, Vec2::new(0.95, 0.05)), (2, true));
    }

    #[test]
    fn the_numbers_survive_the_way_through_floats() {
        let whole = pack_region([0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(whole < 1 << 24);
        assert_eq!((whole as f32) as i32, whole);
        assert_eq!(pack_region([0.5, 0.5, 0.5, 1.0]), None);
        assert_eq!(pack_region([0.8, 0.0, 0.2, 1.0]), None);
        let kinds = SurfaceKinds { whole: Kind { layer: 15, quarter: true }, regions: vec![(Kind { layer: 15, quarter: true }, [0.0, 0.0, 1.0, 1.0]); 4] };
        let d = SurfaceDetail::new(PictureSize { across: 1.0, down: 1.0 }, &kinds).unwrap();
        let (a, b) = d.lanes();
        assert_eq!((a.z as u32, a.w as u32), (0xf_ffff, 0b1_1111));
        assert!(b.to_array().iter().all(|v| *v as i32 == whole));
    }

    #[test]
    fn a_surface_with_too_many_rectangles_loses_the_smallest() {
        let (t, notes) = table("w.dds\tstone; wood 0 0 0.1 0.1; wood 0 0.5 1 1; wood 0.5 0 1 0.5; wood 0.2 0 0.4 0.4; wood 0 0.2 0.2 0.5\n");
        assert_eq!(notes.len(), 1, "{notes:?}");
        let d = t.for_surface("w.dds", &board()).unwrap();
        assert_eq!(slot_at(&d, Vec2::new(0.05, 0.05)).0, 1);
        assert_eq!(slot_at(&d, Vec2::new(0.1, 0.3)).0, 2);
    }

    #[test]
    fn what_cannot_be_read_is_noted_and_left_out() {
        let (t, notes) = table("a.dds\tglass\nb.dds\nc.dds\tstone; wood 0 0 1\nd.dds\twood@45\ne.dds\tstone\n");
        assert_eq!(t.surface_count(), 1);
        assert!(t.for_surface("a.dds", &board()).is_none());
        assert_eq!(notes.len(), 4, "{notes:?}");
        let mut notes = Vec::new();
        assert!(parse_layers("stone\nwood\tw.dds\tbig\n\ta.dds\t1\nmetal\tm.dds\t1\tshine=2\nbrick\tb.dds\t1\tturn=x\n", &mut notes).is_empty());
        assert_eq!(notes.len(), 5, "{notes:?}");
    }

    #[test]
    fn only_solid_lit_things_take_a_layer() {
        assert!(takes_detail(&facts()));
        assert!(takes_detail(&ShapeFacts { alpha_mode: AlphaMode::Mask(0.5), ..facts() }));
        for f in [
            ShapeFacts { unlit: true, ..facts() },
            ShapeFacts { refracts: true, ..facts() },
            ShapeFacts { hair: true, ..facts() },
            ShapeFacts { skin: true, ..facts() },
            ShapeFacts { eye: true, ..facts() },
            ShapeFacts { skinned: true, ..facts() },
            ShapeFacts { window: true, ..facts() },
            ShapeFacts { no_authored: true, ..facts() },
            ShapeFacts { alpha_mode: AlphaMode::Blend, ..facts() },
            ShapeFacts { alpha_mode: AlphaMode::Add, ..facts() },
            ShapeFacts { alpha_mode: AlphaMode::Premultiplied, ..facts() },
            ShapeFacts { alpha_mode: AlphaMode::Multiply, ..facts() },
        ] {
            assert!(!takes_detail(&f), "{f:?}");
        }
    }

    #[test]
    fn the_pictures_become_one_texture_and_keep_their_mean() {
        let mut notes = Vec::new();
        let (a, b) = (dds(8, checks), dds(8, |_, _| [128; 4]));
        let p = Pictures::from_files(&[("a", &a), ("b", &b)], &mut |n, t| note_mean(n, t, &mut notes)).unwrap();
        assert_eq!((p.width, p.height, p.mips, p.layers, p.bc7), (8, 8, 4, 2, false));
        let one = (64 + 16 + 4 + 1) * 4;
        assert_eq!(p.data.len(), 2 * one);
        assert_eq!(p.data[one - 4..one], [128; 4], "the smallest copy of a zero-mean picture changes nothing");
        assert_eq!(notes, Vec::<String>::new());
        let small = dds(4, checks);
        assert!(Pictures::from_files(&[("a", &a), ("small", &small)], &mut |n, t| note_mean(n, t, &mut notes)).is_err());
        let dark = dds(8, |_, _| [90, 128, 128, 128]);
        Pictures::from_files(&[("dark", &dark)], &mut |n, t| note_mean(n, t, &mut notes)).unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(Pictures::from_files(&[("broken", b"DDS no")], &mut |n, t| note_mean(n, t, &mut notes)).is_err());
    }

    #[test]
    fn the_uniform_holds_sizes_in_game_units() {
        let (t, _) = table("a.dds\tstone\n");
        let u = t.uniform();
        assert_eq!(u.fade.truncate().truncate(), Vec2::new(420.0, 840.0));
        assert!((1.0 / u.layers[0].strength.x - 56.0).abs() < 1e-3);
        assert_eq!(u.layers[0].strength.z, 0.5);
        assert!((u.layers[0].turn.y - 23f32.to_radians().sin()).abs() < 1e-6);
        assert_eq!(u.layers[2].strength, Vec4::ZERO);
        assert_eq!(DetailUniform::min_size().get(), 16 + 32 * MAX_LAYERS as u64);
    }

    #[test]
    fn a_run_that_never_started_it_has_no_layer() {
        assert!(!enabled());
        assert!(super::table().is_none());
        assert!(!bevy::pbr::nvf_surface_detail());
        assert!(bevy::pbr::nvf_surface_detail_layout_entries(false).is_empty());
        let bindings: Vec<u32> = bevy::pbr::nvf_surface_detail_layout_entries(true).iter().map(|(b, _)| *b).collect();
        assert_eq!(bindings, [62, 63, 64]);
    }
}
