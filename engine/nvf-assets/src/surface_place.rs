//! Surfaces laid by place [design]: a repeating surface (rock, asphalt, ...) whose picture is
//! laid by where it is in the world, from above or from three sides, and not by each model's
//! texture coordinates. Two road pieces or two rocks that meet show one picture running on
//! through the joint, whatever way each is turned.
//!
//! **Off unless the run asks for it** ([`start`], before the app is built): then no file is
//! read, no material and no instance is marked, no pipeline has the shader definition
//! ([`SURFACE_PLACE_DEF`]) and no view layout has the bindings.
//!
//! **Files**, all under `textures\pbr\place\` of the game's data or a mod, fields parted by
//! tabs, `#` for a comment:
//! - `kinds.txt`: a line for each kind (at most [`MAX_KINDS`]): its name, its colour picture,
//!   its relief picture, the width of both in game units (one of [`SIZES`]), then `name=value`
//!   fields: `sides=top` or `sides=three` (the default); `shift=cell,border` in units and
//!   `mirror=1` ([`Shift`]); `patches=strength,units` ([`Kind::shade`]); `rise=from,span`
//!   ([`Kind::rise`]); `height=units`, the depth from black to white. A name not known is noted
//!   and skipped.
//! - `surfaces.txt`: a line for each surface: the diffuse texture's path, its kind, then if
//!   wanted `tint=r,g,b` (factors on the colour, 0 to 1.99).
//! - the pictures: DDS, all colours of one size and format, all reliefs of one, BC7 with their
//!   smaller copies or uncompressed. Colour: sRGB, alpha the height (128 the middle). Relief,
//!   linear: red roughness, green the tilt down the picture, blue occlusion, alpha the tilt
//!   across; a tilt of 128 is flat and 255 a slope of 1.
//!
//! **What lies on top** (paint, stains, a frayed edge) stays in the model's coordinates: it is
//! the surface's own authored set, and the alpha of its ORM map says how much of the surface
//! it covers (0 none, 255 all). A surface without a set shows the picture by place alone. The
//! coverage (holes, soft edges) is always the diffuse texture's alpha, so the depth, shadow and
//! ray-traced passes read what they always did.
//!
//! **The coordinate** is the camera's place, less whole pictures, plus the way from the camera
//! to the surface: both parts are small, so it is as fine far from the world's origin as at it.
//! The first is exact in 32 bits, since a size is a whole number of units
//! ([`tests::a_place_less_whole_pictures_is_exact`]).
//!
//! **Against the repeat** ([`lookup`]): with `shift` the world is cut into patches, each of which
//! shows the picture from a place of its own, some of them turned left to right. A patch is
//! chosen by a hash of its cell's whole number, so nothing repeats and nothing is warped. At a
//! border the higher stone is seen ([`near_share`]). `patches` makes large areas a little lighter
//! or darker ([`shade`]). [`lookup`], [`near_share`] and [`shade`] are the whole rule from a place to
//! the pictures, once here and once in `surface_place.wesl`: what moves a surface's corners by
//! its height has to ask the same ones.
//!
//! **Its cost** is up to 12 reads a fragment (three sides, two patches, two pictures) and 2 for
//! most. `NVF_SURFACE_PLACE_VIEW=reads` ([`show_reads`]) shows their number as a colour.
//!
//! **Only what never moves**: an instance is laid by place when its `MeshTag` says so ([`tag`];
//! nvforever `surface_by_place.rs` gives it to still references). Without a tag a shape with
//! the same material keeps its own coordinates.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::render_resource::{BufferInitDescriptor, BufferUsages, ShaderType};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{RenderApp, RenderStartup};

use crate::surface_detail::{fold, lines, Pictures, ShapeFacts};

/// `surface_place.wesl`, loaded by [`crate::nif_material::NifMaterialPlugin`].
pub const PLACE_SHADER: Handle<Shader> = uuid_handle!("5d0c6b1e-3f0a-4c9e-9b61-0c1f7be0a3d4");

/// The main-pass definition of a shape whose surface may be laid by place; the vertex stage
/// then hands over the way from the camera (vendored bevy_pbr `forward_io.wesl`).
pub const SURFACE_PLACE_DEF: &str = "NVF_SURFACE_PLACE";

pub const FOLDER: &str = "textures\\pbr\\place\\";

/// The most kinds (`surface_place.wesl` `KINDS`): their number and "none" share four bits.
pub const MAX_KINDS: usize = 15;

/// Widths of a picture that are taken, game units: parts of a cell's 4096, so that land moved
/// by whole cells keeps its pattern.
pub const SIZES: [u32; 5] = [128, 256, 512, 1024, 2048];

/// The bits of an instance's tag: the kind (from 1, 0 for the shape's own coordinates).
pub const TAG_KIND: u32 = 0x0000_000f;
/// Kept free.
pub const TAG_FREE: u32 = 0x0000_00f0;
/// The tint's red, green and blue, a byte each, 128 for 1.
pub const TAG_TINT: u32 = 0xffff_ff00;

/// The debug view's definition ([`show_reads`]) on the main pass's fragments.
pub const READS_DEF: &str = "NVF_SURFACE_PLACE_READS";

/// How a kind's picture is broken up into patches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    /// The width of a patch's cell, whole game units (then a cell's number is exact anywhere).
    pub cell: f32,
    /// The width of the border in which two patches mix, game units.
    pub border: f32,
    /// Half of the patches show the picture turned left to right.
    pub mirror: bool,
}

/// One kind as `kinds.txt` describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub name: String,
    pub colour: String,
    pub relief: String,
    /// Game units, one of [`SIZES`].
    pub units: u32,
    /// From three sides, else from above alone.
    pub three_sides: bool,
    pub shift: Option<Shift>,
    /// Large lighter and darker areas: how strong (0 to 1) and how wide (whole game units).
    pub shade: Option<(f32, f32)>,
    /// The height's depth from black to white, game units; 0 without one.
    pub depth: f32,
    /// The height (0 to 1) from which corners rise, and the span to the highest. Not drawn yet.
    pub rise: Option<(f32, f32)>,
}

/// The tag of an instance of kind `kind` (from 1), tinted by `tint`.
pub fn tag(kind: u8, tint: [f32; 3]) -> u32 {
    let step = |v: f32| (v * 128.0).round().clamp(0.0, 255.0) as u32;
    (u32::from(kind) & TAG_KIND) | (step(tint[0]) << 8) | (step(tint[1]) << 16) | (step(tint[2]) << 24)
}

/// The run's kinds and the surfaces that take them.
#[derive(Debug, Default)]
pub struct PlaceTable {
    pub kinds: Vec<Kind>,
    /// By diffuse texture: the tag of its still instances.
    surfaces: HashMap<String, u32>,
    colours: Pictures,
    reliefs: Pictures,
}

impl PlaceTable {
    /// The tag for a shape whose diffuse texture resolved to `key`.
    pub fn for_surface(&self, key: &str) -> Option<u32> {
        self.surfaces.get(&fold(key)).copied()
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    /// Read the files through `read`. The notes say what was left out and why; an error means
    /// there is nothing to draw.
    pub fn read(read: impl Fn(&str) -> Option<Vec<u8>>) -> Result<(Self, Vec<String>), String> {
        let text = |name: &str| read(&format!("{FOLDER}{name}")).map(|b| String::from_utf8_lossy(&b).into_owned()).ok_or_else(|| format!("no {FOLDER}{name}"));
        let mut notes = Vec::new();
        let kinds = parse_kinds(&text("kinds.txt")?, &mut notes);
        if kinds.is_empty() {
            return Err(format!("{FOLDER}kinds.txt names no kind ({})", notes.join("; ")));
        }
        let surfaces = parse_surfaces(&text("surfaces.txt")?, &kinds, &mut notes);
        let pictures = |of: fn(&Kind) -> &str| {
            let files: Vec<Vec<u8>> = kinds.iter().map(|k| read(&format!("{FOLDER}{}", of(k))).ok_or_else(|| format!("no {FOLDER}{}", of(k)))).collect::<Result<_, _>>()?;
            let named: Vec<(&str, &[u8])> = kinds.iter().map(of).zip(files.iter().map(Vec::as_slice)).collect();
            Pictures::from_files(&named, &mut |_: &str, _: &[u8]| ())
        };
        let (colours, reliefs) = (pictures(|k| &k.colour)?, pictures(|k| &k.relief)?);
        Ok((Self { kinds, surfaces, colours, reliefs }, notes))
    }

    fn uniform(&self) -> PlaceUniform {
        let mut out = PlaceUniform { height: HEIGHT, ..default() };
        for (slot, kind) in out.kinds.iter_mut().zip(&self.kinds) {
            let units = kind.units as f32;
            slot.size = Vec4::new(units, 1.0 / units, f32::from(u8::from(kind.three_sides)), kind.depth);
            slot.shift = kind.shift.map_or(Vec4::ZERO, |s| Vec4::new(s.cell, s.border, f32::from(u8::from(s.mirror)), 0.0));
            let ((strength, width), (from, per_height)) = (kind.shade.unwrap_or_default(), kind.rise.map_or((0.0, 0.0), |(from, span)| (from, 1.0 / span)));
            slot.shade = Vec4::new(strength, width, from, per_height);
        }
        out
    }
}

fn parse_kinds(text: &str, notes: &mut Vec<String>) -> Vec<Kind> {
    let mut out: Vec<Kind> = Vec::new();
    for (number, line) in lines(text) {
        match parse_kind(line, &mut |note| notes.push(format!("kinds.txt line {number}: {note}"))) {
            Ok(kind) if out.iter().any(|k| k.name == kind.name) => notes.push(format!("kinds.txt line {number}: `{}` is there already", kind.name)),
            Ok(_) if out.len() == MAX_KINDS => notes.push(format!("kinds.txt line {number}: more than {MAX_KINDS} kinds")),
            Ok(kind) => out.push(kind),
            Err(why) => notes.push(format!("kinds.txt line {number}: {why}")),
        }
    }
    out
}

fn parse_kind(line: &str, note: &mut impl FnMut(String)) -> Result<Kind, String> {
    let mut fields = line.split('\t').map(str::trim).filter(|f| !f.is_empty());
    let name = fields.next().ok_or("no name")?.to_ascii_lowercase();
    let colour = fields.next().ok_or("no colour picture")?.to_string();
    let relief = fields.next().ok_or("no relief picture")?.to_string();
    let size = fields.next().ok_or("no size in units")?;
    let units = size.parse().ok().filter(|u| SIZES.contains(u)).ok_or_else(|| format!("a size of `{size}` units; it must be one of {SIZES:?}"))?;
    let mut kind = Kind { name, colour, relief, units, three_sides: true, shift: None, shade: None, depth: 0.0, rise: None };
    let mut mirror = false;
    for field in fields {
        let (name, value) = field.split_once('=').map_or((field, ""), |(n, v)| (n.trim(), v.trim()));
        match (name, value) {
            ("sides", "three") => kind.three_sides = true,
            ("sides", "top") => kind.three_sides = false,
            ("sides", other) => return Err(format!("sides of `{other}` (top or three)")),
            ("shift", _) => {
                let [cell, border] = numbers(field, value)?;
                if !WIDTHS.contains(&cell) || cell.fract() != 0.0 || !(1.0..=0.25 * cell).contains(&border) {
                    return Err(format!("`{field}`: a whole width of {} to {} units and a border of 1 to a quarter of it", WIDTHS.start(), WIDTHS.end()));
                }
                kind.shift = Some(Shift { cell, border, mirror: false });
            }
            ("mirror", "0" | "1") => mirror = value == "1",
            ("patches", _) => {
                let [strength, width] = numbers(field, value)?;
                if !(0.0..=1.0).contains(&strength) || !WIDTHS.contains(&width) || width.fract() != 0.0 {
                    return Err(format!("`{field}`: a strength of 0 to 1 and a whole width of {} to {} units", WIDTHS.start(), WIDTHS.end()));
                }
                kind.shade = (strength > 0.0).then_some((strength, width));
            }
            ("height", _) => {
                let [depth] = numbers(field, value)?;
                if !(0.0..=1024.0).contains(&depth) {
                    return Err(format!("`{field}`: 0 to 1024 units"));
                }
                kind.depth = depth;
            }
            ("rise", _) => {
                let [from, span] = numbers(field, value)?;
                if !(0.0..1.0).contains(&from) || !(0.01..=1.0).contains(&span) {
                    return Err(format!("`{field}`: a height of 0 to 1 and a span of 0.01 to 1"));
                }
                kind.rise = Some((from, span));
            }
            // Agreed on in the format and not drawn.
            ("second", _) => note(format!("`{name}` is not drawn yet")),
            _ => note(format!("`{field}` is not known")),
        }
    }
    match &mut kind.shift {
        Some(shift) => shift.mirror = mirror,
        None if mirror => note("`mirror` does nothing without `shift`".into()),
        None => {}
    }
    Ok(kind)
}

/// Widths of a patch's cell and of the lighter and darker areas that are taken, game units.
const WIDTHS: std::ops::RangeInclusive<f32> = 64.0..=65536.0;

fn numbers<const N: usize>(field: &str, value: &str) -> Result<[f32; N], String> {
    let parts: Vec<f32> = value.split(',').map(|v| v.trim().parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>().ok_or_else(|| format!("`{field}`: not a number"))?;
    parts.try_into().map_err(|_| format!("`{field}`: {N} number(s) wanted"))
}

fn parse_surfaces(text: &str, kinds: &[Kind], notes: &mut Vec<String>) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for (number, line) in lines(text) {
        match parse_surface(line, kinds, &mut |note| notes.push(format!("surfaces.txt line {number}: {note}"))) {
            Ok((path, tag)) => {
                out.insert(path, tag);
            }
            Err(why) => notes.push(format!("surfaces.txt line {number}: {why}")),
        }
    }
    out
}

fn parse_surface(line: &str, kinds: &[Kind], note: &mut impl FnMut(String)) -> Result<(String, u32), String> {
    let mut fields = line.split('\t').map(str::trim).filter(|f| !f.is_empty());
    let path = fold(fields.next().ok_or("no path")?);
    let name = fields.next().ok_or("no kind")?.to_ascii_lowercase();
    let kind = kinds.iter().position(|k| k.name == name).ok_or_else(|| format!("no kind `{name}` in kinds.txt"))? as u8 + 1;
    let mut tint = [1.0; 3];
    for field in fields {
        match field.split_once('=') {
            Some(("tint", value)) => {
                tint = numbers(field, value)?;
                if tint.iter().any(|v| !(0.0..2.0).contains(v)) {
                    return Err(format!("`{field}`: factors from 0 to 1.99"));
                }
            }
            _ => note(format!("`{field}` is not known")),
        }
    }
    Ok((path, tag(kind, tint)))
}

// The rule from a place to the pictures: `surface_place.wesl` has the same functions with the same
// numbers ([`tests::the_shader_has_the_same_numbers`]).

const SIDE_POWER: f32 = 8.0;
const LEAST_SHARE: f32 = 0.05;
const BORDER_END: f32 = 1.25;
const MIDDLE_FROM: f32 = 0.3;
const MIDDLE_SPREAD: f32 = 0.4;

/// What to read for a place (`surface_place.wesl` `PlaceLookup`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lookup {
    /// The shares, 1 in all, of the side seen along the world's x, of that from above and of that
    /// along z.
    pub shares: Vec3,
    /// The place in pictures, less whole ones.
    pub at: Vec3,
    /// The nearest patch and the next: where in the picture it starts, and -1 where it is turned
    /// left to right, else 1.
    pub near: Vec3,
    pub next: Vec3,
    /// How far inside the nearest patch, in border widths: 0 on the border, 1.25 and more where
    /// the next one is not seen.
    pub inside: f32,
}

fn place_rest(at: Vec3, size: f32) -> Vec3 {
    at - size * (at / size).floor()
}

/// A cell's number in a lattice of `size` units, and where in it the place is.
fn cell_of(eye: Vec3, from_eye: Vec3, size: f32, middle: f32) -> (IVec3, Vec3) {
    let whole = (eye / size).floor();
    let q = (eye - size * whole + from_eye) / size;
    let first = (q - middle).floor();
    (whole.as_ivec3() + first.as_ivec3(), q - first)
}

/// The hash "pcg3d".
fn hash(cell: IVec3) -> [u32; 3] {
    let [mut x, mut y, mut z] = cell.to_array().map(|v| (v as u32).wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    let mix = |x: &mut u32, y: &mut u32, z: &mut u32| {
        *x = x.wrapping_add(y.wrapping_mul(*z));
        *y = y.wrapping_add(z.wrapping_mul(*x));
        *z = z.wrapping_add(x.wrapping_mul(*y));
    };
    mix(&mut x, &mut y, &mut z);
    (x, y, z) = (x ^ (x >> 16), y ^ (y >> 16), z ^ (z >> 16));
    mix(&mut x, &mut y, &mut z);
    [x, y, z]
}

fn unit(hash: [u32; 3]) -> Vec3 {
    Vec3::from_array(hash.map(|v| (v >> 8) as f32 / 16_777_216.0))
}

fn corner(i: i32) -> IVec3 {
    IVec3::new(i & 1, (i >> 1) & 1, i >> 2)
}

fn shares(normal: Vec3, three: bool) -> Vec3 {
    if !three {
        return Vec3::Y;
    }
    let w = normal.abs().powf(SIDE_POWER);
    let w = (w / w.element_sum().max(1e-20) - LEAST_SHARE).max(Vec3::ZERO);
    w / w.element_sum().max(1e-20)
}

/// The two cells whose patches are nearest to a place, and the three nearest patches' distances
/// in cells of `size` units.
fn nearest(eye: Vec3, from_eye: Vec3, size: f32) -> (IVec3, IVec3, [f32; 3]) {
    let (first, at) = cell_of(eye, from_eye, size, 0.5);
    let mut d = [1e9f32; 3];
    let (mut near, mut next) = (first, first);
    for i in 0..8 {
        let cell = first + corner(i);
        let far = at.distance(corner(i).as_vec3() + MIDDLE_FROM + MIDDLE_SPREAD * unit(hash(cell)));
        if far < d[0] {
            d = [far, d[0], d[1]];
            (near, next) = (cell, near);
        } else if far < d[1] {
            d = [d[0], far, d[1]];
            next = cell;
        } else if far < d[2] {
            d[2] = far;
        }
    }
    (near, next, d)
}

/// The pictures of `kind` for a place `from_eye` of `eye`, on a face with the unit normal
/// `normal`.
pub fn lookup(kind: &Kind, normal: Vec3, eye: Vec3, from_eye: Vec3) -> Lookup {
    let units = kind.units as f32;
    let plain = Vec3::new(0.0, 0.0, 1.0);
    let mut out = Lookup { shares: shares(normal, kind.three_sides), at: (place_rest(eye, units) + from_eye) / units, near: plain, next: plain, inside: BORDER_END };
    let Some(shift) = kind.shift else { return out };
    let (near, next, d) = nearest(eye, from_eye, shift.cell);
    let shown = |cell: IVec3| {
        let h = hash(cell + IVec3::new(17, 59, 83));
        unit(h).truncate().extend(if shift.mirror && h[2] & 1 == 1 { -1.0 } else { 1.0 })
    };
    (out.near, out.next) = (shown(near), shown(next));
    let border = shift.border.min((d[2] - d[0]) * shift.cell / BORDER_END);
    out.inside = (d[1] - d[0]) * shift.cell / border.max(1e-4);
    out
}

/// The nearest patch's share of what is seen, by both patches' heights (0 to 1).
pub fn near_share(inside: f32, near_height: f32, next_height: f32) -> f32 {
    (0.5 + 2.0 * inside + 2.0 * (near_height - next_height)).clamp(0.0, 1.0)
}

fn noise(eye: Vec3, from_eye: Vec3, size: f32) -> f32 {
    let (first, at) = cell_of(eye, from_eye, size, 0.0);
    let t = at * at * (3.0 - 2.0 * at);
    (0..8)
        .map(|i| {
            let share = Vec3::select(corner(i).cmpeq(IVec3::ONE), t, 1.0 - t);
            share.element_product() * (2.0 * unit(hash(first + corner(i) + IVec3::new(101, 211, 307))).x - 1.0)
        })
        .sum()
}

/// The factor on the colour that makes large areas a little lighter or darker.
pub fn shade(kind: &Kind, eye: Vec3, from_eye: Vec3) -> f32 {
    kind.shade.map_or(1.0, |(strength, width)| 1.0 + strength * (0.6 * noise(eye, from_eye, width) + 0.4 * noise(eye, from_eye, 0.5 * width)))
}

/// Whether a shape may be laid by place at all, from its model and its final alpha mode. As the
/// fine detail layer, and blended shapes too: their alpha stays their own.
pub fn takes_place(f: &ShapeFacts) -> bool {
    crate::surface_detail::takes_detail(&ShapeFacts { alpha_mode: if matches!(f.alpha_mode, AlphaMode::Blend) { AlphaMode::Opaque } else { f.alpha_mode }, ..*f })
}

#[derive(Clone, Copy, Default, ShaderType)]
struct KindUniform {
    /// x the size in units, y 1 / it, z 1 from three sides, w the height's depth.
    size: Vec4,
    /// x a patch's cell, y its border, z 1 where half of the patches are turned.
    shift: Vec4,
    /// x the strength of the lighter and darker areas, y their width, z the height corners rise
    /// from, w 1 / the span to the highest.
    shade: Vec4,
}

/// For corners moved by height, which is not built yet [design]: the distances it fades between (20
/// and 40 m), and the most a corner moves on a steep face and on one that can be stood on, game
/// units.
const HEIGHT: Vec4 = Vec4::new(1400.0, 2800.0, 20.0, 4.0);

/// `surface_place.wesl` `PlaceUniform`: the same fields in the same order.
#[derive(Clone, Copy, Default, ShaderType)]
struct PlaceUniform {
    /// [`HEIGHT`].
    height: Vec4,
    kinds: [KindUniform; MAX_KINDS],
}

static TABLE: OnceLock<PlaceTable> = OnceLock::new();

/// The run's table, `None` with the setting off.
pub fn table() -> Option<&'static PlaceTable> {
    TABLE.get()
}

/// Whether this run lays surfaces by place.
pub fn enabled() -> bool {
    TABLE.get().is_some()
}

/// Whether the run shows how many texels each fragment laid by place reads
/// (`NVF_SURFACE_PLACE_VIEW=reads`, a debug view), read the first time and fixed for the run.
pub fn show_reads() -> bool {
    static SHOW: OnceLock<bool> = OnceLock::new();
    *SHOW.get_or_init(|| std::env::var("NVF_SURFACE_PLACE_VIEW").is_ok_and(|v| v.trim().eq_ignore_ascii_case("reads")))
}

/// Turn it on for this run, from the files in `data`. To be called once, before the app and its
/// renderer are built. The table's notes, or why the run goes on without it.
pub fn start(data: &crate::data::GameData) -> Result<Vec<String>, String> {
    let (table, notes) = PlaceTable::read(|path| data.read(path))?;
    TABLE.set(table).map_err(|_| "started twice".to_string())?;
    bevy::pbr::set_nvf_surface_place(true);
    Ok(notes)
}

/// The run's table in a few words, for the log.
pub fn describe() -> String {
    table().map_or_else(|| "off".into(), |t| format!("{} kind(s), {} surface(s)", t.kinds.len(), t.surface_count()))
}

/// Makes the shared textures and their numbers when the renderer starts. Added by
/// [`crate::nif_material::NifMaterialPlugin`]; does nothing with the setting off.
pub struct SurfacePlacePlugin;

impl Plugin for SurfacePlacePlugin {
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
    // Every view layout has the bindings by now. A card without BC7 gets kinds without a size,
    // which the shader takes for none.
    let readable = table.colours.readable(&device) && table.reliefs.readable(&device);
    if !readable {
        warn!("surfaces by place: the graphics card reads no BC7 pictures, so every surface keeps its own coordinates");
    }
    let uniform = if readable { table.uniform() } else { PlaceUniform::default() };
    let mut bytes = bevy::render::render_resource::encase::UniformBuffer::new(Vec::<u8>::new());
    if let Err(e) = bytes.write(&uniform) {
        error!("surfaces by place: {e}");
        return;
    }
    commands.insert_resource(bevy::pbr::NvfSurfacePlaceBindings {
        uniform: device.create_buffer_with_data(&BufferInitDescriptor { label: Some("nvf surfaces by place"), contents: &bytes.into_inner(), usage: BufferUsages::UNIFORM }),
        colours: table.colours.upload(&device, &queue, "nvf surfaces by place: colours", true),
        reliefs: table.reliefs.upload(&device, &queue, "nvf surfaces by place: reliefs", false),
        sampler: crate::surface_detail::repeating_sampler(&device, "nvf surfaces by place"),
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const KINDS: &str = "# made up\nasphalt\ta_c.dds\ta_r.dds\t512\tsides=top\tpatches=0.25,2048\theight=1.5\nrock\tr_c.dds\tr_r.dds\t1024\tmirror=1\tshift=512,64\trise=0.32,0.55\tshine=3\tsecond=2048,0.5\n";

    fn rock() -> Kind {
        parse_kinds(KINDS, &mut Vec::new()).remove(1)
    }

    fn unchanged() -> u32 {
        tag(0, [1.0; 3])
    }

    #[test]
    fn a_kind_is_read_and_what_is_not_known_is_noted() {
        let mut notes = Vec::new();
        let kinds = parse_kinds(KINDS, &mut notes);
        assert_eq!(kinds.len(), 2);
        assert_eq!((kinds[0].units, kinds[0].three_sides), (512, false));
        assert_eq!((kinds[1].units, kinds[1].three_sides), (1024, true));
        assert_eq!((kinds[0].shift, kinds[0].shade, kinds[0].depth), (None, Some((0.25, 2048.0)), 1.5));
        assert_eq!((kinds[1].shift, kinds[1].shade, kinds[1].depth), (Some(Shift { cell: 512.0, border: 64.0, mirror: true }), None, 0.0));
        assert_eq!((kinds[0].rise, kinds[1].rise), (None, Some((0.32, 0.55))));
        assert_eq!(notes, ["kinds.txt line 3: `shine=3` is not known", "kinds.txt line 3: `second` is not drawn yet"]);
    }

    #[test]
    fn a_field_that_cannot_be_drawn_refuses_the_kind() {
        for field in ["shift=512", "shift=512.5,64", "shift=32,8", "shift=512,0", "shift=512,200", "patches=2,2048", "patches=0.2,10", "patches=x,2048", "height=-1", "height=nan", "rise=0.3", "rise=0.3,0", "rise=1,0.5", "mirror"] {
            let mut notes = Vec::new();
            let kinds = parse_kinds(&format!("rock\tc.dds\tr.dds\t512\t{field}\n"), &mut notes);
            assert_eq!(notes.len(), 1, "{field}: {notes:?}");
            assert_eq!(kinds.is_empty(), field != "mirror", "{field}");
        }
    }

    #[test]
    fn a_size_that_is_no_part_of_a_cell_is_refused() {
        for size in ["567", "4096", "512.5", "0", "big"] {
            let mut notes = Vec::new();
            assert!(parse_kinds(&format!("rock\tc.dds\tr.dds\t{size}\n"), &mut notes).is_empty(), "{size}");
            assert_eq!(notes, [format!("kinds.txt line 1: a size of `{size}` units; it must be one of [128, 256, 512, 1024, 2048]")]);
        }
        assert!(SIZES.iter().all(|s| 4096 % s == 0));
    }

    #[test]
    fn a_surface_gets_its_kind_and_its_tint() {
        let mut notes = Vec::new();
        let kinds = parse_kinds(KINDS, &mut Vec::new());
        let s = parse_surfaces("Textures/Roads/A.dds\tasphalt\ntextures\\rocks\\b.dds\trock\ttint=1,0.5,1.5\nc.dds\tlava\nd.dds\trock\ttint=1,2,1\n", &kinds, &mut notes);
        assert_eq!(s["textures\\roads\\a.dds"], unchanged() | 1);
        let b = s["textures\\rocks\\b.dds"];
        assert_eq!((b & TAG_KIND, b & TAG_FREE, (b & TAG_TINT) >> 8), (2, 0, 0x00c0_4080));
        assert_eq!(s.len(), 2);
        assert_eq!(notes, ["surfaces.txt line 3: no kind `lava` in kinds.txt", "surfaces.txt line 4: `tint=1,2,1`: factors from 0 to 1.99"]);
    }

    #[test]
    fn the_tags_fields_do_not_meet() {
        assert_eq!(TAG_KIND & TAG_FREE, 0);
        assert_eq!((TAG_KIND | TAG_FREE) & TAG_TINT, 0);
        assert_eq!(TAG_KIND | TAG_FREE | TAG_TINT, u32::MAX);
        assert_eq!(MAX_KINDS as u32, TAG_KIND);
        assert_eq!(tag(15, [9.0; 3]), 0xffff_ff0f);
    }

    /// The camera's place less whole pictures is exact in 32 bits for every size, out to the
    /// far corner of a map ten times as large, and for the fine layer's five pictures of a
    /// whole number of units. Only within the one picture before the origin a small negative
    /// place loses its last bits, at most a 2^24th of the picture (of a texel of 2048 an 8192nd).
    #[test]
    fn a_place_less_whole_pictures_is_exact() {
        for size in SIZES.into_iter().chain([5 * 47, 5 * 53, 768, 65536]) {
            let mut at = 0.0625f32;
            while at < 2_000_000.0 {
                for at in [at, -at] {
                    let rest = f64::from(place_rest(Vec3::splat(at), size as f32).x);
                    let off = (rest - f64::from(at)) / f64::from(size);
                    if at < 0.0 && at > -(size as f32) {
                        assert!((off - 1.0).abs() <= f64::from(f32::EPSILON) / 2.0, "{at} by {size}: {rest}");
                    } else {
                        assert_eq!(off, off.round(), "{at} by {size}: {rest}");
                    }
                    assert!(rest.abs() <= 2.0 * f64::from(size), "{at} by {size}: {rest}");
                }
                at = (at * 1.0137).next_up();
            }
        }
    }

    /// Two still instances side by side, turned differently, 600,000 units out: the coordinate
    /// each gives a point of their shared edge is the same to a fraction of a texel, and the
    /// absolute place would have been coarser.
    #[test]
    fn two_instances_turned_differently_agree_at_their_shared_edge() {
        let size = 512.0f32;
        let eye = Vec3::new(600_123.44, 8_000.06, -599_871.6);
        let coordinate = |placed: Vec3, turn: f32, local: Vec3| {
            // The vertex stage (vendored mesh.wesl): the way from the eye, places first.
            let from_eye = (placed - eye) + Quat::from_rotation_y(turn) * local;
            place_rest(eye, size) + from_eye
        };
        let a = Vec3::new(600_128.0, 8_000.0, -599_872.0);
        for along in 0..=64 {
            let along = along as f32 * 2.0;
            // The piece `a` reaches 128 units along its x; `b` starts there, turned by 90 degrees.
            let shared = Vec3::new(128.0, 0.0, along);
            let b = a + Vec3::new(128.0, 0.0, 0.0);
            let turn = std::f32::consts::FRAC_PI_2;
            let in_b = Quat::from_rotation_y(-turn) * Vec3::new(0.0, 0.0, along);
            let gap = coordinate(a, 0.0, shared) - coordinate(b, turn, in_b);
            assert!(gap.abs().max_element() < 1e-3, "{along}: {gap}");
        }
    }

    #[test]
    fn the_shader_has_the_same_numbers() {
        let shader = include_str!("surface_place.wesl");
        for (name, value) in [("SIDE_POWER", SIDE_POWER), ("LEAST_SHARE", LEAST_SHARE), ("BORDER_END", BORDER_END), ("MIDDLE_FROM", MIDDLE_FROM), ("MIDDLE_SPREAD", MIDDLE_SPREAD)] {
            assert!(shader.contains(&format!("const {name}: f32 = {value:?};")), "{name}");
        }
        for (name, value) in [("KINDS", MAX_KINDS as u32), ("TAG_KIND", TAG_KIND), ("TAG_TINT_SHIFT", TAG_TINT.trailing_zeros())] {
            assert!(shader.contains(&format!("const {name}: u32 = {value}u;")), "{name}");
        }
        for text in ["* 1664525u + 1013904223u", "vec3(17, 59, 83)", "vec3(101, 211, 307)", "0.5 + 2.0 * inside + 2.0 * (near_height - next_height)", "0.6 * place_noise", "0.4 * place_noise"] {
            assert!(shader.contains(text), "{text}");
        }
    }

    /// Values worked out by a program of its own (64-bit floats).
    #[test]
    fn known_places_give_the_known_patches() {
        assert_eq!(hash(IVec3::new(1, -2, 3)), [2_221_741_220, 3_381_267_142, 2_712_500_705]);
        assert_eq!(hash(IVec3::ZERO), [2_611_992_518, 2_833_812_075, 1_058_359_340]);
        let shaded = Kind { shade: Some((1.0, 2048.0)), ..rock() };
        for (at, near, next, inside, noise) in [
            (Vec3::new(-70389.0, -10204.0, 7815.0), Vec3::new(0.524_192, 0.587_565, -1.0), Vec3::new(0.033_977, 0.833_243, 1.0), 0.811_07, -0.342_017),
            (Vec3::new(80926.0, 48946.0, -82397.0), Vec3::new(0.411_787, 0.909_931, 1.0), Vec3::new(0.940_47, 0.513_192, -1.0), 0.005_67, -0.329_225),
        ] {
            // From cameras near and far: the place counts, not where it is seen from.
            for from_eye in [Vec3::ZERO, Vec3::new(120.5, -33.25, 700.0), Vec3::new(-9000.0, 4000.0, 2500.0)] {
                let l = lookup(&shaded, Vec3::X, at - from_eye, from_eye);
                assert!(l.near.abs_diff_eq(near, 1e-5) && l.next.abs_diff_eq(next, 1e-5), "{at}: {l:?}");
                assert!((l.inside - inside).abs() < 1e-3, "{at}: {l:?}");
                let s = shade(&shaded, at - from_eye, from_eye);
                assert!((s - 1.0 - noise).abs() < 1e-4, "{at}: {s}");
            }
        }
    }

    /// A walk through the world in small steps: what is seen never jumps. Where another patch takes
    /// the next one's place, the next one is not seen, whatever the heights; where the two change
    /// places, each has half.
    #[test]
    fn no_line_is_cut_where_patches_meet() {
        let kind = rock();
        let cell = kind.shift.unwrap().cell;
        let (mut others, mut swaps, mut turned, mut steps) = (0, 0, 0, 0);
        for line in 0..40 {
            let start = Vec3::new(4321.0 * line as f32, -777.0 * line as f32, 1234.5);
            let way = unit(hash(IVec3::splat(line))) - 0.5;
            let way = way.normalize() * 0.02;
            let mut before = (lookup(&kind, Vec3::Y, start, Vec3::ZERO), nearest(start, Vec3::ZERO, cell));
            for i in 1..60_000 {
                let l = lookup(&kind, Vec3::Y, start, way * i as f32);
                let (near, next, d) = nearest(start, way * i as f32, cell);
                let (last, (last_near, last_next, _)) = std::mem::replace(&mut before, (l, (near, next, d)));
                turned += u32::from(l.near.z < 0.0);
                steps += 1;
                // Not next to a point where three meet: there the border has no width.
                if (d[2] - d[0]) * cell < 4.0 {
                    continue;
                }
                if near == last_near && next != last_next {
                    let seen = 1.0 - near_share(l.inside, 0.0, 1.0);
                    assert!(seen < 0.05, "line {line}, step {i}: {seen}");
                    others += 1;
                } else if near != last_near {
                    assert_eq!((l.near, l.next), (last.next, last.near), "line {line}, step {i}");
                    assert!((near_share(l.inside, 0.5, 0.5) - 0.5).abs() < 0.05, "line {line}, step {i}: {}", l.inside);
                    swaps += 1;
                }
            }
        }
        assert!(others > 20 && swaps > 40, "{others} and {swaps} changes were met");
        let turned = f64::from(turned) / f64::from(steps);
        assert!((0.3..0.7).contains(&turned), "half of the patches are turned: {turned}");
    }

    /// The eight cells around a place hold its nearest patches: against all 125 around it.
    #[test]
    fn eight_cells_are_enough() {
        let kind = rock();
        let shift = kind.shift.unwrap();
        for i in 0..20_000 {
            let at = (unit(hash(IVec3::new(i, 7, -i))) - 0.5) * 200_000.0;
            let home = (at / shift.cell).floor().as_ivec3();
            let mut all: Vec<f32> = (0..125)
                .map(|k| {
                    let cell = home + IVec3::new(k % 5, k / 5 % 5, k / 25) - 2;
                    at.distance((cell.as_vec3() + MIDDLE_FROM + MIDDLE_SPREAD * unit(hash(cell))) * shift.cell)
                })
                .collect();
            all.sort_by(f32::total_cmp);
            let inside = (all[1] - all[0]) / shift.border.min((all[2] - all[0]) / BORDER_END).max(1e-4);
            let l = lookup(&kind, Vec3::Y, at, Vec3::ZERO);
            assert!((l.inside.min(BORDER_END) - inside.min(BORDER_END)).abs() < 0.02 || all[2] - all[0] < 4.0, "{at}: {} and {inside}", l.inside);
        }
    }

    /// The shader reads the next patch only where this says it could be seen.
    #[test]
    fn a_patch_that_is_not_read_would_not_be_seen() {
        for i in 0..=150 {
            let inside = i as f32 / 100.0;
            for h in 0..=20 {
                let near = h as f32 / 20.0;
                if inside + near >= BORDER_END {
                    assert!(near_share(inside, near, 1.0) > 0.999_99, "{inside} {near}");
                }
            }
        }
    }

    #[test]
    fn a_face_is_read_from_the_sides_it_faces() {
        let s = |n: Vec3| shares(n.normalize(), true);
        assert_eq!(s(Vec3::X), Vec3::X);
        assert_eq!(s(Vec3::NEG_Y), Vec3::Y);
        assert_eq!(s(Vec3::new(0.1, 0.2, -1.0)), Vec3::Z);
        assert!(s(Vec3::new(1.0, 1.0, 0.0)).abs_diff_eq(Vec3::new(0.5, 0.5, 0.0), 1e-6));
        assert!((s(Vec3::new(0.7, 0.8, 0.75)).element_sum() - 1.0).abs() < 1e-6);
        assert_eq!(shares(Vec3::X, false), Vec3::Y);
    }

    #[test]
    fn blended_edges_are_laid_by_place_and_glass_and_signs_are_not() {
        let f = ShapeFacts { unlit: false, refracts: false, hair: false, skin: false, eye: false, skinned: false, window: false, no_authored: false, alpha_mode: AlphaMode::Opaque };
        assert!(takes_place(&f));
        assert!(takes_place(&ShapeFacts { alpha_mode: AlphaMode::Blend, ..f }));
        assert!(!takes_place(&ShapeFacts { alpha_mode: AlphaMode::Add, ..f }));
        assert!(!takes_place(&ShapeFacts { unlit: true, ..f }));
        assert!(!takes_place(&ShapeFacts { window: true, alpha_mode: AlphaMode::Blend, ..f }));
        assert!(!takes_place(&ShapeFacts { skinned: true, ..f }));
    }
}
