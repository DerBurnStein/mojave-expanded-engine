//! Small made-up meshes only: a bumpy ball with a texture seam, and flat sheets.

use super::*;
use bevy::asset::RenderAssetUsages;

const RULES: Rules = Rules { keeps: 0.0 };

/// A ball of radius 100 with bumps, its seam doubled as a texture needs it, with a tangent
/// and a colour a vertex.
fn ball(rings: u32, sides: u32) -> Mesh {
    use std::f32::consts::{PI, TAU};
    let (mut positions, mut normals, mut uvs, mut tangents, mut colours, mut indices) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    for r in 0..=rings {
        for s in 0..=sides {
            let a = PI * r as f32 / rings as f32;
            // The last column stands exactly where the first does.
            let b = TAU * (s % sides) as f32 / sides as f32;
            let n = [a.sin() * b.cos(), a.sin() * b.sin(), a.cos()];
            let d = 100.0 + 4.0 * (5.0 * b).sin() * (4.0 * a).sin();
            positions.push(n.map(|v| v * d));
            normals.push(n);
            uvs.push([s as f32 / sides as f32, r as f32 / rings as f32]);
            tangents.push([-b.sin(), b.cos(), 0.0, 1.0]);
            colours.push([1.0f32, 1.0, 1.0, 1.0]);
        }
    }
    let w = sides + 1;
    for r in 0..rings {
        for s in 0..sides {
            let i = r * w + s;
            if r > 0 {
                indices.extend([i, i + w, i + 1]);
            }
            if r + 1 < rings {
                indices.extend([i + 1, i + w, i + w + 1]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
        .with_inserted_indices(Indices::U32(indices))
}

/// A flat square of `side` by `side` squares, with positions alone and short indices.
pub(crate) fn sheet(side: u16) -> Mesh {
    let (mut positions, mut indices) = (vec![], vec![]);
    for y in 0..=side {
        for x in 0..=side {
            positions.push([f32::from(x), f32::from(y), 0.0]);
        }
    }
    let w = side + 1;
    for y in 0..side {
        for x in 0..side {
            let i = y * w + x;
            indices.extend([i, i + 1, i + w, i + 1, i + w + 1, i + w]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U16(indices))
}

fn triangles(m: &Mesh) -> usize {
    m.indices().unwrap().len() / 3
}

/// Each vertex as the bits of all its attributes, side by side.
fn vertices(m: &Mesh) -> Vec<Vec<u8>> {
    let mut out = vec![Vec::new(); m.count_vertices()];
    for (_, values) in m.attributes() {
        let bytes = values.get_bytes();
        let one = bytes.len() / values.len();
        for (v, b) in out.iter_mut().zip(bytes.chunks(one)) {
            v.extend_from_slice(b);
        }
    }
    out
}

#[test]
fn levels_get_smaller_and_errors_never_fall() {
    let m = ball(48, 96);
    let made = make(&m, RULES).unwrap();
    assert!(made.coarser.len() >= 3, "{} levels", made.coarser.len());
    assert_eq!(made.triangles as usize, triangles(&m));
    let (mut before, mut error) = (triangles(&m), 0.0);
    for (level, e) in &made.coarser {
        assert!((triangles(level) as f32) <= before as f32 * WORTH);
        assert!(*e >= error && *e <= MOST_ERROR * 230.0);
        (before, error) = (triangles(level), *e);
    }
    assert!(made.radius > 95.0 && made.radius < 110.0, "{}", made.radius);
    assert!(made.centre.length() < 5.0);
}

/// A level draws with the same pipeline as the full mesh, and each of its vertices is one of
/// the full mesh's, whole; none is there unused.
#[test]
fn a_level_is_made_of_the_full_meshs_vertices() {
    let m = ball(24, 48);
    let all: std::collections::HashSet<Vec<u8>> = vertices(&m).into_iter().collect();
    let layout = |m: &Mesh| m.attributes().map(|(a, v)| (a.id, a.format, bevy::mesh::VertexFormat::from(v))).collect::<Vec<_>>();
    for (level, _) in &make(&m, RULES).unwrap().coarser {
        assert_eq!(layout(level), layout(&m));
        assert_eq!(level.asset_usage, m.asset_usage);
        assert!(level.count_vertices() < m.count_vertices());
        assert!(vertices(level).iter().all(|v| all.contains(v)));
        let mut used: Vec<usize> = level.indices().unwrap().iter().collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(used, (0..level.count_vertices()).collect::<Vec<_>>());
    }
}

#[test]
fn a_flat_sheet_costs_next_to_nothing_and_keeps_its_short_indices() {
    let made = make(&sheet(32), RULES).unwrap();
    let (last, error) = made.coarser.last().unwrap();
    assert!(triangles(last) <= 2 * FEWEST_TRIANGLES, "{} triangles", triangles(last));
    assert!(*error < 0.01, "{error}");
    assert!(matches!(last.indices(), Some(Indices::U16(_))));
}

#[test]
fn a_cut_out_keeps_a_quarter() {
    let full = 2 * 32 * 32;
    let made = make(&sheet(32), Rules { keeps: CUT_OUT_KEEPS }).unwrap();
    assert_eq!(made.coarser.len(), 2);
    assert!(made.coarser.iter().all(|(m, _)| triangles(m) >= full / 8), "far below what was asked");
}

#[test]
fn small_and_broken_meshes_get_none() {
    assert!(make(&sheet(5), RULES).is_none(), "50 triangles");
    let mut torn = sheet(32);
    if let Some(VertexAttributeValues::Float32x3(p)) = torn.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        p[7][1] = f32::NAN;
    }
    assert!(make(&torn, RULES).is_none(), "not a number");
    let mut outside = sheet(32);
    outside.insert_indices(Indices::U32(vec![60_000; 300]));
    assert!(make(&outside, RULES).is_none(), "no such vertex");
    let mut point = sheet(32);
    point.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[1.0f32; 3]; 33 * 33]);
    assert!(make(&point, RULES).is_none(), "no size");
}

#[test]
fn what_lies_on_or_blends_over_another_surface_stays_whole() {
    let solid = || NifMaterial { base: StandardMaterial::default(), extension: default() };
    assert_eq!(Rules::of(&solid(), false), Some(Rules { keeps: 0.0 }));
    assert_eq!(Rules::of(&solid(), true), None, "a skin, a morph, segments");
    let with = |change: fn(&mut NifMaterial)| {
        let mut m = solid();
        change(&mut m);
        Rules::of(&m, false)
    };
    assert_eq!(with(|m| m.base.alpha_mode = AlphaMode::Mask(0.5)), Some(Rules { keeps: CUT_OUT_KEEPS }));
    assert_eq!(with(|m| m.base.alpha_mode = AlphaMode::Blend), None);
    assert_eq!(with(|m| m.base.alpha_mode = AlphaMode::Add), None);
    assert_eq!(with(|m| m.base.depth_bias = 1.0), None);
    assert_eq!(with(|m| m.extension.decal = true), None);
    assert_eq!(with(|m| m.extension.refract = true), None);
    assert_eq!(with(|m| m.extension.first_person = true), None);
}

fn levels(errors: &[f32]) -> MeshLevels {
    let coarser = errors.iter().enumerate().map(|(i, &error)| Coarser { mesh: Handle::default(), error, triangles: 500 >> i }).collect();
    MeshLevels { near: None, centre: Vec3::ZERO, radius: 10.0, triangles: 1000, coarser }
}

#[test]
fn far_things_are_coarse_and_near_ones_whole() {
    let l = levels(&[0.5, 1.0, 2.0, 4.0]);
    let view = pixels_a_radian(1440.0, 60f32.to_radians());
    let level = |distance: f32, scale: f32| l.pick(unseen_error(1.0, distance, scale, view), None);
    assert_eq!(level(10.0, 1.0), 0);
    assert_eq!(level(1.0e6, 1.0), 4);
    let mut last = 0;
    for step in 0..400 {
        let distance = 10.0 * 1.03f32.powi(step);
        let now = level(distance, 1.0);
        assert!(now >= last, "finer at {distance}");
        last = now;
    }
    // Twice as large a thing needs twice the distance.
    assert_eq!(level(5000.0, 2.0), level(2500.0, 1.0));
    assert_eq!((l.triangles_of(0), l.triangles_of(1), l.triangles_of(4)), (1000, 500, 62));
    // Nothing to divide by: the full mesh.
    assert_eq!(l.pick(unseen_error(1.0, 100.0, 0.0, view), None), 0);
    assert_eq!(l.pick(unseen_error(1.0, 100.0, f32::NAN, view), None), 0);
}

#[test]
fn a_small_step_back_and_forth_changes_nothing() {
    let l = levels(&[1.0]);
    assert_eq!(l.pick(1.01, Some(0)), 0, "allowed, not taken yet");
    assert_eq!(l.pick(1.24, Some(0)), 0);
    assert_eq!(l.pick(1.26, Some(0)), 1);
    assert_eq!(l.pick(1.01, Some(1)), 1, "kept down to the limit");
    assert_eq!(l.pick(0.99, Some(1)), 0);
    assert_eq!(l.pick(1.01, None), 1, "a shape not drawn before takes it at once");
}

#[test]
fn the_table_knows_the_full_mesh_and_lets_go_with_it() {
    let mut store = Assets::<Mesh>::default();
    let mut table = LevelTable::default();
    let mut put = |store: &mut Assets<Mesh>| {
        let mesh = sheet(32);
        let made = make(&mesh, RULES).unwrap();
        let full = store.add(mesh);
        let l = Arc::new(MeshLevels::stored(made, |m| store.add(m)));
        table.add(&full, l.clone());
        (full, l)
    };
    let ((a, la), (b, lb)) = (put(&mut store), put(&mut store));
    assert_eq!(table.len(), 2);
    assert!(Arc::ptr_eq(table.get(a.id()).unwrap(), &la));
    assert_eq!(table.full(la.coarser[0].mesh.id()), a.id());
    assert_eq!(table.full(b.id()), b.id());
    let (a_id, a_level) = (a.id(), la.coarser[0].mesh.id());
    drop(a);
    table.sweep();
    assert!(table.get(a_id).is_none());
    assert_eq!(table.full(a_level), a_level);
    assert_eq!(table.full(lb.coarser[0].mesh.id()), b.id());
}

#[test]
fn a_finer_mesh_for_what_is_near() {
    let mut store = Assets::<Mesh>::default();
    let mut table = LevelTable::default();
    let mesh = ball(24, 48);
    let made = make(&mesh, RULES).unwrap();
    let full = store.add(mesh);
    let l = Arc::new(MeshLevels::stored(made, |m| store.add(m)));
    table.add(&full, l.clone());
    let near = |store: &mut Assets<Mesh>| Near { mesh: store.add(ball(8, 8)), error: 0.5, triangles: 8192 };
    let first = near(&mut store);
    table.add_near(&full, first.clone(), MeshLevels::default());
    // What it had stays, and whoever asks what the finer one is gets the shape's own mesh.
    let with = table.get(full.id()).unwrap().clone();
    assert_eq!((with.coarser.len(), with.triangles, with.radius), (l.coarser.len(), l.triangles, l.radius));
    assert_eq!(table.full(first.mesh.id()), full.id());
    assert_eq!((with.full_level(), l.full_level()), (1, 0));
    assert_eq!([0, 1, 2].map(|i| with.mesh(&full, i)), [&first.mesh, &full, &l.coarser[0].mesh]);
    assert_eq!([0, 1].map(|i| l.mesh(&full, i)), [&full, &l.coarser[0].mesh]);
    assert_eq!([0, 1, 2].map(|i| with.triangles_of(i)), [8192, l.triangles, l.triangles_of(1)]);
    // It is drawn below its own error; past that the others are, by theirs.
    let mut last = 0;
    for i in 0..200 {
        let allowed = 0.02 * i as f32;
        let now = with.pick(allowed, None);
        assert_eq!(now, if allowed < 0.5 { 0 } else { 1 + l.pick(allowed, None) });
        assert!(now >= last);
        last = now;
    }
    // A second variant's is not taken.
    let second = near(&mut store);
    table.add_near(&full, second.clone(), MeshLevels::default());
    assert_eq!(table.get(full.id()).unwrap().near.as_ref().unwrap().mesh, first.mesh);
    // A mesh without levels gets its ball from the caller.
    let other = store.add(ball(4, 4));
    table.add_near(&other, second.clone(), MeshLevels { radius: 7.0, triangles: 8, ..Default::default() });
    let alone = table.get(other.id()).unwrap();
    assert_eq!((alone.radius, alone.pick(0.1, None), alone.pick(9.0, None)), (7.0, 0, 1));
    // It goes with the full one.
    let id = other.id();
    drop(other);
    table.sweep();
    assert!(table.get(id).is_none());
    assert_eq!(table.full(second.mesh.id()), second.mesh.id());
}

#[test]
fn the_switch() {
    assert_eq!(parse(None), None);
    assert_eq!(parse(Some("0")), None);
    assert_eq!(parse(Some("on")), None);
    assert_eq!(parse(Some("-1")), None);
    assert_eq!(parse(Some("inf")), None);
    assert_eq!(parse(Some("1")), Some(1.0));
    assert_eq!(parse(Some(" 0.5 ")), Some(0.5));
}
