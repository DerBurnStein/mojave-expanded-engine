//! Steep ground (`NVF_STEEP_GROUND=1`) [design, the owner's playtest of 31 December 2026: hills
//! and canyon walls look like straw]: the landscape's textures lie from above, so a slope draws
//! them out into streaks. With the switch the anti-tiled ground (`terrain_sampling`) steeper
//! than 35 degrees goes over to reading the same textures, at the same size and with the same
//! colours, on the world's two upright planes; from 50 degrees on nothing is read from above.
//! Its normal maps are turned to match. The numbers are `terrain_steep.wesl`'s.
//!
//! Level ground takes one more comparison and reads what it always did. A steep pixel reads one
//! upright plane instead of the one from above, two where the slope faces between them, and
//! one more between the two angles.
//!
//! Both of the landscape's draws have it: the folded one (nvforever terrain.wesl `steep_side`)
//! and its own NIF materials (terrain_pbr.wesl `terrain_pbr_steep`). Not covered: ground without
//! anti-tiling, the distant ground (its pictures are made from above), the colour a mesh takes
//! from the ground at its foot (`SURFACE_BAKE` and the mesh terrain blend), and parallax, which
//! fades out with the share read from above, as the fine pictures do.

use std::sync::OnceLock;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::shader::{Shader, ShaderDefVal};

/// terrain_steep.wesl.
pub const STEEP_SHADER: Handle<Shader> = uuid_handle!("d1a7c0c4-59b2-4b7e-8f36-3b8a41f0c5e1");
/// Its source.
pub const STEEP_SOURCE: &str = include_str!("terrain_steep.wesl");
/// The definition that turns it on in a landscape draw's main pass.
pub const STEEP_DEF: &str = "TERRAIN_STEEP";
/// The switch, read once at the start.
pub const STEEP_ENV: &str = "NVF_STEEP_GROUND";

/// Whether this run draws steep ground so.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var(STEEP_ENV).ok().as_deref());
        if on {
            info!("steep ground: its textures lie on upright planes from 50 degrees on ({STEEP_ENV})");
        }
        on
    })
}

fn parse(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Add the definition to an anti-tiled landscape pipeline's fragment stage; never to a bake
/// copy, which looks down on the ground flattened.
pub(crate) fn steep_def(defs: &mut Vec<ShaderDefVal>, on: bool) {
    if on && !defs.contains(&ShaderDefVal::from("SURFACE_BAKE")) {
        defs.push(STEEP_DEF.into());
    }
}

#[cfg(test)]
mod tests {
    //! CPU mirror of terrain_steep.wesl, line for line.
    use super::*;

    const FROM: f32 = 0.819152;
    const FULL: f32 = 0.642788;
    const FAINT: f32 = 0.02;

    fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn shares(n: Vec3) -> Vec3 {
        let side = 1.0 - smoothstep(FULL, FROM, n.y);
        let level = Vec2::new(n.x, n.z) * Vec2::new(n.x, n.z);
        let total = level.x + level.y;
        if side <= 0.0 || total <= 0.0 {
            return Vec3::X;
        }
        let soft = Vec3::new(1.0 - side, side * level.x / total, side * level.y / total);
        let squared = soft * soft;
        let sharp = squared * squared;
        let kept = (sharp / sharp.element_sum() - FAINT).max(Vec3::ZERO);
        kept / kept.element_sum()
    }

    fn along(n: Vec3, side: u32) -> Vec3 {
        if side == 1 {
            return Vec3::new(0.0, 0.0, if n.x >= 0.0 { -1.0 } else { 1.0 });
        }
        Vec3::new(if n.z >= 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0)
    }

    fn uv(p: Vec3, along: Vec3, repeat: f32) -> Vec2 {
        Vec2::new(p.dot(along), p.y) / repeat
    }

    fn tangent(n: Vec3, along: Vec3) -> Vec3 {
        (along - n * n.dot(along)).normalize()
    }

    /// A slope of `angle` degrees facing `facing` degrees round from world x.
    fn slope(angle: f32, facing: f32) -> Vec3 {
        let (s, c) = angle.to_radians().sin_cos();
        let (fs, fc) = facing.to_radians().sin_cos();
        Vec3::new(s * fc, c, s * fs)
    }

    #[test]
    fn the_mirror_has_the_shaders_numbers() {
        for line in ["const STEEP_FROM: f32 = 0.819152;", "const STEEP_FULL: f32 = 0.642788;", "const STEEP_FAINT: f32 = 0.02;"] {
            assert!(STEEP_SOURCE.contains(line), "{line}");
        }
        assert!((35f32.to_radians().cos() - FROM).abs() < 1e-5 && (50f32.to_radians().cos() - FULL).abs() < 1e-5);
    }

    #[test]
    fn level_ground_is_read_from_above_alone_and_a_wall_not_at_all() {
        for facing in (0..360).step_by(5) {
            for angle in [0.0, 10.0, 25.0, 34.9] {
                assert_eq!(shares(slope(angle, facing as f32)), Vec3::X, "{angle} facing {facing}");
            }
            for angle in [50.1, 60.0, 75.0, 90.0] {
                assert_eq!(shares(slope(angle, facing as f32)).x, 0.0, "{angle} facing {facing}");
            }
        }
        assert_eq!(shares(Vec3::Y), Vec3::X);
        assert_eq!(shares(slope(70.0, 0.0)), Vec3::Y, "one plane where the slope faces it");
        assert_eq!(shares(slope(70.0, 100.0)), Vec3::Z, "and where it nearly does");
    }

    #[test]
    fn the_shares_sum_to_one_and_nowhere_jump() {
        let mut last: Option<Vec3> = None;
        for facing in 0..2880 {
            let now = shares(slope(65.0, facing as f32 * 0.125));
            assert!((now.element_sum() - 1.0).abs() < 1e-5 && now.min_element() >= 0.0);
            assert!(last.is_none_or(|l| (now - l).abs().max_element() < 0.03), "facing {facing}");
            last = Some(now);
        }
        let mut last = Vec3::X;
        for angle in 0..1440 {
            let now = shares(slope(angle as f32 * 0.0625, 40.0));
            assert!((now.element_sum() - 1.0).abs() < 1e-5);
            assert!((now - last).abs().max_element() < 0.04, "{angle}");
            last = now;
        }
    }

    /// Two pictures at like strength blur each other: nine slopes of ten have one that leads.
    #[test]
    fn one_direction_leads_nearly_everywhere() {
        let all: Vec<f32> = (35..90).flat_map(|angle| (0..360).map(move |facing| shares(slope(angle as f32, facing as f32)).max_element())).collect();
        let blurred = all.iter().filter(|&&most| most < 0.75).count();
        assert!(blurred * 10 < all.len(), "{blurred} of {}", all.len());
    }

    /// What the switch is for: how much longer than wide a texture's square is drawn.
    #[test]
    fn no_steep_texture_is_drawn_out() {
        let stretch = |n: Vec3, map: &dyn Fn(Vec3) -> Vec2| {
            let (a, b) = n.any_orthonormal_pair();
            let m = Mat2::from_cols(map(a), map(b));
            let (e, f) = ((m.x_axis.x + m.y_axis.y) / 2.0, (m.x_axis.x - m.y_axis.y) / 2.0);
            let (g, h) = ((m.x_axis.y + m.y_axis.x) / 2.0, (m.x_axis.y - m.y_axis.x) / 2.0);
            let (q, r) = (e.hypot(h), f.hypot(g));
            (q + r) / (q - r).abs()
        };
        for facing in (0..360).step_by(15) {
            for angle in [50.0f32, 60.0, 75.0, 89.0] {
                let n = slope(angle, facing as f32);
                let s = shares(n);
                let above = stretch(n, &|p| Vec2::new(p.x, -p.z));
                assert!((above - 1.0 / angle.to_radians().cos()).abs() < above * 0.01, "{above}");
                let most = if s.y > s.z { 1 } else { 2 };
                let side = stretch(n, &|p| uv(p, along(n, most), 1.0));
                assert!(side < 1.85 && (angle < 60.0 || side < above), "{angle} facing {facing}: {side}, from above {above}");
            }
        }
    }

    /// Bevy's `calculate_tbn_mikktspace`: the bitangent is the tangent's sign times N x T. On
    /// level ground N x east is north, where the texture's v grows; here it is upwards, so a
    /// normal map's bumps stay bumps.
    #[test]
    fn the_normal_maps_frame_goes_with_the_textures_directions() {
        for facing in (0..360).step_by(10) {
            let n = slope(70.0, facing as f32);
            let s = shares(n);
            for side in [1u32, 2] {
                if s[side as usize] <= 0.0 {
                    continue;
                }
                let a = along(n, side);
                let t = tangent(n, a);
                let b = n.cross(t);
                assert!((t.length() - 1.0).abs() < 1e-5 && n.dot(t).abs() < 1e-5);
                assert!(uv(t, a, 1.0).x > 0.0, "u grows along the tangent");
                assert!(uv(b, a, 1.0).y > 0.0, "v grows along the bitangent, facing {facing} side {side}");
                assert!(b.y > 0.0);
            }
        }
        // Level ground, whose rule it follows (terrain_world_uv: v grows to the north, -z).
        assert_eq!(Vec3::Y.cross(Vec3::X), Vec3::NEG_Z);
    }

    #[test]
    fn a_bake_copy_never_has_it_and_the_switch_is_one() {
        let mut defs: Vec<ShaderDefVal> = vec!["TERRAIN_ANTI_TILING".into()];
        steep_def(&mut defs, false);
        assert_eq!(defs.len(), 1);
        steep_def(&mut defs, true);
        assert_eq!(defs[1], ShaderDefVal::from(STEEP_DEF));
        let mut bake: Vec<ShaderDefVal> = vec!["SURFACE_BAKE".into()];
        steep_def(&mut bake, true);
        assert_eq!(bake.len(), 1);
        assert_eq!([None, Some("0"), Some("1"), Some(" 1 "), Some("yes")].map(parse), [false, false, true, true, false]);
    }
}
