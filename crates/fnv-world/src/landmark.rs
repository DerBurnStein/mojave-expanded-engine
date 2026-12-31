//! Landmarks: a far group of buildings and lights drawn nearer and smaller, so that a city
//! can be seen across a world larger than what is drawn.
//!
//! Everything here is NVForever's own design [design]; the original game has nothing like
//! it. A mod says what a landmark is made of in one file for each worldspace; without the
//! file nothing changes.
//!
//! ```json
//! { "landmarks": [
//!     { "anchor": [1000, 2000, 300], "radius": 25000, "near": 100000, "far": 150000,
//!       "compress": 0.03, "haze": 100000, "foot": 800,
//!       "models": [ { "model": "meshes\\mycity\\tower_lod.nif", "position": [900, 2100, 280],
//!                     "rotation": [0, 0, 1.57], "scale": 1 } ],
//!       "references": [ "MyCity.esp:000ABC" ] } ] }
//! ```
//!
//! `models` are drawn as they are; `references` are placed objects with the Imposter flag
//! ([`crate::imposter`]), whose scripts and clips run as ever: a city's lights.
//!
//! Up to `far` the group stands where it is, on the distant objects of the same city; as the
//! camera comes from `near` to [`GONE`] of it, it fades over them. Beyond `far` it is seen in
//! its true direction at the size of a city at a shorter, "apparent" distance. That distance
//! still grows with the true one, so the city grows on the whole way to it, without a jump.
//!
//! How far from the camera it is *drawn* then does not change the picture, only what hides
//! it: as far as the sky allows ([`FARTHEST`]), so the distant ground's hills stand in front.

use serde_json::Value;

/// No piece is drawn farther away than this, in game units: the sky's dome, which is opaque,
/// stands at 333,000 or more up to 6 degrees above the horizon (`sky.rs` `DOME_RADIUS`)
/// [observed: `atmosphere.nif`].
pub const FARTHEST: f64 = 325_000.0;

/// The group has faded out at this share of its `near`.
pub const GONE: f64 = 0.85;

/// The group is drawn this much nearer to the camera than it stands, so that it covers the
/// same city's distant objects while it fades over them. Not to be seen: everything of the
/// group moves along its view ray.
const IN_FRONT: f64 = 0.998;

/// One landmark of the file. Distances are the camera's from the anchor, in game units.
#[derive(Clone, Debug, PartialEq)]
pub struct Landmark {
    /// The ground at the middle of the group, in the worldspace's units.
    pub anchor: [f64; 3],
    /// How far its solid pieces reach from the anchor, on the ground. Up to 19,500 with a
    /// `far` of 150,000 there is room for them between the last distant ground and the sky;
    /// a wider group stands before some hills that should hide it.
    pub radius: f64,
    /// Nearer than this the distant objects of the same city take over.
    pub near: f64,
    /// Up to here the group stands in its true place.
    pub far: f64,
    /// How much of the way beyond `far` is still felt: 0 not at all, 1 the true distance.
    pub compress: f64,
    /// No fog on the group is thicker than at this distance.
    pub haze: f64,
    /// Beyond `far` the group rises out of the haze over this height above the anchor.
    pub foot: f64,
    pub models: Vec<Model>,
    /// References with the Imposter flag: a plugin's name, and the FormID in it without the
    /// load order's byte.
    pub references: Vec<(String, u32)>,
}

/// A model of a landmark, placed as a reference is.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The file, under `Data`.
    pub path: String,
    pub position: [f32; 3],
    /// In radians, as a reference stores it ([`crate::transform`]).
    pub rotation: [f32; 3],
    pub scale: f32,
}

/// How a landmark is drawn from one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// A piece at world place `p` is drawn at `scale * p + offset`.
    pub scale: f32,
    pub offset: [f32; 3],
}

impl Landmark {
    /// The camera's distance from the anchor.
    pub fn distance(&self, camera: [f64; 3]) -> f64 {
        (0..3).map(|i| (self.anchor[i] - camera[i]).powi(2)).sum::<f64>().sqrt()
    }

    /// The distance at which a city as large as the group is seen would stand.
    fn apparent(&self, distance: f64) -> f64 {
        distance.min(self.far) + (distance - self.far).max(0.0) * self.compress
    }

    /// How the group is drawn for a camera at `camera`; `None` where it has faded out.
    pub fn drawn(&self, camera: [f64; 3]) -> Option<Drawn> {
        let distance = self.distance(camera);
        if !distance.is_finite() || distance <= self.near * GONE {
            return None;
        }
        let apparent = self.apparent(distance);
        let at = if distance <= self.far {
            distance
        } else {
            // The pieces stand up to `spread` of the anchor's distance before and behind it.
            // So far away that the nearest is not nearer than it truly is, and no farther
            // than the sky allows.
            let spread = self.radius / apparent;
            ((distance - self.radius) / (1.0 - spread)).min(FARTHEST / (1.0 + spread))
        } * IN_FRONT;
        let scale = at / apparent;
        let offset = std::array::from_fn(|i| (camera[i] + (self.anchor[i] - camera[i]) * (at / distance) - self.anchor[i] * scale) as f32);
        Some(Drawn { scale: scale as f32, offset })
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
    let own = Landmark {
        anchor: three(v, "anchor")?,
        radius: number("radius")?,
        near: number("near")?,
        far: number("far")?,
        compress: number("compress")?,
        haze: number("haze")?,
        foot: number("foot")?,
        models: list(v, "models")?.iter().map(model).collect::<Result<_, _>>()?,
        references: list(v, "references")?.iter().map(reference).collect::<Result<_, _>>()?,
    };
    if own.models.is_empty() && own.references.is_empty() {
        return Err("models, references: expected at least one".into());
    }
    if own.near <= 0.0 {
        return Err("near: expected more than 0".into());
    }
    if own.radius < 0.0 || own.radius >= own.near * GONE {
        return Err(format!("radius: expected 0 or more, and less than {GONE} of near"));
    }
    if own.far < own.near || own.far + own.radius > FARTHEST {
        return Err(format!("far: expected near or more, and with radius at most {FARTHEST}"));
    }
    if !(0.0..=1.0).contains(&own.compress) {
        return Err("compress: expected 0 to 1".into());
    }
    if own.haze < own.near {
        return Err("haze: expected near or more".into());
    }
    if own.foot < 0.0 {
        return Err("foot: expected 0 or more".into());
    }
    Ok(own)
}

fn three(v: &Value, key: &str) -> Result<[f64; 3], String> {
    let list: Option<Vec<f64>> = v.get(key).and_then(Value::as_array).and_then(|a| a.iter().map(Value::as_f64).collect());
    list.and_then(|a| a.try_into().ok()).ok_or_else(|| format!("{key}: expected [x, y, z]"))
}

/// A list that may be left out.
fn list<'a>(v: &'a Value, key: &str) -> Result<&'a [Value], String> {
    v.get(key).map_or(Ok(&[]), |l| l.as_array().map(Vec::as_slice).ok_or_else(|| format!("{key}: expected a list")))
}

fn model(v: &Value) -> Result<Model, String> {
    let path = v.get("model").and_then(Value::as_str).filter(|p| !p.is_empty()).ok_or("model: expected a file under Data")?;
    let scale = v.get("scale").and_then(Value::as_f64).filter(|s| *s > 0.0).ok_or_else(|| format!("scale of {path}: expected more than 0"))?;
    Ok(Model { path: path.to_string(), position: three(v, "position")?.map(|v| v as f32), rotation: three(v, "rotation")?.map(|v| v as f32), scale: scale as f32 })
}

fn reference(v: &Value) -> Result<(String, u32), String> {
    let of = |s: &str| {
        let (plugin, id) = s.rsplit_once(':')?;
        Some((plugin.to_string(), u32::from_str_radix(id, 16).ok()?)).filter(|(p, id)| !p.is_empty() && (1..=0x00FF_FFFF).contains(id))
    };
    v.as_str().and_then(of).ok_or_else(|| format!("references: expected \"plugin:FormID\", not {v}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{ "landmarks": [ { "anchor": [40000, -20000, 1500],
        "radius": 20000, "near": 100000, "far": 150000, "compress": 0.03, "haze": 100000,
        "foot": 800, "note": "left alone",
        "models": [ { "model": "meshes\\city\\tower.nif", "position": [39000, -21000, 1400],
                      "rotation": [0, 0, 1.5], "scale": 0.9 } ],
        "references": [ "MadeUp.esm:00ab1", "City: Two.esp:FFFFFF" ] } ] }"#;
    /// A direction with all three parts, of length 1.
    const WAY: [f64; 3] = [0.6, -0.8 * 0.999_687_5, -0.02];

    fn city() -> Landmark {
        parse(FILE.as_bytes()).unwrap().remove(0)
    }

    fn length(v: [f64; 3]) -> f64 {
        v.iter().map(|v| v * v).sum::<f64>().sqrt()
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let n = length(v);
        v.map(|v| v / n)
    }

    /// The place `along` units behind the anchor, seen by [`camera`] (before it: below 0).
    fn behind(c: &Landmark, along: f64) -> [f64; 3] {
        std::array::from_fn(|i| c.anchor[i] + unit(WAY)[i] * along)
    }

    /// The camera from which the anchor is `distance` away.
    fn camera(c: &Landmark, distance: f64) -> [f64; 3] {
        behind(c, -distance)
    }

    /// Where the piece at `p` is drawn, from the camera.
    fn seen(d: &Drawn, p: [f64; 3], from: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| f64::from(d.scale) * p[i] + f64::from(d.offset[i]) - from[i])
    }

    /// Every distance looked at, from the last at which the group is gone.
    fn distances() -> impl Iterator<Item = f64> {
        (0..1_000).map(|step| 85_001.0 + 1_000.0 * f64::from(step))
    }

    #[test]
    fn the_group_covers_the_real_city_and_is_gone_before_it_is_near() {
        let c = city();
        assert_eq!(c.drawn(camera(&c, 84_999.0)), None);
        assert_eq!(c.drawn([f64::NAN, 0.0, 0.0]), None);
        for far in distances().take_while(|&d| d <= c.far) {
            let from = camera(&c, far);
            let d = c.drawn(from).unwrap();
            for along in [-c.radius, 0.0, c.radius] {
                let piece = behind(&c, along);
                let (true_way, drawn) = (std::array::from_fn(|i| piece[i] - from[i]), seen(&d, piece, from));
                assert!((length(drawn) / length(true_way) - 0.998).abs() < 1e-5, "at {far}: {drawn:?}");
                assert!(unit(drawn).iter().zip(unit(true_way)).all(|(a, b)| (a - b).abs() < 1e-5), "at {far}");
            }
        }
    }

    #[test]
    fn the_city_is_in_its_true_direction_and_grows_all_the_way_without_a_jump() {
        let c = city();
        let mut last: Option<f64> = None;
        for far in distances() {
            let from = camera(&c, far);
            let d = c.drawn(from).unwrap();
            let foot = seen(&d, c.anchor, from);
            for (seen, way) in unit(foot).iter().zip(unit(WAY)) {
                assert!((seen - way).abs() < 1e-5, "at {far}: {foot:?}");
            }
            // The angle under which a thing of size 1 at the anchor is seen.
            let size = f64::from(d.scale) / length(foot);
            if let Some(last) = last {
                assert!(size < last && size > last * 0.98, "at {far}");
            }
            last = Some(size);
        }
    }

    #[test]
    fn hills_before_the_city_hide_it_and_the_sky_does_not() {
        let c = city();
        for far in distances() {
            let from = camera(&c, far);
            let d = c.drawn(from).unwrap();
            let nearest = length(seen(&d, behind(&c, -c.radius), from));
            let farthest = length(seen(&d, behind(&c, c.radius), from));
            assert!(farthest <= FARTHEST + 1.0, "at {far}: {farthest}");
            // As far as the nearest piece truly is, or beyond the last distant ground (250,000).
            assert!(nearest >= (far - c.radius).min(250_000.0) * 0.998 - 1.0, "at {far}: {nearest}");
        }
    }

    #[test]
    fn the_file_says_what_the_group_is_made_of() {
        let c = city();
        let tower = Model { path: r"meshes\city\tower.nif".into(), position: [39_000.0, -21_000.0, 1_400.0], rotation: [0.0, 0.0, 1.5], scale: 0.9 };
        assert_eq!(c.models, [tower]);
        assert_eq!(c.references, [("MadeUp.esm".to_string(), 0xAB1), ("City: Two.esp".to_string(), 0x00FF_FFFF)]);
        let start = r#"{ "anchor": [0, 0, 0], "radius": 1, "near": 10, "far": 20, "compress": 0, "haze": 10, "foot": 0"#;
        let file = |rest: &str| parse(format!(r#"{{ "landmarks": [ {start}{rest} }} ] }}"#).as_bytes());
        assert_eq!(file("").unwrap_err(), "landmark 1: models, references: expected at least one");
        assert_eq!(file(r#", "references": 7"#).unwrap_err(), "landmark 1: references: expected a list");
        assert_eq!(file(r#", "references": ["A.esp:1"]"#).unwrap()[0].models, []);
    }

    #[test]
    fn a_file_with_an_error_is_refused_with_the_place_of_it() {
        for (from, to, says) in [
            ("[40000, -20000, 1500]", "[40000, -20000]", "landmark 1: anchor:"),
            ("\"radius\": 20000", "\"radius\": -1", "landmark 1: radius:"),
            ("\"radius\": 20000", "\"radius\": 85000", "landmark 1: radius:"),
            ("\"near\": 100000", "\"near\": 0", "landmark 1: near:"),
            ("\"far\": 150000", "\"far\": 99999", "landmark 1: far:"),
            ("\"far\": 150000", "\"far\": 310000", "landmark 1: far:"),
            ("\"compress\": 0.03", "\"compress\": -0.1", "landmark 1: compress:"),
            ("\"compress\": 0.03", "\"compress\": 1.5", "landmark 1: compress:"),
            ("\"haze\": 100000", "\"haze\": 99999", "landmark 1: haze:"),
            ("\"foot\": 800", "\"foot\": -1", "landmark 1: foot:"),
            ("\"haze\": 100000,", "", "landmark 1: haze:"),
            ("meshes\\\\city\\\\tower.nif", "", "landmark 1: model:"),
            ("[39000, -21000, 1400]", "[39000]", "landmark 1: position:"),
            ("[0, 0, 1.5]", "1.5", "landmark 1: rotation:"),
            ("\"scale\": 0.9", "\"scale\": 0", "landmark 1: scale of meshes"),
            ("MadeUp.esm:00ab1", "00ab1", "landmark 1: references:"),
            ("MadeUp.esm:00ab1", ":00ab1", "landmark 1: references:"),
            ("MadeUp.esm:00ab1", "MadeUp.esm:0", "landmark 1: references:"),
            ("City: Two.esp:FFFFFF", "City: Two.esp:1000000", "landmark 1: references:"),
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
