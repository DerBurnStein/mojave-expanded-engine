//! Where a worldspace's rivers flow, shipped by the mod that changes them
//! (docs/design/graphics-enhanced.md §3.8.2, "Rivers a mod ships").
//!
//! No record names a flow [design], so the engine carries a table of its own for the
//! game's rivers. A mod that moves a river, or adds one, says in one file which cells flow
//! which way. The file replaces the table for its worldspace; without it nothing changes.
//!
//! ```json
//! { "reaches": [
//!     { "x": [17, 19], "y": [2, 6], "height": -2300, "toward": "S" },
//!     { "x": [17, 20], "y": [0, 1], "height": -2300, "toward": "SW" } ] }
//! ```
//!
//! `x` and `y` are the first and last exterior cell of a rectangle, both included. The
//! first reach that holds a cell wins. An empty list means that no water flows.

use crate::cell_of;
use serde_json::Value;

/// A surface this near a reach's `height`, in game units, belongs to it.
const SAME_SURFACE: f64 = 1.0;
/// The most reaches a file may hold. They are searched once for each water plane made.
const MOST_REACHES: usize = 16_384;
/// The compass names of a file, as steps towards east and north.
const COMPASS: [(&str, (i8, i8)); 8] =
    [("N", (0, 1)), ("NE", (1, 1)), ("E", (1, 0)), ("SE", (1, -1)), ("S", (0, -1)), ("SW", (-1, -1)), ("W", (-1, 0)), ("NW", (-1, 1))];

/// A rectangle of cells whose water at one height flows one way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reach {
    x: (i32, i32),
    y: (i32, i32),
    height: f64,
    toward: (i8, i8),
}

/// The file of one worldspace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RiverFlow {
    reaches: Vec<Reach>,
}

impl RiverFlow {
    /// Where the file of the worldspace with editor ID `world` is, under `Data`.
    pub fn path(world: &str) -> String {
        format!("nvforever\\river-flow\\{}.json", world.to_ascii_lowercase())
    }

    /// The file's content. An error says which reach is wrong; nothing of a file with an
    /// error is used. Keys this version does not know are left alone.
    pub fn parse(bytes: &[u8]) -> Result<RiverFlow, String> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let list = file.get("reaches").and_then(Value::as_array).ok_or("reaches: expected a list")?;
        if list.len() > MOST_REACHES {
            return Err(format!("reaches: {} are more than {MOST_REACHES}", list.len()));
        }
        let reaches = list.iter().enumerate().map(|(i, v)| reach(v).map_err(|e| format!("reach {}: {e}", i + 1)));
        Ok(RiverFlow { reaches: reaches.collect::<Result<_, _>>()? })
    }

    /// Which way water at `height` over the point `x`, `y` flows, as steps towards east
    /// and north (each -1, 0 or 1); `None` where it is still.
    pub fn toward(&self, x: f32, y: f32, height: f32) -> Option<(i8, i8)> {
        if !(x.is_finite() && y.is_finite() && height.is_finite()) {
            return None;
        }
        let (cx, cy) = cell_of(x, y);
        let holds = |r: &&Reach| {
            (r.x.0..=r.x.1).contains(&cx) && (r.y.0..=r.y.1).contains(&cy) && (f64::from(height) - r.height).abs() <= SAME_SURFACE
        };
        self.reaches.iter().find(holds).map(|r| r.toward)
    }

    pub fn len(&self) -> usize {
        self.reaches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.reaches.is_empty()
    }
}

fn reach(v: &Value) -> Result<Reach, String> {
    let height = v.get("height").and_then(Value::as_f64).ok_or("height: expected a number")?;
    let name = v.get("toward").and_then(Value::as_str).unwrap_or_default();
    let toward = COMPASS.iter().find(|(n, _)| *n == name).ok_or("toward: expected N, NE, E, SE, S, SW, W or NW")?.1;
    Ok(Reach { x: cells(v, "x")?, y: cells(v, "y")?, height, toward })
}

/// The first and last cell under `key`.
fn cells(v: &Value, key: &str) -> Result<(i32, i32), String> {
    let cell = |v: &Value| v.as_i64().and_then(|n| i32::try_from(n).ok());
    match v.get(key).and_then(Value::as_array).map(Vec::as_slice) {
        Some([first, last]) => cell(first).zip(cell(last)).filter(|(first, last)| first <= last),
        _ => None,
    }
    .ok_or_else(|| format!("{key}: expected the first and the last cell, such as [3, 5]"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CELL_SIZE;

    const FILE: &str = r#"{ "note": "left alone", "reaches": [
        { "x": [-2, -1], "y": [0, 3], "height": 120.5, "toward": "SW" },
        { "x": [-2, 4], "y": [0, 3], "height": 120.5, "toward": "E" },
        { "x": [-2, 4], "y": [0, 3], "height": 900, "toward": "N", "later": 1 } ] }"#;

    fn at(flow: &RiverFlow, x: i32, y: i32, height: f32) -> Option<(i8, i8)> {
        flow.toward((x as f32 + 0.5) * CELL_SIZE, (y as f32 + 0.5) * CELL_SIZE, height)
    }

    #[test]
    fn the_first_reach_with_the_cell_and_the_height_wins() {
        let flow = RiverFlow::parse(FILE.as_bytes()).unwrap();
        assert_eq!(flow.len(), 3);
        assert_eq!(at(&flow, -2, 0, 120.5), Some((-1, -1)));
        assert_eq!(at(&flow, -1, 3, 121.5), Some((-1, -1)));
        assert_eq!(at(&flow, 0, 3, 120.0), Some((1, 0)));
        assert_eq!(at(&flow, -2, 0, 900.0), Some((0, 1)));
        // Just west of x = 0 is cell -1, not cell 0.
        assert_eq!(flow.toward(-0.5, 10.0, 120.5), Some((-1, -1)));
    }

    #[test]
    fn water_outside_every_reach_is_still() {
        let flow = RiverFlow::parse(FILE.as_bytes()).unwrap();
        for (x, y, height) in [(-3, 0, 120.5), (5, 0, 120.5), (0, -1, 120.5), (0, 4, 120.5), (0, 0, 122.0), (0, 0, 500.0)] {
            assert_eq!(at(&flow, x, y, height), None, "({x}, {y}) at {height}");
        }
        assert_eq!(flow.toward(f32::NAN, 0.0, 120.5), None);
        assert_eq!(flow.toward(0.0, 0.0, f32::INFINITY), None);
        let none = RiverFlow::parse(br#"{"reaches": []}"#).unwrap();
        assert!(none.is_empty());
        assert_eq!(at(&none, 0, 0, 120.5), None);
    }

    #[test]
    fn every_compass_name_has_its_own_direction() {
        let mut seen = std::collections::BTreeSet::new();
        for (name, toward) in COMPASS {
            let file = format!(r#"{{"reaches": [{{"x": [0, 0], "y": [0, 0], "height": 0, "toward": "{name}"}}]}}"#);
            let flow = RiverFlow::parse(file.as_bytes()).unwrap();
            assert_eq!(at(&flow, 0, 0, 0.0), Some(toward));
            assert_eq!((toward.1 == 1, toward.1 == -1), (name.starts_with('N'), name.starts_with('S')));
            assert_eq!((toward.0 == 1, toward.0 == -1), (name.ends_with('E'), name.ends_with('W')));
            seen.insert(toward);
        }
        assert_eq!(seen.len(), 8);
    }

    #[test]
    fn a_file_with_an_error_is_refused_with_the_place_of_it() {
        let good = r#"{"x": [0, 1], "y": [0, 1], "height": 0, "toward": "S"}"#;
        for (reach, says) in [
            (r#"{"x": [1, 0], "y": [0, 1], "height": 0, "toward": "S"}"#, "reach 2: x:"),
            (r#"{"x": [0, 1], "y": [0], "height": 0, "toward": "S"}"#, "reach 2: y:"),
            (r#"{"x": [0, 1], "y": [0, 1.5], "height": 0, "toward": "S"}"#, "reach 2: y:"),
            (r#"{"x": [0, 9999999999], "y": [0, 1], "height": 0, "toward": "S"}"#, "reach 2: x:"),
            (r#"{"x": [0, 1], "y": [0, 1], "toward": "S"}"#, "reach 2: height:"),
            (r#"{"x": [0, 1], "y": [0, 1], "height": 0, "toward": "south"}"#, "reach 2: toward:"),
            (r#"{"x": [0, 1], "y": [0, 1], "height": 0}"#, "reach 2: toward:"),
        ] {
            let e = RiverFlow::parse(format!(r#"{{"reaches": [{good}, {reach}]}}"#).as_bytes()).unwrap_err();
            assert!(e.starts_with(says), "{e} for {reach}");
        }
        assert!(RiverFlow::parse(b"{}").unwrap_err().starts_with("reaches:"));
        assert!(RiverFlow::parse(b"not json").is_err());
        let many = vec![good; MOST_REACHES + 1].join(",");
        assert!(RiverFlow::parse(format!(r#"{{"reaches": [{many}]}}"#).as_bytes()).unwrap_err().contains("more than"));
    }

    #[test]
    fn a_byte_order_mark_does_no_harm_and_the_path_is_in_lower_case() {
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(FILE.as_bytes());
        assert_eq!(RiverFlow::parse(&bytes), RiverFlow::parse(FILE.as_bytes()));
        assert_eq!(RiverFlow::path("SomeWorld"), r"nvforever\river-flow\someworld.json");
    }

    #[test]
    fn the_file_is_found_loose_whatever_its_case() {
        let data = std::env::temp_dir().join(format!("fnv-world-river-flow-{}", std::process::id()));
        let dir = data.join("NVForever").join("River-Flow");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SomeWorld.json"), FILE).unwrap();
        let vfs = fnv_vfs::Vfs::open(&data, &[]).unwrap();
        let read = vfs.read(&RiverFlow::path("SOMEWORLD")).map(|b| b.unwrap());
        std::fs::remove_dir_all(&data).unwrap();
        assert_eq!(RiverFlow::parse(&read.unwrap()).unwrap().len(), 3);
    }
}
