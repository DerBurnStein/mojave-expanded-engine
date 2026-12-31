//! The eyes of people, drawn as eyes (eye_look.wesl) [design]. The game's eye pictures are painted
//! for a face without light of its own: black in their upper half, the pupil hardly darker than a
//! brown iris. Under Physical lighting with subsurface scattering they look like grey glass, for the
//! surface under the clear cornea mirrors the light a second time. With `NVF_EYE_LOOK=1` (and
//! Subsurface scattering on) a person's eye has a pupil, an iris with depth and a white shaded by
//! its lids, all from the picture's own colours; the lower lid's edge is no brighter than the cheek;
//! and the cornea alone mirrors.
//!
//! A person's eye is shaped with the face (docs/spec-notes/actors.md §4.3), so a round spot of the
//! picture is up to a quarter wider or higher than round on it. The iris is therefore measured on
//! the eyeball: [`bake`] writes how far each vertex lies from its middle, seen along the gaze, to
//! the mesh's second texture-coordinate set (`UV_1`), which no eye model uses. That set is also the
//! mark of an eye that takes the look: ghouls, whose milky eyes are their own, robots and creatures
//! have none.

use bevy::asset::{uuid_handle, Handle};
use bevy::log::info;
use bevy::math::{Mat2, Vec2};
use bevy::mesh::{Mesh, VertexAttributeValues};
use bevy::shader::Shader;
use std::sync::OnceLock;

/// Embedded handle for `eye_look.wesl` (`nvf_assets::eye_look`).
pub const EYE_LOOK_SHADER: Handle<Shader> = uuid_handle!("8d1f6b52-93c7-4e0a-a7d4-2b60c95e7f38");

/// The shader def, beside `NVF_EYE` on an eye and beside `NVF_SKIN_SSS` on a face.
pub const EYE_LOOK_DEF: &str = "NVF_EYE_LOOK";

/// The environment variable that switches it on ([`enabled`]).
pub const EYE_LOOK_ENV: &str = "NVF_EYE_LOOK";

/// Whether this run has it (`NVF_EYE_LOOK=1`, read once at the start; off by default until its look
/// is settled).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(EYE_LOOK_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("eyes of people: a round iris with a pupil, whites shaded by the lids ({EYE_LOOK_ENV}=1; seen with Subsurface scattering on)");
        }
        on
    })
}

/// The file's name in a model's path, in small letters.
fn file(model: &str) -> String {
    model.rsplit(['\\', '/']).next().unwrap_or(model).to_ascii_lowercase()
}

/// Whether `model` is a person's eye: every race of people names the two so [observed].
pub fn is_eye(model: &str) -> bool {
    let file = file(model);
    file.starts_with("eyeleft") || file.starts_with("eyeright")
}

/// Whether the eyes of the person made of `models` (archive paths) take the look: not a ghoul's,
/// who is known by the head, for the eye models are other people's.
pub fn takes<'a>(models: impl IntoIterator<Item = &'a str>) -> bool {
    !models.into_iter().map(file).any(|f| f.starts_with("head") && f.contains("ghoul"))
}

/// The middle of the iris in every eye picture of the game, and its radius there, as shares of the
/// picture (nif_material.wesl `EYE_IRIS_CENTRE`, `EYE_IRIS_RADIUS`) [observed].
const CENTRE: Vec2 = Vec2::new(0.50, 0.44);
const RADIUS: f32 = 0.19;

/// The part of the picture the iris is measured in, from its middle: here the models lay the picture
/// almost straight on the eye, farther out it goes round the ball [observed].
const NEAR: f32 = 0.30;

/// Writes to `mesh`'s `UV_1`, for each vertex, the way to it from the middle of the iris as seen
/// along the gaze, in radii of the iris: to the picture's right and down, as its own coordinates go.
/// The middle is where the picture's lies on the eye, and the iris is as large as the picture's.
/// `false`, and the mesh as it was, where it has too few vertices round the iris to tell.
///
/// The mesh is an eye model's, looking along its +Y with +Z up [observed], already shaped for its
/// person.
pub fn bake(mesh: &mut Mesh) -> bool {
    let Some(round) = round_iris(mesh) else { return false };
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, round);
    true
}

fn round_iris(mesh: &Mesh) -> Option<Vec<[f32; 2]>> {
    let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { return None };
    if positions.len() != uvs.len() {
        return None;
    }
    let seen: Vec<Vec2> = positions.iter().map(|p| Vec2::new(p[0], p[2])).collect();
    // The straight way from the picture to the eye that fits the vertices round the iris best.
    let near: Vec<(Vec2, Vec2)> = uvs.iter().zip(&seen).map(|(uv, &p)| (Vec2::from_array(*uv) - CENTRE, p)).filter(|(k, _)| k.length() < NEAR).collect();
    let count = near.len() as f32;
    if near.len() < 4 {
        return None;
    }
    let (k_mean, p_mean) = near.iter().fold((Vec2::ZERO, Vec2::ZERO), |(k, p), n| (k + n.0 / count, p + n.1 / count));
    let (mut kk, mut pk) = (Mat2::ZERO, Mat2::ZERO);
    for (k, p) in near {
        let (k, p) = (k - k_mean, p - p_mean);
        kk += Mat2::from_cols(k * k.x, k * k.y);
        pk += Mat2::from_cols(p * k.x, p * k.y);
    }
    if kk.determinant() < 1e-9 {
        return None;
    }
    let straight = pk * kk.inverse();
    let middle = p_mean - straight * k_mean;
    let radius = straight.determinant().abs().sqrt() * RADIUS;
    if !(radius.is_finite() && radius > 1e-4) {
        return None;
    }
    // The right eye is the left one's mirror image; down the picture is down the eye.
    let turn = Vec2::new(straight.x_axis.x.signum(), straight.y_axis.y.signum()) / radius;
    Some(seen.iter().map(|&p| ((p - middle) * turn).to_array()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::PrimitiveTopology;

    /// A made-up eye: the front of a ball of radius 1 round (2, 5, 7), its picture laid on it
    /// along the gaze with the iris at the front, then stretched by `wide` and `high`. `mirror`:
    /// the other eye.
    fn eye(wide: f32, high: f32, mirror: bool) -> Mesh {
        let side = if mirror { -1.0 } else { 1.0 };
        let (mut positions, mut uvs) = (Vec::new(), Vec::new());
        for j in -4..=4 {
            for i in -4..=4 {
                let (x, z) = (i as f32 * 0.2, j as f32 * 0.2);
                if x * x + z * z < 1.0 {
                    positions.push([side * (2.0 + x * wide), 5.0 + (1.0 - x * x - z * z).sqrt(), 7.0 + z * high]);
                    uvs.push([CENTRE.x + 0.4 * x, CENTRE.y - 0.4 * z]);
                }
            }
        }
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions).with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    }

    fn pairs(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> Vec<Vec2> {
        let Some(VertexAttributeValues::Float32x2(v)) = mesh.attribute(attribute) else { panic!("no such pairs") };
        v.iter().copied().map(Vec2::from_array).collect()
    }

    /// On an eye that keeps the ball's shape the new coordinates are the picture's, from the middle
    /// of the iris and in its radii, on both eyes.
    #[test]
    fn an_eye_that_is_not_stretched_keeps_its_picture() {
        for mirror in [false, true] {
            let mut mesh = eye(1.0, 1.0, mirror);
            assert!(bake(&mut mesh));
            for (uv, at) in pairs(&mesh, Mesh::ATTRIBUTE_UV_0).into_iter().zip(pairs(&mesh, Mesh::ATTRIBUTE_UV_1)) {
                assert!(at.distance((uv - CENTRE) / RADIUS) < 1e-3, "{mirror}: {uv} {at}");
            }
        }
    }

    /// On a stretched eye the iris is as large as the picture's there, but round: a step is as long
    /// to the side as up.
    #[test]
    fn the_iris_is_round_on_a_stretched_eye() {
        for (wide, high) in [(1.25, 0.9), (0.8, 1.1)] {
            let mut mesh = eye(wide, high, false);
            assert!(bake(&mut mesh));
            let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
            let radius = RADIUS / 0.4 * (wide * high).sqrt();
            for (p, at) in positions.iter().zip(pairs(&mesh, Mesh::ATTRIBUTE_UV_1)) {
                let want = Vec2::new(p[0] - 2.0, -(p[2] - 7.0)) / radius;
                assert!(at.distance(want) < 1e-3, "{wide} {high}: {at} {want}");
            }
        }
    }

    /// The iris's middle and size come from round it: vertices at the back of the ball, where the
    /// picture is no longer straight, do not move it.
    #[test]
    fn the_back_of_the_ball_does_not_count() {
        let mut mesh = eye(1.1, 1.0, false);
        let before = {
            assert!(bake(&mut mesh));
            pairs(&mesh, Mesh::ATTRIBUTE_UV_1)
        };
        let mut more = eye(1.1, 1.0, false);
        if let Some(VertexAttributeValues::Float32x3(p)) = more.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
            p.push([2.2, 4.0, 6.0]);
        }
        if let Some(VertexAttributeValues::Float32x2(uv)) = more.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
            uv.push([0.95, 0.95]);
        }
        assert!(bake(&mut more));
        assert_eq!(pairs(&more, Mesh::ATTRIBUTE_UV_1)[..before.len()], before[..]);
    }

    #[test]
    fn a_mesh_that_is_no_eye_is_left_as_it_is() {
        let mut bare = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 6]);
        assert!(!bake(&mut bare), "no picture");
        for uv in [[0.5f32, 0.44], [0.9, 0.9]] {
            let mut flat = bare.clone().with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![uv; 6]);
            assert!(!bake(&mut flat) && flat.attribute(Mesh::ATTRIBUTE_UV_1).is_none(), "{uv:?}: all in one place");
        }
    }

    #[test]
    fn the_eyes_of_people_but_not_of_ghouls() {
        for eye in [r"meshes\characters\head\eyelefthuman.nif", "Characters/Head/EyeRightHumanChildFemale.NIF"] {
            assert!(is_eye(eye), "{eye}");
        }
        for other in [r"meshes\characters\head\eyebrowm.nif", r"meshes\eyeleft\mouthhuman.nif", r"characters\head\headhuman.nif"] {
            assert!(!is_eye(other), "{other}");
        }
        let eyes = r"meshes\characters\head\eyelefthuman.nif";
        assert!(takes([r"meshes\characters\head\headhuman.nif", eyes, r"meshes\armor\ghoulmask\mask.nif"]));
        assert!(takes([]));
        assert!(!takes([eyes, r"meshes\characters\head\HeadGhoul.nif"]) && !takes(["characters/head/headghoulfemale.nif"]));
    }
}
