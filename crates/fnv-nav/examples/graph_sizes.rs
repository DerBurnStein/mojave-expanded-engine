//! Bytes the parts of the navigation graph take. No game data.
//!
//! cargo run --release -p fnv-nav --example graph_sizes

use fnv_nav::graph::{DoorEdge, EdgeKind, NavMesh, NavTri};
use std::mem::size_of;

fn main() {
    println!("NavTri   {:>4} bytes", size_of::<NavTri>());
    println!("EdgeKind {:>4}", size_of::<EdgeKind>());
    println!("NavMesh  {:>4}", size_of::<NavMesh>());
    println!("DoorEdge {:>4}", size_of::<DoorEdge>());
    // Lists with one entry a triangle beside it: slope, area, the space's list, at least one
    // bucket, and the cuts once an obstacle is known.
    let beside = size_of::<f32>() + 3 * size_of::<u32>() + size_of::<u16>();
    println!("beside each triangle at least {beside}; a million triangles {:.1} MB", (size_of::<NavTri>() + beside) as f64);
}
