// Surface detail (surface_detail.rs) [design]: a fine picture shared by all surfaces of one
// kind (stone, wood, ...), laid out in metres over a shape's own pictures and faded out some
// metres from the camera. Read only by nif_material.wesl's main pass with NVF_SURFACE_DETAIL and
// by the ground's (nvforever terrain.wesl) with NVF_GROUND_DETAIL.

@if(NVF_SURFACE_PLACE) import nvf_assets::surface_place::{PlaceFootprint, place_rest, place_along, place_down};

// surface_detail.rs `MAX_LAYERS`.
const LAYERS: u32 = 15u;
// surface_detail.rs `MAX_REGIONS`, `REGION_STEPS`.
const REGIONS: u32 = 4u;
const REGION_STEPS: f32 = 64.0;

struct DetailLayer {
    // x 1 / the picture's true size (game units), y strength of the colour, z of the normal,
    // w of the smoothness.
    strength: vec4<f32>,
    // xy cosine and sine of the picture's turn.
    turn: vec4<f32>,
}

struct DetailUniform {
    // xy the camera distances between which the layer fades out, game units.
    fade: vec4<f32>,
    layers: array<DetailLayer, LAYERS>,
}

// The mesh view's bind group (vendored bevy_pbr mesh_view_bindings.rs
// `NvfSurfaceDetailBindings`), in the layout only in a run with the layer.
@group(0) @binding(62) var<uniform> detail: DetailUniform;
@group(0) @binding(63) var detail_pictures: texture_2d_array<f32>;
@group(0) @binding(64) var detail_sampler: sampler;

// What the fragment's derivatives give, taken before anything can discard: of the texture
// coordinates and of the position (a difference, so relative to the camera or not).
struct DetailFootprint {
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
    p_dx: vec3<f32>,
    p_dy: vec3<f32>,
}

struct DetailSurface {
    // A factor on the linear base colour, 1 on average.
    colour: f32,
    normal: vec3<f32>,
    roughness: f32,
}

// The layer (from 1, 0 none) at a texture coordinate, and in bit 4 its quarter turn
// (surface_detail.rs `SurfaceDetail::lanes`): the whole surface's, or that of the last
// rectangle the coordinate lies in.
fn detail_slot(a: vec4<f32>, b: vec4<f32>, uv: vec2<f32>) -> u32 {
    let cell = min(vec2<u32>(fract(uv) * REGION_STEPS), vec2(63u));
    var slot = 0u;
    for (var i = 0u; i < REGIONS; i += 1u) {
        if b[i] >= 0.0 {
            let r = u32(b[i]);
            let first = vec2(r & 63u, (r >> 6u) & 63u);
            let last = vec2((r >> 12u) & 63u, (r >> 18u) & 63u);
            if all(cell >= first) && all(cell <= last) {
                slot = i + 1u;
            }
        }
    }
    return ((u32(a.z) >> (4u * slot)) & 15u) | (((u32(a.w) >> slot) & 1u) << 4u);
}

// How much of the layer is left at a distance from the camera.
fn detail_fade(distance: f32) -> f32 {
    return 1.0 - smoothstep(detail.fade.x, detail.fade.y, distance);
}

// The surface with its layer. `a` and `b` are the surface's numbers, `scale` the scale the
// shape is drawn at, `fade` the layer's share (above 0), `mip_scale` the view's texture bias
// as a factor on the footprint.
fn detail_surface(a: vec4<f32>, b: vec4<f32>, uv: vec2<f32>, footprint: DetailFootprint, scale: f32, fade: f32, mip_scale: f32, normal: vec3<f32>, roughness: f32) -> DetailSurface {
    let slot = detail_slot(a, b, uv);
    if (slot & 15u) == 0u {
        return DetailSurface(1.0, normal, roughness);
    }
    let index = min((slot & 15u) - 1u, LAYERS - 1u);
    let layer = detail.layers[index];
    // A quarter turn more for a surface whose fibres run across its picture.
    let turn = select(layer.turn.xy, vec2(-layer.turn.y, layer.turn.x), (slot & 16u) != 0u);
    // The coordinate in repeats of the shared picture: units on the surface over its size.
    let units = a.xy * scale * layer.strength.x;
    let across = vec2(turn.x, -turn.y);
    let down = vec2(turn.y, turn.x);
    let at = uv * units;
    let dx = footprint.uv_dx * units;
    let dy = footprint.uv_dy * units;
    let texel = textureSampleGrad(
        detail_pictures,
        detail_sampler,
        vec2(dot(across, at), dot(down, at)),
        index,
        vec2(dot(across, dx), dot(down, dx)) * mip_scale,
        vec2(dot(across, dy), dot(down, dy)) * mip_scale,
    );
    // -1 to 1, and 0 at the stored 128 exactly.
    let d = (texel * 255.0 - 128.0) / 127.0;
    // Smooth things in the surface's picture (a pane, a chrome strip) stay smooth.
    let share = fade * smoothstep(0.2, 0.35, roughness);
    // The surface's own two directions, along and down its picture, from how position and
    // texture coordinate change across the screen; right on mirrored parts too, by the sign.
    let turned = footprint.uv_dx.x * footprint.uv_dy.y - footprint.uv_dy.x * footprint.uv_dx.y;
    let side = select(-1.0, 1.0, turned >= 0.0);
    let along_raw = (footprint.p_dx * footprint.uv_dy.y - footprint.p_dy * footprint.uv_dx.y) * side;
    let down_raw = (footprint.p_dy * footprint.uv_dx.x - footprint.p_dx * footprint.uv_dy.x) * side;
    // The stored tilt (x in alpha, y in green, down the picture), turned back with the picture.
    let tilt = (across * d.a + down * d.g) * layer.strength.z * share;
    let along_dir = along_raw / max(length(along_raw), 1e-20);
    let down_dir = down_raw / max(length(down_raw), 1e-20);
    var out: DetailSurface;
    out.colour = max(1.0 + d.r * layer.strength.y * share, 0.0);
    out.normal = normalize(normal + along_dir * tilt.x + down_dir * tilt.y);
    out.roughness = clamp(roughness - 0.5 * d.b * layer.strength.w * share, 0.0, 1.0);
    return out;
}

// The turn of the picture on a surface laid by place: cosine 4/5, sine 3/5. A turned picture
// that repeats in the world must repeat along the world's axes too, or the camera's place could
// not be taken less whole pictures; with this turn it does after five.
@if(NVF_SURFACE_PLACE || NVF_GROUND_DETAIL) const PLACE_TURN: vec2<f32> = vec2(0.8, 0.6);
@if(NVF_SURFACE_PLACE || NVF_GROUND_DETAIL) const PLACE_PICTURES: f32 = 5.0;

// The layer on a surface laid by place (surface_place.wesl): by the same place, so that the
// grain runs on through a joint as the surface does, and under the borders of its patches.
// `shares` are the surface's sides. The kind is still that of the shape's own picture at `uv`.
@if(NVF_SURFACE_PLACE)
fn detail_surface_by_place(a: vec4<f32>, b: vec4<f32>, uv: vec2<f32>, shares: vec3<f32>, eye: vec3<f32>, from_eye: vec3<f32>, footprint: PlaceFootprint, fade: f32, mip_scale: f32, normal: vec3<f32>, roughness: f32) -> DetailSurface {
    let slot = detail_slot(a, b, uv) & 15u;
    if slot == 0u {
        return DetailSurface(1.0, normal, roughness);
    }
    let index = min(slot - 1u, LAYERS - 1u);
    let layer = detail.layers[index];
    // Whole units, for `place_rest`.
    let size = max(round(1.0 / layer.strength.x), 1.0);
    let at = (place_rest(eye, PLACE_PICTURES * size) + from_eye) / size;
    let dx = footprint.dx * (mip_scale / size);
    let dy = footprint.dy * (mip_scale / size);
    var d = vec2(0.0);
    var tilt = vec3(0.0);
    for (var side = 0u; side < 3u; side += 1u) {
        let share = shares[side];
        if share <= 0.0 {
            continue;
        }
        // The turned picture's two directions in the world.
        let u = place_along(side) * PLACE_TURN.x - place_down(side) * PLACE_TURN.y;
        let v = place_along(side) * PLACE_TURN.y + place_down(side) * PLACE_TURN.x;
        let texel = textureSampleGrad(detail_pictures, detail_sampler, vec2(dot(u, at), dot(v, at)), index, vec2(dot(u, dx), dot(v, dx)), vec2(dot(u, dy), dot(v, dy)));
        let t = (texel * 255.0 - 128.0) / 127.0;
        d += share * t.rb;
        tilt += share * (u * t.a + v * t.g);
    }
    let strength = fade * smoothstep(0.2, 0.35, roughness);
    var out: DetailSurface;
    out.colour = max(1.0 + d.x * layer.strength.y * strength, 0.0);
    out.normal = normalize(normal + tilt * layer.strength.z * strength);
    out.roughness = clamp(roughness - 0.5 * d.y * layer.strength.w * strength, 0.0, 1.0);
    return out;
}

// The layer on the ground, from above and by the place in the world, so that it runs on through
// the borders of its pieces. `kinds` holds the kind of each of the ground's seven textures, four
// bits each (0 none), `shares` how much of each is seen here; one read for each kind that is seen.
@if(NVF_GROUND_DETAIL)
fn detail_ground(kinds: u32, shares: array<f32, 7>, eye: vec2<f32>, from_eye: vec2<f32>, p_dx: vec2<f32>, p_dy: vec2<f32>, fade: f32, mip_scale: f32, normal: vec3<f32>, roughness: f32) -> DetailSurface {
    // Textures of one kind are one: the same grain runs on where they mix.
    var held = array<f32, 16>();
    for (var j = 0u; j < 7u; j += 1u) {
        held[(kinds >> (4u * j)) & 15u] += shares[j];
    }
    held[0] = 0.0;
    // The turned picture's two directions, east and south.
    let u = vec2(PLACE_TURN.x, -PLACE_TURN.y);
    let v = vec2(PLACE_TURN.y, PLACE_TURN.x);
    var colour = 0.0;
    var smoother = 0.0;
    var tilt = vec2(0.0);
    for (var j = 0u; j < 7u; j += 1u) {
        let kind = (kinds >> (4u * j)) & 15u;
        let share = held[kind];
        if share <= 0.0 {
            continue;
        }
        held[kind] = 0.0;
        let layer = detail.layers[kind - 1u];
        // Whole units: the camera's place less whole pictures is then exact in 32 bits
        // (surface_place.wesl `place_rest`).
        let size = max(round(1.0 / layer.strength.x), 1.0);
        let whole = PLACE_PICTURES * size;
        let at = (eye - whole * floor(eye / whole) + from_eye) / size;
        let dx = p_dx * (mip_scale / size);
        let dy = p_dy * (mip_scale / size);
        let texel = textureSampleGrad(detail_pictures, detail_sampler, vec2(dot(u, at), dot(v, at)), kind - 1u, vec2(dot(u, dx), dot(v, dx)), vec2(dot(u, dy), dot(v, dy)));
        let t = (texel * 255.0 - 128.0) / 127.0;
        colour += share * t.r * layer.strength.y;
        smoother += share * t.b * layer.strength.w;
        tilt += share * (u * t.a + v * t.g) * layer.strength.z;
    }
    var out: DetailSurface;
    out.colour = max(1.0 + colour * fade, 0.0);
    out.normal = normalize(normal + vec3(tilt.x, 0.0, tilt.y) * fade);
    out.roughness = clamp(roughness - 0.5 * smoother * fade, 0.0, 1.0);
    return out;
}
