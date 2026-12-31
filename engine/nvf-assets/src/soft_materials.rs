//! Materials that let light in or through, other than skin: leaves, cloth, paper, wax, marble,
//! fruit, meat, bare hide, cactus (`NVF_SOFT_MATERIALS=1`, read once at the start; off by
//! default until its look is settled; Physical lighting only) [design,
//! docs/design/graphics-enhanced.md §3.26 "Soft materials"].
//!
//! Which shape is of which material is told by its diffuse picture's path, from a table of plain
//! text: `soft_materials.txt` beside this file, and after it `textures\pbr\soft_materials.txt` of
//! the game's data where a mod has one. The shading is nvforever's `soft_materials.wesl`.
//!
//! A material's numbers travel in fields of [`StandardMaterial`] that Bevy reads only for
//! specular transmission, which no NIF surface has ([`SoftMaterial::apply`]).

use bevy::prelude::*;
use std::sync::OnceLock;

/// The environment variable of the switch ([`start`]).
pub const ENV: &str = "NVF_SOFT_MATERIALS";

/// The shader def of a soft shape's main pass (vendored `pbr_functions.wesl`, under
/// `NVF_LIGHTS_PHYSICAL`; nvforever `soft_materials.wesl`).
pub const DEF: &str = "NVF_SOFT_MATERIAL";

/// A mod's own lines, in the game's data.
pub const MOD_FILE: &str = r"textures\pbr\soft_materials.txt";

const TABLE: &str = include_str!("soft_materials.txt");

/// How a material lets light in or through (`soft_materials.wesl` `NVF_SOFT_*`: the number is
/// the kind there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftKind {
    /// A thin sheet: light from behind it.
    Sheet = 1,
    /// Leaves painted on cards, lying every way.
    Leaves = 2,
    /// A thick body: a softer turn from light to shade.
    Body = 3,
}

/// One material of the table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftMaterial {
    pub kind: SoftKind,
    /// Sheet, leaves: the share of light a clean piece lets through. Body: how far light gets
    /// in it, mm.
    pub colour: [f32; 3],
    /// Sheet, leaves: the share a clean piece sends back. Body: the radius of its parts, mm.
    pub size: f32,
    /// Sheet, leaves: how strongly pigment holds light back.
    pub power: f32,
    /// Sheet: the part of the light through it that keeps to its direction.
    pub forward: f32,
}

impl SoftMaterial {
    /// Write the numbers where `nvf_soft_prepare` reads them.
    pub fn apply(&self, material: &mut StandardMaterial) {
        let [r, g, b] = self.colour;
        material.attenuation_color = Color::linear_rgba(r, g, b, self.forward);
        material.attenuation_distance = self.kind as u32 as f32;
        material.thickness = self.size;
        material.ior = self.power;
    }
}

/// Which shapes of a picture a line is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shapes {
    All,
    /// With holes or see-through parts.
    Cut,
    Solid,
}

#[derive(Debug, PartialEq)]
struct Picture {
    /// The material's place in [`SoftTable::materials`]; `None` for none.
    material: Option<usize>,
    shapes: Shapes,
    words: String,
}

/// The table: materials by name and the pictures they are on.
#[derive(Debug, Default, PartialEq)]
pub struct SoftTable {
    materials: Vec<(String, SoftMaterial)>,
    pictures: Vec<Picture>,
}

/// A path as the table has it: lower case, back slashes, from below `textures`.
fn fold(path: &str) -> String {
    let path = path.trim().to_ascii_lowercase().replace('/', "\\");
    path.strip_prefix("textures\\").map(str::to_owned).unwrap_or(path)
}

impl SoftTable {
    /// Add the lines of `text` after those already here. What a line has wrong is told in the
    /// notes returned (its number and why) and the line is left out.
    pub fn read(&mut self, text: &str) -> Vec<String> {
        let mut notes = Vec::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if let Err(why) = self.line(line) {
                notes.push(format!("line {}: {why}", at + 1));
            }
        }
        notes
    }

    fn line(&mut self, line: &str) -> Result<(), String> {
        let (word, rest) = line.split_once(char::is_whitespace).ok_or("no fields")?;
        let rest = rest.trim();
        if word == "picture" {
            let mut fields = rest.splitn(2, char::is_whitespace);
            let name = fields.next().unwrap_or("");
            let (shapes, words) = fields.next().unwrap_or("").trim().split_once(char::is_whitespace).ok_or("a picture needs a material, cut, solid or all, and words")?;
            let shapes = match shapes {
                "all" => Shapes::All,
                "cut" => Shapes::Cut,
                "solid" => Shapes::Solid,
                other => return Err(format!("`{other}` is not cut, solid or all")),
            };
            let words = fold(words);
            if words.is_empty() {
                return Err("no words of the picture's path".into());
            }
            let material = match name {
                "none" => None,
                name => Some(self.materials.iter().position(|(n, _)| n == name).ok_or_else(|| format!("no material `{name}` above it"))?),
            };
            self.pictures.push(Picture { material, shapes, words });
            return Ok(());
        }
        let mut fields = rest.split_whitespace();
        let name = fields.next().unwrap_or("").to_owned();
        let numbers = fields.map(|f| f.parse::<f32>().ok().filter(|x| x.is_finite() && *x >= 0.0)).collect::<Option<Vec<_>>>().ok_or("a field is not a number of 0 or more")?;
        let material = match (word, numbers.as_slice()) {
            ("sheet", &[r, g, b, size, power, forward]) => SoftMaterial { kind: SoftKind::Sheet, colour: [r, g, b], size, power, forward },
            ("leaves", &[r, g, b, size, power]) => SoftMaterial { kind: SoftKind::Leaves, colour: [r, g, b], size, power, forward: 0.0 },
            ("body", &[r, g, b, size]) => SoftMaterial { kind: SoftKind::Body, colour: [r, g, b], size, power: 1.0, forward: 0.0 },
            ("sheet" | "leaves" | "body", _) => return Err(format!("{} numbers are not what a {word} has", numbers.len())),
            (other, _) => return Err(format!("`{other}` is not sheet, leaves, body or picture")),
        };
        if material.size <= 0.0 {
            return Err("the size is 0".into());
        }
        if material.kind != SoftKind::Body && material.colour.iter().any(|c| c + material.size > 1.0) {
            return Err("more light comes out than falls in".into());
        }
        if material.forward > 1.0 {
            return Err("the part that keeps to the light's direction is over 1".into());
        }
        match self.materials.iter_mut().find(|(n, _)| *n == name) {
            Some(known) => known.1 = material,
            None => self.materials.push((name, material)),
        }
        Ok(())
    }

    /// The material of a shape with the diffuse picture `path`, `cut` where it has holes or
    /// see-through parts: the last line that fits.
    pub fn find(&self, path: &str, cut: bool) -> Option<SoftMaterial> {
        let path = fold(path);
        let line = self.pictures.iter().rev().find(|p| (p.shapes == Shapes::All || (p.shapes == Shapes::Cut) == cut) && path.contains(&p.words))?;
        line.material.map(|m| self.materials[m].1)
    }

    /// The material named `name`.
    pub fn material(&self, name: &str) -> Option<SoftMaterial> {
        self.materials.iter().find(|(n, _)| n == name).map(|(_, m)| *m)
    }
}

/// The built-in table with the lines `more` after it, and the notes on those.
fn table(more: Option<&str>) -> (SoftTable, Vec<String>) {
    let mut table = SoftTable::default();
    for note in table.read(TABLE) {
        error!("soft materials: the built-in table, {note}");
    }
    let notes = more.map(|text| table.read(text)).unwrap_or_default();
    (table, notes)
}

static RUN: OnceLock<SoftTable> = OnceLock::new();

/// Whether the switch asks for it.
fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Turn soft materials on for this run where `NVF_SOFT_MATERIALS=1` asks and the run has
/// Physical lighting ([`crate::authored::set_physical_pbr`] before it), `read` giving a file of
/// the game's data. To be called once, before the first material is made. Whether they are on.
pub fn start(read: impl Fn(&str) -> Option<Vec<u8>>) -> bool {
    if !asked(std::env::var(ENV).ok().as_deref()) {
        return false;
    }
    if !crate::authored::physical_pbr() {
        warn!("soft materials: off, they need Physical lighting ({ENV}=1)");
        return false;
    }
    let more = read(MOD_FILE).map(|b| String::from_utf8_lossy(&b).into_owned());
    let (table, notes) = table(more.as_deref());
    for note in notes {
        warn!("soft materials: {MOD_FILE}, {note}");
    }
    info!("soft materials: on, {} material(s) on {} group(s) of pictures ({ENV}=1)", table.materials.len(), table.pictures.len());
    RUN.set(table).is_ok()
}

/// Whether this run has soft materials.
pub fn enabled() -> bool {
    RUN.get().is_some()
}

/// The soft material of a shape (`None` in a run without them): `path` its diffuse picture,
/// `alpha_mode` as it is drawn. Added and multiplied shapes are light or shade, not a surface.
pub fn of_shape(path: Option<&str>, alpha_mode: AlphaMode) -> Option<SoftMaterial> {
    in_table(RUN.get()?, path, alpha_mode)
}

fn in_table(table: &SoftTable, path: Option<&str>, alpha_mode: AlphaMode) -> Option<SoftMaterial> {
    let cut = match alpha_mode {
        AlphaMode::Opaque => false,
        AlphaMode::Mask(_) | AlphaMode::Blend | AlphaMode::AlphaToCoverage => true,
        AlphaMode::Premultiplied | AlphaMode::Add | AlphaMode::Multiply => return None,
    };
    table.find(path?, cut)
}

/// The material of the leaves of a tree of the engine's own making (nvforever tree.rs), by their
/// picture; the table's `leaf` where no line names it. `None` in a run without soft materials.
pub fn of_tree_leaves(path: &str) -> Option<SoftMaterial> {
    leaves(RUN.get()?, path)
}

/// Those of a tree drawn as one card far away: what its crown holds back on the way through,
/// worked out by the way for each leaf near by (`nvf_soft_crown_left`), is a fixed share.
pub fn of_far_tree(path: &str) -> Option<SoftMaterial> {
    leaves(RUN.get()?, path).map(|m| SoftMaterial { colour: m.colour.map(|c| c * FAR_CROWN), ..m })
}

/// The mean of `nvf_soft_crown_left` over the leaves a viewer sees of a round crown: 0.68 with
/// the light behind it to 0.73 with the light beside the viewer.
const FAR_CROWN: f32 = 0.7;

fn leaves(table: &SoftTable, path: &str) -> Option<SoftMaterial> {
    let named = table.find(path, true).filter(|m| m.kind == SoftKind::Leaves);
    named.or_else(|| table.material("leaf")).filter(|m| m.kind == SoftKind::Leaves)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_table_has_no_wrong_line() {
        let mut table = SoftTable::default();
        assert_eq!(table.read(TABLE), Vec::<String>::new());
        // Every line is in it: none is left out, and none takes the place of an earlier one.
        let lines = |picture: bool| TABLE.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#') && l.starts_with("picture ") == picture).count();
        assert_eq!((table.materials.len(), table.pictures.len()), (lines(false), lines(true)));
        assert_eq!(table.find(r"textures\clutter\lights\floorlamp01.dds", false).map(|m| m.kind), Some(SoftKind::Sheet), "a lamp's shade");
        for (name, m) in &table.materials {
            assert!(m.kind == SoftKind::Body || m.colour.iter().all(|c| c + m.size <= 1.0), "{name}");
            assert!(m.kind != SoftKind::Body || m.colour[0] >= m.colour[2], "{name}: blue goes no farther than red");
        }
        // Each is on some picture, but for wax, which a mod's own candles can ask for.
        for (i, (name, _)) in table.materials.iter().enumerate() {
            assert_eq!(table.pictures.iter().any(|p| p.material == Some(i)), name != "wax", "{name}");
        }
    }

    /// The bodies measured by Jensen et al. 2001 (table 1): 1 / sqrt(3 a (a + s')), one over mm.
    #[test]
    fn the_measured_lengths_are_those_of_the_paper() {
        let (table, _) = table(None);
        for (name, s, a) in [
            ("marble", [2.19f32, 2.62, 3.00], [0.0021f32, 0.0041, 0.0071]),
            ("fruit", [2.29, 2.39, 1.97], [0.0030, 0.0034, 0.046]),
            ("root", [0.68, 0.70, 0.55], [0.0024, 0.0090, 0.12]),
            ("meat", [0.15, 0.21, 0.38], [0.015, 0.077, 0.19]),
            ("hide", [1.09, 1.59, 1.79], [0.013, 0.070, 0.145]),
            ("ghoul", [0.74, 0.88, 1.01], [0.032, 0.17, 0.48]),
            ("wax", [2.55, 3.21, 3.77], [0.0011, 0.0024, 0.014]),
        ] {
            let m = table.material(name).unwrap();
            for k in 0..3 {
                let length = 1.0 / (3.0 * a[k] * (a[k] + s[k])).sqrt();
                assert!((length - m.colour[k]).abs() < 0.01, "{name} {k}: {length} and {}", m.colour[k]);
            }
        }
    }

    #[test]
    fn the_last_line_that_fits_counts() {
        let mut table = SoftTable::default();
        let notes = table.read(
            "sheet cloth 0.3 0.3 0.3 0.6 1.7 0.2 # a flag\n\
             body wax 9 6 3 20\n\
             picture cloth all made\\flags\\\n\
             picture none all pole\n\
             picture wax solid made\\Flags/candle\n",
        );
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(table.find(r"textures\made\flags\red.dds", true).unwrap().kind, SoftKind::Sheet);
        assert_eq!(table.find(r"Made/Flags/Pole.dds", false), None);
        assert_eq!(table.find(r"made\flags\candle.dds", false).unwrap().kind, SoftKind::Body);
        assert_eq!(table.find(r"made\flags\candle.dds", true).unwrap().kind, SoftKind::Sheet, "a cut shape is not the solid line's");
        assert_eq!(table.find(r"made\stone.dds", false), None);
        // A mod's lines come after: a material again, and a picture of its own.
        assert!(table.read("sheet cloth 0.1 0.1 0.1 0.6 1.7 0\npicture none all red.dds").is_empty());
        assert_eq!(table.find(r"made\flags\red.dds", true), None);
        assert_eq!(table.find(r"made\flags\blue.dds", true).unwrap().colour, [0.1; 3]);
    }

    #[test]
    fn a_wrong_line_is_left_out_and_told() {
        let mut table = SoftTable::default();
        let notes = table.read(
            "sheet bright 0.7 0.7 0.7 0.6 1 0\n\
             body thin 1 1 1 0\n\
             body wide 1 1 1\n\
             body odd 1 x 1 3\n\
             glass pane 1 1 1 1\n\
             picture nobody all red\n\
             picture none some red\n\
             picture none all\n",
        );
        assert_eq!(notes.len(), 8, "{notes:?}");
        assert!(notes[0].starts_with("line 1: more light"), "{}", notes[0]);
        assert_eq!(table, SoftTable::default());
    }

    #[test]
    fn the_numbers_lie_where_the_shader_reads_them() {
        let mut m = StandardMaterial::default();
        SoftMaterial { kind: SoftKind::Leaves, colour: [0.1, 0.2, 0.3], size: 0.5, power: 1.7, forward: 0.4 }.apply(&mut m);
        assert_eq!(m.attenuation_color.to_linear().to_f32_array(), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!((m.attenuation_distance, m.thickness, m.ior), (2.0, 0.5, 1.7));
        assert_eq!((m.specular_transmission, m.diffuse_transmission), (0.0, 0.0), "no transmission of Bevy's own");
    }

    #[test]
    fn light_and_shade_drawn_over_a_scene_are_no_material() {
        let (table, _) = table(None);
        let path = Some(r"textures\clutter\flags\made_up.dds");
        assert!(in_table(&table, path, AlphaMode::Opaque).is_some());
        assert!(in_table(&table, path, AlphaMode::Mask(0.5)).is_some());
        for mode in [AlphaMode::Add, AlphaMode::Multiply, AlphaMode::Premultiplied] {
            assert_eq!(in_table(&table, path, mode), None, "{mode:?}");
        }
        assert_eq!(in_table(&table, None, AlphaMode::Opaque), None);
    }

    /// A mutant's skin and not its armour, a pack animal's and not its pack.
    #[test]
    fn creatures_have_their_skin_and_not_their_gear() {
        let (table, _) = table(None);
        let of = |path: &str| table.find(path, false);
        for skin in [r"smspinebreaker\sm_1_d_1024_d.dds", r"smspinebreaker\sm3d1024_d.dds", r"smspinebreaker\nightkin.dds", r"smbehemoth\smbehemoth.dds", r"deathclaw\deathclaw_baby.dds"] {
            assert_eq!(of(&format!(r"textures\creatures\{skin}")), table.material("thickhide"), "{skin}");
        }
        for skin in [r"gecko\gecko_d.dds", r"brahmin\brahmin.dds", r"molerat\molerat.dds", r"centaur\centaurevol_d.dds"] {
            assert_eq!(of(&format!(r"textures\creatures\{skin}")), table.material("hide"), "{skin}");
        }
        for skin in [r"ghoulferal\ghoulferal.dds", r"ghoulferal\ghoulvariation.dds", r"glowingone\glowingone.dds"] {
            assert_eq!(of(&format!(r"textures\creatures\{skin}")), table.material("ghoul"), "{skin}");
        }
        for other in [
            r"smspinebreaker\sm_headgear_d.dds",
            r"smspinebreaker\spinearmor_d.dds",
            r"smspinebreaker\nightkinleader.dds",
            r"smspinebreaker\supermutantpants.dds",
            r"smbehemoth\smbehemotharmor.dds",
            r"deathclaw\enclaveaddon.dds",
            r"packbrahmin\packbrahmin.dds",
            r"brahmin\brahminwaterskins.dds",
            r"molerat\moleratwhiskers.dds",
            r"ghoulferal\ghoulshirt.dds",
            r"dog\dog.dds",
        ] {
            assert_eq!(of(&format!(r"textures\creatures\{other}")), None, "{other}");
        }
    }

    #[test]
    fn every_tree_has_leaves() {
        let (mut table, _) = table(None);
        assert_eq!(leaves(&table, r"textures\trees\leaves\made_up.dds"), table.material("leaf"));
        assert_eq!(leaves(&table, r"textures\trees\billboards\wastelandshrub09.dds"), table.material("scrub"));
        // The table's `none` or another kind: a tree's leaves are leaves all the same, as the
        // whole run has one pipeline for them.
        table.read("picture none all made_up\npicture cloth all odd");
        assert_eq!(leaves(&table, r"trees\leaves\made_up.dds"), table.material("leaf"));
        assert_eq!(leaves(&table, r"trees\leaves\odd.dds"), table.material("leaf"));
    }

    #[test]
    fn only_a_one_turns_it_on() {
        assert!(asked(Some("1")) && asked(Some(" 1 ")));
        for no in [None, Some(""), Some("0"), Some("yes")] {
            assert!(!asked(no), "{no:?}");
        }
        assert!(!enabled() && of_shape(Some(r"clutter\flags\a.dds"), AlphaMode::Opaque).is_none());
        assert!(of_tree_leaves("a").is_none() && of_far_tree("a").is_none());
    }
}
