// Steep ground (nvf-assets terrain_steep.rs; NVF_STEEP_GROUND=1, the definition
// TERRAIN_STEEP) [design]. The landscape's textures lie from above, so a slope draws them out
// into streaks: 1.2 times at 35 degrees, 1.6 at 50, 3 at 70. Between those two angles the same
// textures, at the same size, go over to lying on the world's two upright planes, and above
// the second nothing is read from above. Plain WGSL on purpose, without imports or
// conditions: terrain_steep.rs mirrors it on the CPU.

// The normal's height (its y, up) at 35 and at 50 degrees of slope.
const STEEP_FROM: f32 = 0.819152;
const STEEP_FULL: f32 = 0.642788;
// A direction's part below this fades to 0 and is not read.
const STEEP_FAINT: f32 = 0.02;

// How much of the ground with the unit normal `n` (Bevy world: y up) is read from above (x),
// on the plane across world x (y) and on the plane across world z (z). They sum to 1. Exactly
// (1, 0, 0) up to 35 degrees; exactly 0 from above from 50 degrees on. The parts are taken to
// the fourth power and made to sum to 1 again: where two pictures lie over each other at like
// strength neither has its stones left, so that band is kept narrow.
fn steep_shares(n: vec3<f32>) -> vec3<f32> {
    let side = 1.0 - smoothstep(STEEP_FULL, STEEP_FROM, n.y);
    let level = n.xz * n.xz;
    let total = level.x + level.y;
    if side <= 0.0 || total <= 0.0 {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    let soft = vec3<f32>(1.0 - side, side * level / total);
    let squared = soft * soft;
    let sharp = squared * squared;
    let kept = max(sharp / (sharp.x + sharp.y + sharp.z) - STEEP_FAINT, vec3<f32>(0.0));
    return kept / (kept.x + kept.y + kept.z);
}

// The level direction in which a texture runs (its u) on the plane across world x (`side` 1)
// or world z (2), so that upwards (its v), seen from outside, is on the same hand of it as
// north is of east on level ground.
fn steep_along(n: vec3<f32>, side: u32) -> vec3<f32> {
    if side == 1u {
        return vec3<f32>(0.0, 0.0, select(1.0, -1.0, n.x >= 0.0));
    }
    return vec3<f32>(select(-1.0, 1.0, n.z >= 0.0), 0.0, 0.0);
}

// The texture coordinate of the point `p`, or its change of the change `p`, on that plane,
// for textures repeating every `repeat` world units (as terrain_sampling.wesl
// `terrain_world_uv` on level ground).
fn steep_uv(p: vec3<f32>, along: vec3<f32>, repeat: f32) -> vec2<f32> {
    return vec2<f32>(dot(p, along), p.y) / repeat;
}

// `along` laid into the surface: the tangent of its normal maps there.
fn steep_tangent(n: vec3<f32>, along: vec3<f32>) -> vec3<f32> {
    return normalize(along - n * dot(n, along));
}
