// More than one bounce ([design]): fed.rs puts this behind kernel.wgsl and its calls into `gather`. The reference is
// nvf-rtgi's `fed_gathered`; the arithmetic is that of its `Reader::read` (volume.rs), in its order of roundings.

// fed.rs `Last`: words in this order.
struct Last {
    // The first point that is not of the shell.
    origin: vec3<f32>,
    // One over the way between the points.
    per_spacing: f32,
    // Of the points, without the shell.
    dimensions: vec3<u32>,
    // Off a surface along its geometric normal, before it is read.
    offset: f32,
}

// The volume of the round before, as `store_point` writes one: another texture than `atlas`.
@group(0) @binding(10) var last_volume: texture_3d<f32>;
@group(0) @binding(11) var<uniform> last: Last;

const MOST_SENT_ON: f32 = 0.9;
const LAST_THIN: f32 = 0.25;

// A slab of it at a place of the grid, filtered as volume.rs `sample` does: whole weights, clamped to the edge.
fn last_slab(q: vec3<f32>, slab: u32) -> vec4<f32> {
    let side = last.dimensions + vec3<u32>(2u);
    let atlas_side = vec3<f32>(f32(side.x), f32(side.y), f32(4u * side.z));
    let deep = f32(slab * side.z);
    let t = vec3<f32>(quotient(keep(q.x + 1.5), atlas_side.x), quotient(keep(q.y + 1.5), atlas_side.y), quotient(keep(keep(q.z + 1.5) + deep), atlas_side.z));
    let x = vec3<f32>(keep(times(t.x, atlas_side.x) - 0.5), keep(times(t.y, atlas_side.y) - 0.5), keep(times(t.z, atlas_side.z) - 0.5));
    let low = floor(x);
    let share = vec3<f32>(keep(x.x - low.x), keep(x.y - low.y), keep(x.z - low.z));
    let rest = vec3<f32>(keep(1.0 - share.x), keep(1.0 - share.y), keep(1.0 - share.z));
    var out4 = vec4<f32>(0.0);
    for (var i = 0u; i < 8u; i++) {
        let up = vec3<u32>(i & 1u, (i >> 1u) & 1u, (i >> 2u) & 1u);
        let part3 = select(rest, share, up == vec3<u32>(1u));
        let part = times(times(part3.x, part3.y), part3.z);
        let at = clamp(low + vec3<f32>(up), vec3<f32>(0.0), atlas_side - vec3<f32>(1.0));
        let texel = textureLoad(last_volume, vec3<i32>(at), 0);
        out4 = vec4<f32>(keep(out4.x + times(part, texel.x)), keep(out4.y + times(part, texel.y)), keep(out4.z + times(part, texel.z)), keep(out4.w + times(part, texel.w)));
    }
    return out4;
}

// The light around a surface over pi, as the last volume has it (volume.rs `Read::e`): 0 outside, or where no point
// counts.
fn last_light(spot: vec3<f32>, g: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let off = vec3<f32>(keep(spot.x + times(g.x, last.offset)), keep(spot.y + times(g.y, last.offset)), keep(spot.z + times(g.z, last.offset)));
    let q = vec3<f32>(times(keep(off.x - last.origin.x), last.per_spacing), times(keep(off.y - last.origin.y), last.per_spacing), times(keep(off.z - last.origin.z), last.per_spacing));
    if !(all(q > vec3<f32>(-1.0)) && all(q < vec3<f32>(last.dimensions))) {
        return vec3<f32>(0.0);
    }
    let c0 = last_slab(q, 0u);
    let cx = last_slab(q, 1u);
    let cy = last_slab(q, 2u);
    let cz = last_slab(q, 3u);
    let w = quotient(1.0, max(c0.w, LAST_THIN));
    var e = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k++) {
        let sum = keep(keep(keep(c0[k] + times(cx[k], n.x)) + times(cy[k], n.y)) + times(cz[k], n.z));
        e[k] = max(times(w, sum), 0.0);
    }
    return e;
}

// What a surface of albedo `a` sends on of the light around it, `e` (nvf-rtgi gather.rs `again`).
fn sent_on(a: vec3<f32>, e: vec3<f32>) -> vec3<f32> {
    let held = clamp(a, vec3<f32>(0.0), vec3<f32>(MOST_SENT_ON));
    return vec3<f32>(times(held.x, e.x), times(held.y, e.y), times(held.z, e.z));
}
