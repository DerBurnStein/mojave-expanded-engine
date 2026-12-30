//! Bytes a placed reference takes in the tables of the simulation, and in a save once it has
//! only been moved. No game data.
//!
//! cargo run --release -p fnv-sim --example ref_sizes

use fnv_sim::refs::{PlacedRef, Primitive};
use fnv_sim::world::RefState;
use fnv_sim::FormId;
use std::mem::size_of;

fn main() {
    println!("PlacedRef             {:>5} bytes", size_of::<PlacedRef>());
    println!("  Option<PlacedRef>   {:>5}", size_of::<Option<PlacedRef>>());
    println!("  Option<FormId>      {:>5}", size_of::<Option<FormId>>());
    println!("  Option<f32>         {:>5}", size_of::<Option<f32>>());
    println!("  Option<String>      {:>5}", size_of::<Option<String>>());
    println!("  Option<Primitive>   {:>5}", size_of::<Option<Primitive>>());
    println!("RefState              {:>5}", size_of::<RefState>());

    // A tin can that was kicked: only its place differs from the plugin's.
    let id = |v: u32| serde_json::to_value(FormId(v)).unwrap();
    let state = serde_json::json!({
        "base": id(0x0100_0801), "cell": id(0x0100_0802),
        "pos": [-70_123.44f32, 3_456.789f32, 8_123.457f32], "rot": [0.123_456_7f32, -1.234_567f32, 3.012_345f32],
        "enabled": true, "deleted": false, "count": 1, "open": false,
    });
    let state: RefState = serde_json::from_value(state).expect("a moved reference's state");
    let text = serde_json::to_string(&state).unwrap();
    println!("a moved item in JSON  {:>5} bytes (without its key): {text}", text.len());
}
