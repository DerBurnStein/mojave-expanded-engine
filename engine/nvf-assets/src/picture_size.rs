//! How large a shape's pictures lie on it [design]: the game units one repeat of the texture
//! coordinates covers across and down, from the shape's own triangles.
//!
//! Models give no such number: a wall's picture can cover 3 m and a cliff's 13 m. What needs
//! a true size (the fine detail layer, [`crate::surface_detail`]) takes it from here. Across
//! and down are kept apart, because a picture of 1024 by 512 texels is usually laid twice as
//! wide as high.

use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

/// Game units in a metre [hypothesis: 70, the scale `skin_curvature.rs` takes from
/// docs/spec-notes/combat-rules.md's gravity].
pub const UNITS_PER_METRE: f32 = 70.0;

/// The smallest and largest size that is believed, metres. Outside it lie strange layouts: a
/// strip of one colour stretched over a whole house, or a texture coordinate that hardly
/// changes.
pub const BELIEVED_METRES: std::ops::RangeInclusive<f32> = 0.1..=50.0;

/// The game units one repeat of a shape's texture coordinates covers, in the shape's own
/// units (a reference's scale comes on top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    /// Along the first texture coordinate.
    pub across: f32,
    /// Along the second.
    pub down: f32,
}

/// The size of the pictures on `mesh`: of its triangles' sizes the median by area, so that a
/// few odd strips do not count. `None` for a mesh without texture coordinates, or when no
/// triangle has a size (all of one texture coordinate). Held to [`BELIEVED_METRES`].
pub fn picture_size(mesh: &Mesh) -> Option<PictureSize> {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return None;
    }
    let Some(VertexAttributeValues::Float32x3(points)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { return None };
    match mesh.indices() {
        Some(Indices::U16(i)) => sized(points, uvs, i.iter().map(|&i| i as usize)),
        Some(Indices::U32(i)) => sized(points, uvs, i.iter().map(|&i| i as usize)),
        None => sized(points, uvs, 0..points.len()),
    }
}

fn sized(points: &[[f32; 3]], uvs: &[[f32; 2]], mut corners: impl Iterator<Item = usize>) -> Option<PictureSize> {
    let (mut across, mut down) = (Vec::new(), Vec::new());
    while let (Some(a), Some(b), Some(c)) = (corners.next(), corners.next(), corners.next()) {
        let corner = |i: usize| Some((Vec3::from_array(*points.get(i)?), Vec2::from_array(*uvs.get(i)?)));
        let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else { continue };
        if let Some((size, area)) = triangle_size(a, b, c) {
            across.push((size.across, area));
            down.push((size.down, area));
        }
    }
    let held = |units: f32| units.clamp(BELIEVED_METRES.start() * UNITS_PER_METRE, BELIEVED_METRES.end() * UNITS_PER_METRE);
    Some(PictureSize { across: held(median_by_weight(&mut across)?), down: held(median_by_weight(&mut down)?) })
}

/// One triangle's size and its area. The position is a linear function of the texture
/// coordinates on it; the lengths of its two derivatives are the sizes.
fn triangle_size(a: (Vec3, Vec2), b: (Vec3, Vec2), c: (Vec3, Vec2)) -> Option<(PictureSize, f32)> {
    let (e1, e2) = (b.0 - a.0, c.0 - a.0);
    let (t1, t2) = (b.1 - a.1, c.1 - a.1);
    let turn = t1.perp_dot(t2);
    let area = 0.5 * e1.cross(e2).length();
    let size = PictureSize { across: ((e1 * t2.y - e2 * t1.y) / turn).length(), down: ((e2 * t1.x - e1 * t2.x) / turn).length() };
    let whole = |v: f32| v.is_finite() && v > 0.0;
    (whole(area) && whole(size.across) && whole(size.down)).then_some((size, area))
}

/// The value at which half of the weight is reached.
fn median_by_weight(values: &mut [(f32, f32)]) -> Option<f32> {
    values.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let half = 0.5 * values.iter().map(|(_, w)| f64::from(*w)).sum::<f64>();
    let mut sum = 0.0;
    values.iter().find(|(_, w)| {
        sum += f64::from(*w);
        sum >= half
    }).map(|(v, _)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;

    /// A board: how wide and high it is, and how often its picture repeats that way.
    type Board = ((f32, f32), (f32, f32));

    /// Rectangles of `(width, height)` units, each with `(u, v)` repeats over it, side by side.
    fn boards(boards: &[Board]) -> Mesh {
        let (mut points, mut uvs, mut corners) = (Vec::new(), Vec::new(), Vec::new());
        for (i, ((w, h), (u, v))) in boards.iter().enumerate() {
            let x = 1000.0 * i as f32;
            points.extend([[x, 0.0, 0.0], [x + w, 0.0, 0.0], [x + w, *h, 0.0], [x, *h, 0.0]]);
            uvs.extend([[0.0, *v], [*u, *v], [*u, 0.0], [0.0, 0.0]]);
            corners.extend([0u32, 1, 2, 0, 2, 3].map(|c| c + 4 * i as u32));
        }
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, points);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        mesh.insert_indices(Indices::U32(corners));
        mesh
    }

    fn near(size: Option<PictureSize>, across: f32, down: f32) {
        let s = size.expect("a size");
        assert!((s.across - across).abs() < 0.01 * across && (s.down - down).abs() < 0.01 * down, "{s:?}, not {across} by {down}");
    }

    #[test]
    fn a_wall_with_two_repeats_across_has_pictures_of_half_its_width() {
        near(picture_size(&boards(&[((560.0, 280.0), (2.0, 1.0))])), 280.0, 280.0);
        near(picture_size(&boards(&[((560.0, 280.0), (1.0, 1.0))])), 560.0, 280.0);
    }

    #[test]
    fn mirrored_and_turned_pictures_have_the_same_size() {
        near(picture_size(&boards(&[((560.0, 280.0), (-2.0, 1.0))])), 280.0, 280.0);
        let mut turned = boards(&[((560.0, 280.0), (2.0, 1.0))]);
        let Some(VertexAttributeValues::Float32x2(uvs)) = turned.attribute_mut(Mesh::ATTRIBUTE_UV_0) else { panic!() };
        // Turned by 30 degrees, evenly sized: 280 units a repeat whatever the direction.
        let turn = Vec2::from_angle(30f32.to_radians());
        uvs.iter_mut().for_each(|t| *t = turn.rotate(Vec2::from_array(*t)).to_array());
        near(picture_size(&turned), 280.0, 280.0);
    }

    #[test]
    fn the_large_faces_decide_and_not_the_number_of_triangles() {
        let trim = ((20.0, 20.0), (1.0, 1.0));
        near(picture_size(&boards(&[trim, trim, trim, ((560.0, 280.0), (2.0, 1.0)), trim])), 280.0, 280.0);
    }

    #[test]
    fn faces_of_one_texture_coordinate_do_not_count() {
        near(picture_size(&boards(&[((900.0, 900.0), (0.0, 0.0)), ((560.0, 280.0), (2.0, 1.0))])), 280.0, 280.0);
        assert_eq!(picture_size(&boards(&[((900.0, 900.0), (0.0, 0.0))])), None);
        assert_eq!(picture_size(&boards(&[((900.0, 900.0), (1.0, 0.0))])), None);
        assert_eq!(picture_size(&boards(&[])), None);
    }

    #[test]
    fn a_mesh_without_indices_or_texture_coordinates() {
        let mut loose = boards(&[((560.0, 280.0), (2.0, 1.0))]);
        loose.duplicate_vertices();
        assert!(loose.indices().is_none());
        near(picture_size(&loose), 280.0, 280.0);
        loose.remove_attribute(Mesh::ATTRIBUTE_UV_0);
        assert_eq!(picture_size(&loose), None);
    }

    #[test]
    fn numbers_that_are_none_and_corners_that_are_missing_are_passed_over() {
        let mut odd = boards(&[((560.0, 280.0), (2.0, 1.0)), ((560.0, 280.0), (2.0, 1.0))]);
        let Some(VertexAttributeValues::Float32x2(uvs)) = odd.attribute_mut(Mesh::ATTRIBUTE_UV_0) else { panic!() };
        uvs[1] = [f32::NAN, 0.0];
        near(picture_size(&odd), 280.0, 280.0);
        odd.insert_indices(Indices::U32(vec![0, 1, 99, 4, 5, 6]));
        near(picture_size(&odd), 280.0, 280.0);
    }

    #[test]
    fn strange_layouts_are_held_to_what_is_believed() {
        let s = picture_size(&boards(&[((560.0, 280.0), (0.001, 1000.0))])).expect("a size");
        assert_eq!((s.across, s.down), (50.0 * UNITS_PER_METRE, 0.1 * UNITS_PER_METRE));
    }
}
