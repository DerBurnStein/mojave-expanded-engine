//! NVForever place rest (engine/vendor/README.md): draws a mesh near the view as steadily
//! far from the world's origin as at it.
//!
//! A `GlobalTransform` is f32 from the world's origin, so it steps by 0.0625 units at
//! 700,000 units out, and so do a skin's joint matrices and every vertex they place. An
//! entity with [`NvfPlaceRest`] also says what its place lost to that step. A perspective
//! view then takes its vertices from the eye: the two world places are subtracted first,
//! which f32 does exactly when they are near each other, and the rest is added to the small
//! number that is left. World places stay what they were for everything else (light, fog,
//! culling, orthographic shadow maps), and a mesh without the component is drawn by the same
//! arithmetic as before.
//!
//! Its tests are in `nvforever::steady_view`: this vendored crate's own do not build.

use bevy_ecs::component::Component;
use bevy_math::{Affine3A, Mat4, Vec3};

/// What an entity's `GlobalTransform` translation lost to f32: its exact place is the
/// translation plus this, on the world's axes. On a mesh, and on a skin's joints.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct NvfPlaceRest {
    /// This frame's.
    pub now: Vec3,
    /// The last frame's, for motion vectors.
    pub before: Vec3,
}

impl NvfPlaceRest {
    /// The largest rest per axis that a mesh instance carries (`mesh_functions.wesl`
    /// `PLACE_REST_RANGE`): 16 bits an axis step by 0.00006 units over it. Fifty roundings
    /// in a row at a million units stay within it.
    pub const RANGE: f32 = 2.0;

    /// The two rests as six signed 16-bit parts of [`Self::RANGE`], low half first: now x
    /// and y, now z and before x, before y and z.
    pub fn pack(&self) -> [u32; 3] {
        let part = |v: f32| u32::from(((v / Self::RANGE).clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16);
        let two = |low: f32, high: f32| part(low) | (part(high) << 16);
        [
            two(self.now.x, self.now.y),
            two(self.now.z, self.before.x),
            two(self.before.y, self.before.z),
        ]
    }

    /// A joint's skin matrix. With a rest, the matrix's own goes in its bottom row, which an
    /// affine matrix leaves zero and `skinning.wesl` keeps out of the vertices.
    pub fn joint_matrix(joint: Affine3A, inverse_bindpose: &Mat4, rest: Option<&Self>) -> Mat4 {
        let mut matrix = joint * *inverse_bindpose;
        if let Some(rest) = rest {
            // From the joint to the skin's own origin: small, so f32 holds it. What the sum with
            // the joint's place dropped of it is the difference below, whose subtraction of two
            // near places is exact.
            let offset = Vec3::from(joint.matrix3 * inverse_bindpose.w_axis.truncate());
            let dropped = offset - (matrix.w_axis.truncate() - Vec3::from(joint.translation));
            let rest = rest.now + dropped;
            matrix.x_axis.w = rest.x;
            matrix.y_axis.w = rest.y;
            matrix.z_axis.w = rest.z;
        }
        matrix
    }
}
