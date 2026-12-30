//! Landmarks: a far group of imposters ([`crate::imposter`]) drawn nearer and smaller, so
//! that a city can be seen across a world larger than what is drawn.
//!
//! Everything here is NVForever's own design [design]; the original game has nothing like
//! it. A mod says which regions' imposters are landmarks in one file for each worldspace;
//! without the file nothing changes.
//!
//! ```json
//! { "landmarks": [
//!     { "region": "MyCityFromAfar", "anchor": [1000, 2000, 300], "radius": 25000,
//!       "near": 100000, "compress": 0.1, "fog_scale": 1 } ] }
//! ```
//!
//! The camera sees the group in its true direction, at the size of a city that stands at a
//! shorter, "apparent" distance. That distance still grows with the true one, so the city
//! grows on the whole way to it, and at `near` it is the true one: there the real buildings
//! take over without a jump.

use serde_json::Value;

/// No piece is drawn farther away than this, in game units: the moon is drawn at 140,000
/// (`sky.rs`), and what is behind it would show the moon in front.
pub const FARTHEST: f64 = 138_000.0;

/// One landmark of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Landmark {
    /// Editor ID of the region whose imposters are the group.
    pub region: String,
    /// The ground at the middle of the group, in the worldspace's units.
    pub anchor: [f64; 3],
    /// From the anchor to the farthest piece.
    pub radius: f64,
    /// Nearer than this the group is not drawn.
    pub near: f64,
    /// How much of the way beyond `near` is still felt, above 0 up to 1 (the true distance).
    pub compress: f64,
    /// The group's fog is that of its true distance divided by this.
    pub fog_scale: f64,
}

/// How a landmark is drawn from one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// A piece at world place `p` is drawn at `scale * p + offset`.
    pub scale: f32,
    pub offset: [f32; 3],
    /// The distance whose fog the group takes.
    pub fog_distance: f32,
}

impl Landmark {
    /// How the group is drawn for a camera at `camera`; `None` nearer than `near`.
    pub fn drawn(&self, camera: [f64; 3]) -> Option<Drawn> {
        let way: [f64; 3] = std::array::from_fn(|i| self.anchor[i] - camera[i]);
        let distance = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !distance.is_finite() || distance < self.near {
            return None;
        }
        let apparent = self.near + (distance - self.near) * self.compress;
        // The farthest piece stands `radius` behind the anchor, drawn at this scale.
        let at = distance.min(FARTHEST / (1.0 + self.radius / apparent));
        let scale = at / apparent;
        let offset = std::array::from_fn(|i| (camera[i] + way[i] * (at / distance) - self.anchor[i] * scale) as f32);
        Some(Drawn { scale: scale as f32, offset, fog_distance: (distance / self.fog_scale) as f32 })
    }
}

/// Where the file of the worldspace with editor ID `world` is, under `Data`.
pub fn path(world: &str) -> String {
    format!("nvforever\\landmarks\\{}.json", world.to_ascii_lowercase())
}

/// The file's landmarks. An error says which one is wrong; nothing of a file with an error
/// is used. Keys this version does not know are left alone.
pub fn parse(bytes: &[u8]) -> Result<Vec<Landmark>, String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let list = file.get("landmarks").and_then(Value::as_array).ok_or("landmarks: expected a list")?;
    list.iter().enumerate().map(|(i, v)| landmark(v).map_err(|e| format!("landmark {}: {e}", i + 1))).collect()
}

fn landmark(v: &Value) -> Result<Landmark, String> {
    let number = |key: &str| v.get(key).and_then(Value::as_f64).ok_or_else(|| format!("{key}: expected a number"));
    let region = v.get("region").and_then(Value::as_str).filter(|r| !r.is_empty()).ok_or("region: expected an editor ID")?;
    let anchor: Option<Vec<f64>> = v.get("anchor").and_then(Value::as_array).and_then(|a| a.iter().map(Value::as_f64).collect());
    let anchor: [f64; 3] = anchor.and_then(|a| a.try_into().ok()).ok_or("anchor: expected [x, y, z]")?;
    let own = Landmark {
        region: region.to_string(),
        anchor,
        radius: number("radius")?,
        near: number("near")?,
        compress: number("compress")?,
        fog_scale: number("fog_scale")?,
    };
    if own.radius < 0.0 {
        return Err("radius: expected 0 or more".into());
    }
    if own.near <= 0.0 || own.near + own.radius > FARTHEST {
        return Err(format!("near: expected more than 0, and with radius at most {FARTHEST}"));
    }
    if !(own.compress > 0.0 && own.compress <= 1.0) {
        return Err("compress: expected more than 0, at most 1".into());
    }
    if own.fog_scale < 1.0 {
        return Err("fog_scale: expected 1 or more".into());
    }
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{ "landmarks": [ { "region": "MadeUpCity", "anchor": [40000, -20000, 1500],
        "radius": 25000, "near": 100000, "compress": 0.1, "fog_scale": 5, "note": "left alone" } ] }"#;
    /// A direction with all three parts, of length 1.
    const WAY: [f64; 3] = [0.6, -0.8 * 0.999_687_5, -0.02];

    fn city() -> Landmark {
        parse(FILE.as_bytes()).unwrap().remove(0)
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let n = v.iter().map(|v| v * v).sum::<f64>().sqrt();
        v.map(|v| v / n)
    }

    /// The camera from which the anchor is `distance` away.
    fn camera(c: &Landmark, distance: f64) -> [f64; 3] {
        std::array::from_fn(|i| c.anchor[i] - unit(WAY)[i] * distance)
    }

    fn placed(d: &Drawn, p: [f64; 3], from: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| f64::from(d.scale) * p[i] + f64::from(d.offset[i]) - from[i])
    }

    fn length(v: [f64; 3]) -> f64 {
        v.iter().map(|v| v * v).sum::<f64>().sqrt()
    }

    #[test]
    fn the_real_buildings_take_over_at_near_without_a_jump() {
        let c = city();
        assert_eq!(c.drawn(camera(&c, 99_999.0)), None);
        let d = c.drawn(camera(&c, 100_000.5)).unwrap();
        assert!((d.scale - 1.0).abs() < 1e-5, "{d:?}");
        assert!(d.offset.iter().all(|o| o.abs() < 1.0), "{d:?}");
    }

    #[test]
    fn the_city_is_in_its_true_direction_and_grows_all_the_way() {
        let c = city();
        let mut last = 0.0;
        for step in (1..=1000).rev() {
            let far = 100_001.0 + 1_000.0 * f64::from(step);
            let from = camera(&c, far);
            let d = c.drawn(from).unwrap();
            let foot = placed(&d, c.anchor, from);
            for (seen, way) in unit(foot).iter().zip(unit(WAY)) {
                assert!((seen - way).abs() < 1e-5, "at {far}: {foot:?}");
            }
            // The angle under which a thing of size 1 at the anchor is seen.
            let size = f64::from(d.scale) / length(foot);
            assert!(size > last, "at {far}");
            last = size;
            assert!((f64::from(d.fog_distance) - far / 5.0).abs() < 1.0);
        }
        assert!((1.0 / last - 100_100.0).abs() < 50.0, "seen as from {}", 1.0 / last);
    }

    #[test]
    fn the_farthest_piece_stays_in_front_of_the_moon() {
        let c = city();
        for step in 0..1000 {
            let from = camera(&c, 100_001.0 + 1_000.0 * f64::from(step));
            let d = c.drawn(from).unwrap();
            let behind = std::array::from_fn(|i| c.anchor[i] + unit(WAY)[i] * c.radius);
            assert!(length(placed(&d, behind, from)) <= FARTHEST + 1.0);
        }
    }

    #[test]
    fn a_file_with_an_error_is_refused_with_the_place_of_it() {
        for (from, to, says) in [
            ("\"MadeUpCity\"", "\"\"", "landmark 1: region:"),
            ("[40000, -20000, 1500]", "[40000, -20000]", "landmark 1: anchor:"),
            ("\"radius\": 25000", "\"radius\": -1", "landmark 1: radius:"),
            ("\"radius\": 25000", "\"radius\": 50000", "landmark 1: near:"),
            ("\"near\": 100000", "\"near\": 0", "landmark 1: near:"),
            ("\"compress\": 0.1", "\"compress\": 0", "landmark 1: compress:"),
            ("\"compress\": 0.1", "\"compress\": 1.5", "landmark 1: compress:"),
            ("\"fog_scale\": 5", "\"fog_scale\": 0.5", "landmark 1: fog_scale:"),
            ("\"fog_scale\": 5,", "", "landmark 1: fog_scale:"),
        ] {
            let file = FILE.replace(from, to);
            assert_ne!(file, FILE);
            let e = parse(file.as_bytes()).unwrap_err();
            assert!(e.starts_with(says), "{e} for {to}");
        }
        assert!(parse(b"{}").unwrap_err().starts_with("landmarks:"));
        assert_eq!(parse(br#"{"landmarks": []}"#), Ok(Vec::new()));
        assert_eq!(path("SomeWorld"), r"nvforever\landmarks\someworld.json");
    }
}
