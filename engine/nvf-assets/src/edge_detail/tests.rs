//! The engine's side on made-up meshes: a box, a corner between two shapes, a patch of dirt.

use super::find_tests::Shape;
use super::*;
use crate::texture::bc5_tests::dds;
use bevy::asset::RenderAssetUsages;

const HI: [f32; 3] = [240.0, 200.0, 150.0];

/// Planks 12 units high on a texture 256 units wide.
fn planks() -> Arc<Picture> {
    let light = (0..256u32 * 256).map(|i| if (256 - i / 256) % 12 < 2 { 15 } else { 120 + (i / 256 * 37 % 23) as u8 }).collect();
    Arc::new(Picture { width: 256, height: 256, light, alpha: Vec::new() })
}

/// `shape`, which stands below the root as it is, as the mesh of a node placed by `to_root`.
fn mesh(shape: &Shape, to_root: Affine3A) -> Mesh {
    let back = to_root.inverse();
    let turn = back.matrix3;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, shape.at.iter().map(|p| back.transform_point3(Vec3::from(p.array())).to_array()).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, shape.normals.iter().map(|n| (turn * Vec3A::from(n.array())).normalize().to_array()).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, shape.uv.clone())
        .with_inserted_indices(Indices::U32(shape.tris.as_flattened().to_vec()))
}

fn made_of(texture: &str, shapes: Vec<(Mesh, Surface, Affine3A)>) -> Vec<Option<Mesh>> {
    let shapes = shapes.into_iter().map(|(mesh, surface, to_root)| Taken { full: Handle::default(), mesh, to_root, texture: texture.into(), surface });
    Collector { path: "architecture\\made\\box.nif".into(), shapes: shapes.collect(), fresh: true }.make(|_| Some(planks()))
}

fn made(shapes: Vec<(Mesh, Surface, Affine3A)>) -> Vec<Option<Mesh>> {
    made_of("textures\\made\\wood01.dds", shapes)
}

fn house() -> Shape {
    let mut s = Shape::default();
    s.solid([0.0; 3], HI);
    s
}

fn three(m: &Mesh, a: MeshVertexAttribute) -> &[[f32; 3]] {
    match m.attribute(a) {
        Some(VertexAttributeValues::Float32x3(v)) => v,
        other => panic!("{other:?}"),
    }
}
fn four(m: &Mesh, a: MeshVertexAttribute) -> &[[f32; 4]] {
    match m.attribute(a) {
        Some(VertexAttributeValues::Float32x4(v)) => v,
        other => panic!("{other:?}"),
    }
}

/// How far a place stands out of the box.
fn out_of_box(p: Vec3) -> f32 {
    p.to_array().iter().zip(HI).map(|(p, hi)| (-p).max(p - hi)).fold(f32::MIN, f32::max)
}

#[test]
fn a_box_keeps_what_it_had_and_gets_edges() {
    let mut full = mesh(&house(), Affine3A::IDENTITY);
    full.generate_tangents().unwrap();
    let near = made(vec![(full.clone(), Surface::Solid, Affine3A::IDENTITY)]).remove(0).expect("edges");
    let n = full.count_vertices();
    assert!(near.count_vertices() > n + 200);
    for a in [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL] {
        assert_eq!(three(&near, a)[..n], *three(&full, a));
    }
    assert_eq!(four(&near, Mesh::ATTRIBUTE_TANGENT)[..n], *four(&full, Mesh::ATTRIBUTE_TANGENT));
    // It had no colours: white ones for the old vertices, or the new ones could not be darker.
    let colours = four(&near, Mesh::ATTRIBUTE_COLOR);
    assert!(colours.len() == near.count_vertices() && colours[..n].iter().all(|c| *c == [1.0; 4]) && colours[n..].iter().any(|c| c[0] < 0.7));
    let (old, new) = (triangles(&full).unwrap(), triangles(&near).unwrap());
    assert!(new[..old.len()] == old[..] && new.len() > old.len() + 100);
    // Each new triangle faces the way its normals say, and nothing stands out too far.
    let (at, normals) = (three(&near, Mesh::ATTRIBUTE_POSITION), three(&near, Mesh::ATTRIBUTE_NORMAL));
    for t in &new {
        let [a, b, c] = t.map(|i| Vec3::from(at[i as usize]));
        let want: Vec3 = t.iter().map(|i| Vec3::from(normals[*i as usize])).sum();
        assert!((b - a).cross(c - a).dot(want) >= 0.0);
    }
    assert!(at.iter().all(|p| out_of_box(Vec3::from(*p)) <= Limits::BUILDING.out + 0.01));
    for (n, t) in normals.iter().zip(four(&near, Mesh::ATTRIBUTE_TANGENT)) {
        let (n, t) = (Vec3::from(*n), Vec4::from(*t));
        assert!(n.is_normalized() && t.truncate().is_normalized() && n.dot(t.truncate()).abs() < 1e-3 && t.w.abs() == 1.0);
    }
}

/// The same model gives the same bytes at every start.
#[test]
fn it_is_the_same_every_time() {
    let one = || {
        let near = made(vec![(mesh(&house(), Affine3A::IDENTITY), Surface::Solid, Affine3A::IDENTITY)]).remove(0).unwrap();
        let bytes: Vec<Vec<u8>> = near.attributes().map(|(_, v)| v.get_bytes().to_vec()).collect();
        (bytes, triangles(&near))
    };
    assert_eq!(one(), one());
}

/// A shape's own place in the model, with a turn and a size, changes nothing about where its
/// edges are.
#[test]
fn a_shape_below_a_turned_node_gets_the_same_edges() {
    let turned = Affine3A::from_scale_rotation_translation(Vec3::splat(2.5), Quat::from_euler(EulerRot::XYZ, 0.4, -1.1, 2.0), Vec3::new(30.0, -70.0, 12.0));
    let near = |t: Affine3A| made(vec![(mesh(&house(), t), Surface::Solid, t)]).remove(0).unwrap();
    let (straight, turned_one) = (near(Affine3A::IDENTITY), near(turned));
    assert_eq!(straight.count_vertices(), turned_one.count_vertices());
    let (a, b) = (three(&straight, Mesh::ATTRIBUTE_POSITION), three(&turned_one, Mesh::ATTRIBUTE_POSITION));
    let far = a.iter().zip(b).map(|(a, b)| Vec3::from(*a).distance(turned.transform_point3(Vec3::from(*b)))).fold(0.0, f32::max);
    assert!(far < 0.05, "{far}");
    let (a, b) = (three(&straight, Mesh::ATTRIBUTE_NORMAL), three(&turned_one, Mesh::ATTRIBUTE_NORMAL));
    let least = a.iter().zip(b).map(|(a, b)| Vec3::from(*a).dot((turned.matrix3 * Vec3A::from(*b)).normalize().into())).fold(1.0, f32::min);
    assert!(least > 0.99, "{least}");
}

/// Two walls of a house in two shapes: each gets its half of the corner, and with one that cannot
/// be read neither does.
#[test]
fn a_corner_between_two_shapes_is_of_both() {
    let (mut a, mut b) = (Shape::default(), Shape::default());
    a.quad([[0.0, 0.0, 0.0], [240.0, 0.0, 0.0], [240.0, 0.0, 150.0], [0.0, 0.0, 150.0]]);
    b.quad([[240.0, 0.0, 0.0], [240.0, 200.0, 0.0], [240.0, 200.0, 150.0], [240.0, 0.0, 150.0]]);
    let t = Affine3A::IDENTITY;
    let pair = |second: Mesh| made(vec![(mesh(&a, t), Surface::Solid, t), (second, Surface::Solid, t)]);
    let near = pair(mesh(&b, t));
    assert!(near.len() == 2 && near.iter().all(Option::is_some));
    let odd = mesh(&b, t).with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32; 2]; 4]);
    assert!(pair(odd).iter().all(Option::is_none));
    assert!(pair(Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)).iter().all(Option::is_none));
}

/// Dirt a hair before the wall would be inside of the new corner: it comes along.
#[test]
fn a_card_on_the_wall_comes_along() {
    let mut dirt = Shape::default();
    dirt.quad([[180.0, -0.3, 40.0], [239.0, -0.3, 40.0], [239.0, -0.3, 90.0], [180.0, -0.3, 90.0]]);
    let t = Affine3A::IDENTITY;
    let near = made_of("textures\\made\\concrete01.dds", vec![(mesh(&house(), t), Surface::Solid, t), (mesh(&dirt, t), Surface::Card, t)]);
    let card = near[1].as_ref().expect("moved");
    let moved: Vec<f32> = three(card, Mesh::ATTRIBUTE_POSITION)[..4].iter().map(|p| p[1]).collect();
    assert!(moved[1] < -0.3 && moved[2] < -0.3, "{moved:?}");
    assert_eq!((moved[0], moved[3]), (-0.3, -0.3));
}

/// The plain mean agrees with the engine's own generator, on a texture laid straight and mirrored.
#[test]
fn tangents_agree_with_the_generator() {
    for mirrored in [false, true] {
        let mut shape = house();
        if mirrored {
            shape.uv.iter_mut().for_each(|uv| uv[0] = 1.0 - uv[0]);
        }
        let mut m = mesh(&shape, Affine3A::IDENTITY);
        m.generate_tangents().unwrap();
        let ours = tangents(three(&m, Mesh::ATTRIBUTE_POSITION), three(&m, Mesh::ATTRIBUTE_NORMAL), &shape.uv, &shape.tris);
        for (a, b) in ours.iter().zip(four(&m, Mesh::ATTRIBUTE_TANGENT)) {
            assert!(Vec4::from(*a).truncate().dot(Vec4::from(*b).truncate()) > 0.999 && a[3] == b[3], "{a:?} {b:?}");
        }
    }
    // Without a texture laid out there is still a unit tangent.
    let flat = tangents(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], &[[0.0, 0.0, 1.0]; 3], &[[0.0; 2]; 3], &[[0, 1, 2]]);
    assert!(flat.iter().all(|t| Vec4::from(*t).truncate().is_normalized() && t[2] == 0.0));
}

#[test]
fn only_buildings_are_asked() {
    for yes in ["architecture\\goodsprings\\home01.nif", "nvdlc03\\architecture\\big\\wall.nif", "dlcpitt\\architecture\\a.nif", "scol\\x.nif", "clutter\\fence\\picket01.nif"] {
        assert!(building(&format!("meshes\\{yes}")) && building(yes), "{yes}");
    }
    for no in ["clutter\\junk\\can.nif", "dungeons\\vault\\hall.nif", "landscape\\rocks\\a.nif", "architecture\\megaton\\x_lod.nif", "architecture\\marker_a.nif", "characters\\head.nif", "nvdlc03\\clutter\\a.nif", ""] {
        assert!(!building(&format!("meshes\\{no}")), "{no}");
    }
    assert_eq!((parse(None), parse(Some("0")), parse(Some(" 1 ")), parse(Some("2")), parse(Some("9")), parse(Some("yes"))), (0, 0, 1, 2, 0, 0));
}

#[test]
fn a_material_tells_walls_from_cards() {
    let with = |change: fn(&mut NifMaterial)| {
        let mut m = NifMaterial { base: StandardMaterial::default(), extension: default() };
        change(&mut m);
        Surface::of(&m, false)
    };
    assert_eq!(with(|_| {}), Some(Surface::Solid));
    assert_eq!(with(|m| m.base.alpha_mode = AlphaMode::Mask(0.5)), Some(Surface::Card));
    assert_eq!(with(|m| { m.base.alpha_mode = AlphaMode::Blend; m.extension.decal = true }), Some(Surface::Card));
    assert_eq!(with(|m| m.base.depth_bias = 1.0), None);
    assert_eq!(with(|m| m.extension.refract = true), None);
    assert_eq!(Surface::of(&NifMaterial { base: StandardMaterial::default(), extension: default() }, true), None);
}

/// Pictures come from any format a texture may have, always from a small level, and a broken file
/// is no picture.
#[test]
fn pictures_are_read_small() {
    // White and black blocks side by side.
    let (white, black) = ([255, 255, 255, 255, 0, 0, 0, 0], [0u8; 8]);
    let blocks = |n: usize| (0..n).flat_map(|i| if i % 2 == 0 { white } else { black }).collect::<Vec<u8>>();
    let p = read_picture(&dds(b"DXT1", 8, 4, 1, &blocks(2))).expect("DXT1");
    assert_eq!((p.width, p.height, p.light[0] >= 254, p.light[4], p.alpha.len()), (8, 4, true, 0, 0));
    // Of a long chain only the level within the limit: here the second, all black.
    let side = SIDE * 2;
    let mut chain = blocks((side as usize / 4).pow(2));
    chain.extend(vec![0; (SIDE as usize / 4).pow(2) * 8]);
    let p = read_picture(&dds(b"DXT1", side, side, 2, &chain)).expect("chain");
    assert!(p.width == SIDE as usize && p.light.iter().all(|l| *l == 0));
    // Holes are kept.
    let mut clear = [0u8; 16];
    clear[8..].fill(255);
    let p = read_picture(&dds(b"DXT5", 4, 4, 1, &clear)).expect("DXT5");
    assert!(p.alpha.len() == 16 && p.there([0.5, 0.5]) == 0.0);
    // One dot for each block of BC7: mode 6, all ends the same.
    let grey = (1u128 << 6) | (0..8).fold(0, |b, i| b | (64u128 << (7 + 7 * i)));
    let dx10: Vec<u8> = [98u32, 3, 0, 1, 0].iter().flat_map(|v| v.to_le_bytes()).chain([grey.to_le_bytes(); 4].concat()).collect();
    let mut file = dds(b"DX10", 8, 8, 1, &dx10);
    file[108..112].copy_from_slice(&0x1000u32.to_le_bytes());
    let p = read_picture(&file).expect("BC7");
    assert!(p.width == 2 && p.height == 2 && p.light.iter().all(|l| (*l as i32 - 128).abs() < 4), "{:?}", p.light);
    assert!(read_picture(b"DDS nothing").is_none() && read_picture(&[]).is_none());
}
