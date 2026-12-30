//! A worldspace's own distant ground settings, shipped by the mod that changes it
//! (docs/design/generated-lod.md "Settings a mod ships").
//!
//! The game's distant ground files are pictures of the game's own landscape. A mod that
//! rebuilds a worldspace, or makes one larger, has other ground, so beyond the reach of
//! the ground NVForever generates (lodgen.rs) the player would see the game's old hills, or
//! nothing. The mod says in one file how far and how finely its ground is to be generated.
//! Without the file nothing changes.

use crate::lodgen::GenParams;
use bevy::prelude::*;
use nvf_assets::GameData;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Squares (of 4 x 4 cells) round the camera's whose ground is baked at `resolution` when
/// the file gives a `far_resolution`: `--lodgen-radius`'s default [design].
pub const FINE_SQUARES: i32 = 4;
/// `--lodgen-res`'s default.
const DEFAULT_RES: usize = 1024;
/// The mesh step of the far squares, in landscape grid vertices [design].
const FAR_STEP: usize = 4;
/// The largest `radius`: 64 squares are 1,048,576 game units, four times the default reach
/// of distant ground.
const MOST_SQUARES: i32 = 64;

/// A start option's value: as given when it is not its default, else the file's.
fn given<T: PartialEq>(arg: T, default: T, own: Option<T>) -> T {
    match own {
        Some(own) if arg == default => own,
        _ => arg,
    }
}

/// The file, as the mod writes it. Every key can be left out.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct WorldLod {
    /// The finest distant ground within this distance, in game units (`--lod-near-distance`).
    pub near_distance: Option<f32>,
    /// Ground is generated within this many squares of 4 x 4 cells of the camera's
    /// (`--lodgen-radius`); left out, as many as `near_distance` reaches.
    pub radius: Option<i32>,
    /// Texels per side of a square's picture (`--lodgen-res`).
    pub resolution: Option<usize>,
    /// The same for squares more than [`FINE_SQUARES`] away; left out, `resolution`.
    pub far_resolution: Option<usize>,
    /// Whether the game's own distant ground may be drawn where none is generated (yet).
    /// `false`: only a mod's files are.
    pub game_ground: Option<bool>,
    /// Keys this version does not know: named in the log, the rest is used.
    #[serde(flatten)]
    unknown: BTreeMap<String, serde_json::Value>,
}

impl WorldLod {
    /// Where the file of the worldspace with editor ID `world` is, beside the game's own
    /// `lodsettings\<world>.dlodsettings`.
    pub fn path(world: &str) -> String {
        format!("lodsettings\\{}.nvforever.json", world.to_ascii_lowercase())
    }

    /// The settings the mounted files hold for the worldspace with editor ID `world`: the
    /// default (nothing set) without a file. One that cannot be used is a warning and
    /// counts as no file.
    pub fn of(game: &GameData, world: &str) -> WorldLod {
        WorldLod::from_files(|path| game.read(path), world)
    }

    fn from_files(read: impl Fn(&str) -> Option<Vec<u8>>, world: &str) -> WorldLod {
        if world.is_empty() {
            return WorldLod::default();
        }
        let path = WorldLod::path(world);
        let Some(bytes) = read(&path) else { return WorldLod::default() };
        match WorldLod::parse(&bytes) {
            Ok(own) => {
                info!("distant ground of {world}: {}", own.describe(&path));
                own
            }
            Err(e) => {
                warn!("distant ground of {world}: {path} not used: {e}");
                WorldLod::default()
            }
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<WorldLod, String> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let own: WorldLod = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if own.near_distance.is_some_and(|d| !d.is_finite() || d < 0.0) {
            return Err("near_distance: expected 0 or more".into());
        }
        if own.radius.is_some_and(|r| !(0..=MOST_SQUARES).contains(&r)) {
            return Err(format!("radius: expected 0 to {MOST_SQUARES}"));
        }
        for (key, res) in [("resolution", own.resolution), ("far_resolution", own.far_resolution)] {
            if let Some(r) = res {
                crate::lodgen::check_res(r).map_err(|e| format!("{key}: {e}"))?;
            }
        }
        Ok(own)
    }

    /// `--lod-near-distance`, as given (`arg`) or by the file. A start option given
    /// wins over the file: it is the player's own (a tester's) word for this run.
    pub fn near(&self, arg: f32) -> f32 {
        given(arg, crate::lod::LodSettings::default().near, self.near_distance)
    }

    /// The parameters of the near chunks, and of the far ones where they are not the same.
    pub fn params(&self, args: GenParams) -> (GenParams, Option<GenParams>) {
        let near = GenParams { res: given(args.res, DEFAULT_RES, self.resolution), ..args };
        let far = self.far_resolution.filter(|&r| r != near.res && args.res == DEFAULT_RES);
        // Far off, vertices every 512 units are as close as the game's own finest chunks'.
        let far = far.map(|res| GenParams { res, step: near.step.max(FAR_STEP), ..near.clone() });
        (near, far)
    }

    /// The squares ground is generated within: `radius`, else what `near_distance` reaches,
    /// else `--lodgen-radius`.
    pub fn squares(&self, arg: i32) -> i32 {
        let reached = || self.near_distance.map(|d| crate::lod::squares_within(d).min(MOST_SQUARES));
        given(arg, FINE_SQUARES, self.radius.or_else(reached))
    }

    fn describe(&self, path: &str) -> String {
        let mut said = format!("{path}: ");
        for (key, value) in [
            ("near distance", self.near_distance.map(|v| v.to_string())),
            ("radius", self.radius.map(|v| v.to_string())),
            ("resolution", self.resolution.map(|v| v.to_string())),
            ("far resolution", self.far_resolution.map(|v| v.to_string())),
            ("game ground", self.game_ground.map(|v| v.to_string())),
        ] {
            if let Some(v) = value {
                said += &format!("{key} {v}, ");
            }
        }
        said.truncate(said.trim_end_matches([',', ' ', ':']).len());
        if !self.unknown.is_empty() {
            let keys: Vec<&str> = self.unknown.keys().map(String::as_str).collect();
            said += &format!(" (not known here and left out: {})", keys.join(", "));
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn usual() -> GenParams {
        GenParams { res: DEFAULT_RES, step: 2, tile: 682.0 }
    }

    #[test]
    fn the_defaults_are_the_command_lines() {
        let args = nvf_cli::Args::parse_from(["nvforever"]);
        assert_eq!(args.lod_near_distance, crate::lod::LodSettings::default().near);
        assert_eq!((args.lodgen_radius, args.lodgen_res), (FINE_SQUARES, DEFAULT_RES));
    }

    #[test]
    fn without_a_file_nothing_changes() {
        let none = WorldLod::from_files(|_| None, "SomeWorld");
        assert_eq!(none, WorldLod::default());
        assert_eq!((none.near(50_000.0), none.squares(4), none.game_ground), (50_000.0, 4, None));
        let (near, far) = none.params(usual());
        assert_eq!((near.res, near.step), (1024, 2));
        assert!(far.is_none());
    }

    #[test]
    fn a_file_is_for_its_own_world_alone() {
        let data = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(data.path().join("LodSettings")).unwrap();
        std::fs::write(data.path().join("LodSettings/SomeWorld.NVForever.json"), br#"{"near_distance": 250000, "far_resolution": 256, "game_ground": false}"#).unwrap();
        let vfs = fnv_vfs::Vfs::open(data.path(), &[]).unwrap();
        let of = |world: &str| WorldLod::from_files(|p| vfs.read(p).and_then(Result::ok), world);
        let own = of("SOMEWORLD");
        assert_eq!((own.near(50_000.0), own.squares(4), own.game_ground), (250_000.0, 16, Some(false)));
        let (near, far) = own.params(usual());
        assert_eq!((near.res, near.step), (1024, 2));
        assert_eq!(far.map(|f| (f.res, f.step)), Some((256, 4)));
        for other in ["SomeWorldNorth", "Other", ""] {
            assert_eq!(of(other), WorldLod::default(), "{other}");
        }
    }

    #[test]
    fn a_start_option_wins_over_the_file() {
        let own = WorldLod::parse(br#"{"near_distance": 250000, "radius": 9, "resolution": 512, "far_resolution": 128}"#).unwrap();
        assert_eq!((own.near(80_000.0), own.squares(2), own.squares(4)), (80_000.0, 2, 9));
        let (near, far) = own.params(GenParams { res: 64, ..usual() });
        assert_eq!((near.res, far.is_none()), (64, true));
        let (near, far) = own.params(usual());
        assert_eq!((near.res, far.map(|f| f.res)), (512, Some(128)));
    }

    #[test]
    fn a_wrong_file_is_refused_and_a_newer_one_is_read() {
        for bad in ["", "[]", "{", r#"{"near_distance": -1}"#, r#"{"radius": 65}"#, r#"{"radius": -1}"#, r#"{"resolution": 1000}"#, r#"{"far_resolution": 8}"#, r#"{"game_ground": "no"}"#] {
            assert!(WorldLod::parse(bad.as_bytes()).is_err(), "{bad}");
            assert_eq!(WorldLod::from_files(|_| Some(bad.as_bytes().to_vec()), "W"), WorldLod::default());
        }
        let newer = WorldLod::parse(b"\xEF\xBB\xBF{\"radius\": 8, \"rivers\": true}").unwrap();
        assert_eq!(newer.squares(4), 8);
        assert_eq!(newer.describe("f.json"), "f.json: radius 8 (not known here and left out: rivers)");
    }
}
