//! Holds the graph that the game builds on every core against the one built one triangle after
//! the other, on a real load order, and says how long each takes. Nothing is written.
//!
//! cargo run --release -p fnv-nav --features plain-graph --example graph_check -- <schema folder> <plugin file>... [--fast]
//!
//! `--fast` leaves out the comparison.

use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_nav::{graph::NavGraph, NavRecords};
use fnv_world::WorldIndex;
use std::time::Instant;

fn main() {
    let (flags, paths): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let schema = Schema::load_dir(std::path::Path::new(&paths[0])).expect("the schema folder");
    let secs = |t: Instant| t.elapsed().as_secs_f64();
    let t = Instant::now();
    let plugins: Vec<Plugin> = paths[1..].iter().map(|p| Plugin::open(p).expect("a plugin")).collect();
    let lo = LoadOrder::new(&plugins).expect("a load order");
    println!("plugins {:.2} s", secs(t));
    let t = Instant::now();
    let ix = WorldIndex::build(&lo, &schema);
    println!("index {:.2} s", secs(t));
    let t = Instant::now();
    let records = NavRecords::read_for_graph(&lo);
    println!("{} navmeshes read {:.2} s", records.navmeshes.len(), secs(t));
    let t = Instant::now();
    let graph = NavGraph::build(&lo, &schema, &ix, &records);
    println!("graph of {} triangles built {:.2} s", graph.tris.len(), secs(t));
    let t = Instant::now();
    drop(records);
    println!("records dropped {:.2} s", secs(t));
    if flags.iter().any(|f| f == "--fast") {
        return;
    }
    let t = Instant::now();
    let records = NavRecords::read(&lo);
    println!("read with grids {:.2} s", secs(t));
    let t = Instant::now();
    let plain = NavGraph::build_plainly(&lo, &schema, &ix, &records);
    println!("the plain graph built {:.2} s", secs(t));
    match graph.difference(&plain) {
        None => println!("the same graph, {} areas", graph.area_space.len()),
        Some(what) => {
            println!("NOT the same: {what}");
            std::process::exit(1);
        }
    }
}
