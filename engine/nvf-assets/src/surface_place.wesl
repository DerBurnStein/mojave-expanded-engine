// Surfaces laid by place (surface_place.rs) [design]: a repeating picture of one kind (rock,
// asphalt, ...) laid by where a surface is in the world, from above or from three sides, not by
// the shape's texture coordinates. It runs on through every joint between two shapes. Read only
// by nif_material.wesl's main pass with NVF_SURFACE_PLACE.
//
// The rule from a place to the pictures is `place_lookup`, `place_near_share` and
// `place_shade`, and nothing else; surface_place.rs has the same three for the processor, with
// the tests. Whatever moves a surface's corners by its height has to ask the same ones.

import bevy_pbr::render::mesh_functions::get_tag;

// surface_place.rs `MAX_KINDS`, `TAG_KIND`; `TAG_TINT` starts at this bit, a byte a colour, 128
// for 1.
const KINDS: u32 = 15u;
const TAG_KIND: u32 = 15u;
const TAG_TINT_SHIFT: u32 = 8u;
// The power the normal's parts are raised to: how narrow the bands are in which two sides mix.
const SIDE_POWER: f32 = 8.0;
// A side with less than this share of the sum is not read.
const LEAST_SHARE: f32 = 0.05;
// So many border widths from a patch's border only the nearest patch is seen, however high the
// next one's stones are.
const BORDER_END: f32 = 1.25;
// A patch's middle lies in its cell from here on each axis, and this far beyond at most: the
// nearest patches of any place are then among the eight cells around it.
const MIDDLE_FROM: f32 = 0.3;
const MIDDLE_SPREAD: f32 = 0.4;

struct PlaceKind {
    // x the picture's size (whole game units), y 1 / it, z 1 from three sides, 0 from above
    // alone, w the height's depth in units from black to white.
    size: vec4<f32>,
    // x the width of a patch's cell (whole units, 0 for no patches), y of the border between
    // two, z 1 where half of the patches are turned left to right.
    shift: vec4<f32>,
    // x how strong the light and dark areas are, y their width (whole units). zw kept for corners
    // moved by height: the height they start to rise from, and 1 / the span to the highest.
    shade: vec4<f32>,
}

struct PlaceUniform {
    // Kept for corners moved by height: xy the distances it fades between, z the most a steep
    // face's move, w a flat one's (surface_place.rs `HEIGHT`).
    height: vec4<f32>,
    kinds: array<PlaceKind, KINDS>,
}

// The mesh view's bind group (vendored bevy_pbr mesh_view_bindings.rs
// `NvfSurfacePlaceBindings`), in the layout only in a run with the setting. 69 is kept for the
// player's eye.
@group(0) @binding(65) var<uniform> place: PlaceUniform;
@group(0) @binding(66) var place_colours: texture_2d_array<f32>;
@group(0) @binding(67) var place_reliefs: texture_2d_array<f32>;
@group(0) @binding(68) var place_sampler: sampler;

// What the fragment's derivatives give, taken before anything can discard, and of the place
// itself: the patches' offsets jump at their borders.
struct PlaceFootprint {
    dx: vec3<f32>,
    dy: vec3<f32>,
}

// What to read for a place.
struct PlaceLookup {
    // The three sides' shares, 1 in all: x the side seen along the world's x, y from above, z
    // along z.
    shares: vec3<f32>,
    // The place in pictures, less whole ones.
    at: vec3<f32>,
    // The nearest patch and the next: xy where in the picture it starts, z -1 where it is turned
    // left to right, else 1.
    near: vec3<f32>,
    next: vec3<f32>,
    // How far inside the nearest patch, in border widths: 0 on the border, `BORDER_END` and more
    // where the next one is not seen.
    inside: f32,
}

struct PlaceSurface {
    colour: vec3<f32>,
    height: f32,
    normal: vec3<f32>,
    roughness: f32,
    occlusion: f32,
    // How many texels were read, for the view of them.
    @if(NVF_SURFACE_PLACE_READS) reads: f32,
}

// A place's rest over whole pictures of `size` units. Exact in 32 bits: `size` is whole and a
// place below 2^24 units is a whole number of its own steps, so the product and the difference
// are both numbers a 32-bit float holds (surface_place.rs tests this). Only a place within one
// picture before the origin is rounded, to a 2^24th of the picture. A quotient rounded over
// a whole number only gives a rest one picture off, which shows the same picture.
fn place_rest(at: vec3<f32>, size: f32) -> vec3<f32> {
    return at - size * floor(at / size);
}

// A cell of a lattice of whole `size` units, exact at any distance: its number, and where in it
// the place is.
struct PlaceCell {
    cell: vec3<i32>,
    at: vec3<f32>,
}

// The cell of a place `from_eye` of `eye`; with `middle` 0.5 the first of the two cells on each
// axis whose middles are around it.
fn place_cell(eye: vec3<f32>, from_eye: vec3<f32>, size: f32, middle: f32) -> PlaceCell {
    let whole = floor(eye / size);
    let q = (eye - size * whole + from_eye) / size;
    let first = floor(q - middle);
    return PlaceCell(vec3<i32>(whole) + vec3<i32>(first), q - first);
}

// Three numbers from 0 to 1 for a cell, the same in every run (the hash "pcg3d").
fn place_hash(cell: vec3<i32>) -> vec3<u32> {
    var v = bitcast<vec3<u32>>(cell) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}
// The upper 24 bits: as many as a 32-bit float holds, so nothing is rounded.
fn place_unit(hash: vec3<u32>) -> vec3<f32> {
    return vec3<f32>(hash >> vec3(8u)) / 16777216.0;
}

fn place_shares(normal: vec3<f32>, three: bool) -> vec3<f32> {
    if !three {
        return vec3(0.0, 1.0, 0.0);
    }
    var w = pow(abs(normal), vec3(SIDE_POWER));
    w /= max(w.x + w.y + w.z, 1e-20);
    // The small ones are left out, so most fragments read one side.
    w = max(w - LEAST_SHARE, vec3(0.0));
    return w / max(w.x + w.y + w.z, 1e-20);
}

fn place_patch(cell: vec3<i32>, mirror: bool) -> vec3<f32> {
    let hash = place_hash(cell + vec3(17, 59, 83));
    return vec3(place_unit(hash).xy, select(1.0, -1.0, mirror && (hash.z & 1u) == 1u));
}

// The pictures of the kind `k` for a place `from_eye` of `eye`, on a face with the unit normal
// `normal`. The world is cut into patches, one for all three sides, and each shows the picture
// from a place of its own: a large picture's repeat is not seen then.
fn place_lookup(k: PlaceKind, normal: vec3<f32>, eye: vec3<f32>, from_eye: vec3<f32>) -> PlaceLookup {
    var out: PlaceLookup;
    out.shares = place_shares(normal, k.size.z > 0.5);
    out.at = (place_rest(eye, k.size.x) + from_eye) * k.size.y;
    out.near = vec3(0.0, 0.0, 1.0);
    out.next = out.near;
    out.inside = BORDER_END;
    let size = k.shift.x;
    if size <= 0.0 {
        return out;
    }
    let first = place_cell(eye, from_eye, size, 0.5);
    // The three nearest middles' distances, in cells, and the two nearest cells.
    var d = vec3(1e9);
    var near = first.cell;
    var next = first.cell;
    for (var i = 0u; i < 8u; i += 1u) {
        let corner = vec3(i & 1u, (i >> 1u) & 1u, i >> 2u);
        let cell = first.cell + vec3<i32>(corner);
        let middle = vec3<f32>(corner) + MIDDLE_FROM + MIDDLE_SPREAD * place_unit(place_hash(cell));
        let far = distance(first.at, middle);
        if far < d.x {
            d = vec3(far, d.x, d.y);
            next = near;
            near = cell;
        } else if far < d.y {
            d = vec3(d.x, far, d.y);
            next = cell;
        } else if far < d.z {
            d.z = far;
        }
    }
    out.near = place_patch(near, k.shift.z > 0.5);
    out.next = place_patch(next, k.shift.z > 0.5);
    // Where a third patch comes as near as the next one, the border is narrower: the next one is
    // not seen any more where the third takes its place, so no line is cut there.
    let border = min(k.shift.y, (d.z - d.x) * size / BORDER_END);
    out.inside = (d.y - d.x) * size / max(border, 1e-4);
    return out;
}

// The nearest patch's share of what is seen: at a border the higher stone wins. The heights are
// the colours' alphas, 0 to 1.
fn place_near_share(inside: f32, near_height: f32, next_height: f32) -> f32 {
    return clamp(0.5 + 2.0 * inside + 2.0 * (near_height - next_height), 0.0, 1.0);
}

// Soft noise from -1 to 1 over a lattice of `size` units.
fn place_noise(eye: vec3<f32>, from_eye: vec3<f32>, size: f32) -> f32 {
    let first = place_cell(eye, from_eye, size, 0.0);
    let t = first.at * first.at * (3.0 - 2.0 * first.at);
    var sum = 0.0;
    for (var i = 0u; i < 8u; i += 1u) {
        let corner = vec3(i & 1u, (i >> 1u) & 1u, i >> 2u);
        let share = select(1.0 - t, t, corner == vec3(1u));
        sum += share.x * share.y * share.z * (2.0 * place_unit(place_hash(first.cell + vec3<i32>(corner) + vec3(101, 211, 307))).x - 1.0);
    }
    return sum;
}

// The factor on the colour that makes large areas a little lighter or darker.
fn place_shade(k: PlaceKind, eye: vec3<f32>, from_eye: vec3<f32>) -> f32 {
    if k.shade.x <= 0.0 {
        return 1.0;
    }
    return 1.0 + k.shade.x * (0.6 * place_noise(eye, from_eye, k.shade.y) + 0.4 * place_noise(eye, from_eye, 0.5 * k.shade.y));
}

// A side's two directions in the world: along its picture and down it. The same two whether the
// surface faces along the axis or against it, so a tilt along them is right on both.
fn place_along(side: u32) -> vec3<f32> {
    return select(vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), side == 0u);
}
fn place_down(side: u32) -> vec3<f32> {
    return select(vec3(0.0, -1.0, 0.0), vec3(0.0, 0.0, 1.0), side == 1u);
}

// The number of the kind (from 1) an instance is laid by, 0 for the shape's own coordinates:
// only what never moves has one (nvforever surface_by_place.rs). 0 too for a kind without a
// size, as on a graphics card that cannot read the pictures.
fn place_kind(instance_index: u32) -> u32 {
    let kind = get_tag(instance_index) & TAG_KIND;
    return select(0u, kind, kind != 0u && place.kinds[max(kind, 1u) - 1u].size.x > 0.0);
}

// The colour an instance's surface is tinted by, 1 unless its line in the list says otherwise.
fn place_tint(instance_index: u32) -> vec3<f32> {
    let t = get_tag(instance_index) >> TAG_TINT_SHIFT;
    return vec3(f32(t & 255u), f32((t >> 8u) & 255u), f32((t >> 16u) & 255u)) / 128.0;
}

// `place_lookup` for the kind with the number `kind` (not 0).
fn place_lookup_of(kind: u32, normal: vec3<f32>, eye: vec3<f32>, from_eye: vec3<f32>) -> PlaceLookup {
    return place_lookup(place.kinds[kind - 1u], normal, eye, from_eye);
}

// A side's coordinate, or its change across the screen, in the picture of a patch turned by
// `turned` (1 or -1).
fn place_uv(side: u32, at: vec3<f32>, turned: f32) -> vec2<f32> {
    return vec2(dot(place_along(side), at) * turned, dot(place_down(side), at));
}

fn place_colour(index: u32, side: u32, shown: vec3<f32>, at: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    return textureSampleGrad(place_colours, place_sampler, place_uv(side, at, shown.z) + shown.xy, index, place_uv(side, dx, shown.z), place_uv(side, dy, shown.z));
}

// Red the roughness, blue the occlusion, green the tilt down, alpha the tilt across, the tilts
// from -1 to 1 and 0 at the stored 128 exactly.
fn place_relief(index: u32, side: u32, shown: vec3<f32>, at: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    let r = textureSampleGrad(place_reliefs, place_sampler, place_uv(side, at, shown.z) + shown.xy, index, place_uv(side, dx, shown.z), place_uv(side, dy, shown.z));
    let tilt = (r.ag * 255.0 - 128.0) / 127.0;
    return vec4(r.r, tilt.y, r.b, tilt.x * shown.z);
}

// The surface of the kind with the number `kind` (not 0) at a place `from_eye` of `eye`, whose
// pictures are `found`, on a face with the unit normal `normal`.
fn place_surface(kind: u32, found: PlaceLookup, eye: vec3<f32>, from_eye: vec3<f32>, footprint: PlaceFootprint, mip_scale: f32, normal: vec3<f32>) -> PlaceSurface {
    let index = kind - 1u;
    let k = place.kinds[index];
    let dx = footprint.dx * k.size.y * mip_scale;
    let dy = footprint.dy * k.size.y * mip_scale;
    var out: PlaceSurface;
    var near = vec4(0.0);
    for (var side = 0u; side < 3u; side += 1u) {
        if found.shares[side] > 0.0 {
            near += found.shares[side] * place_colour(index, side, found.near, found.at, dx, dy);
            @if(NVF_SURFACE_PLACE_READS) out.reads += 1.0;
        }
    }
    // The next patch is read only where its highest stone could still be seen, and the relief
    // only of what is seen.
    var next = near;
    var share = 1.0;
    if found.inside + near.a < BORDER_END {
        next = vec4(0.0);
        for (var side = 0u; side < 3u; side += 1u) {
            if found.shares[side] > 0.0 {
                next += found.shares[side] * place_colour(index, side, found.next, found.at, dx, dy);
                @if(NVF_SURFACE_PLACE_READS) out.reads += 1.0;
            }
        }
        share = place_near_share(found.inside, near.a, next.a);
    }
    var relief = vec2(0.0);
    var tilt = vec3(0.0);
    for (var side = 0u; side < 3u; side += 1u) {
        if found.shares[side] <= 0.0 {
            continue;
        }
        var r = vec4(0.0);
        if share > 0.0 {
            r += share * place_relief(index, side, found.near, found.at, dx, dy);
            @if(NVF_SURFACE_PLACE_READS) out.reads += 1.0;
        }
        if share < 1.0 {
            r += (1.0 - share) * place_relief(index, side, found.next, found.at, dx, dy);
            @if(NVF_SURFACE_PLACE_READS) out.reads += 1.0;
        }
        relief += found.shares[side] * r.rb;
        tilt += found.shares[side] * (place_along(side) * r.a + place_down(side) * r.g);
    }
    let colour = mix(next, near, share);
    out.colour = colour.rgb * place_shade(k, eye, from_eye);
    out.height = colour.a;
    out.normal = normalize(normal + tilt);
    out.roughness = relief.x;
    out.occlusion = relief.y;
    return out;
}

// NVF_SURFACE_PLACE_VIEW=reads: how many texels a fragment read of the shared pictures. Blue up
// to 2, green 3, yellow 4 to 6, orange 7 to 9, red from 10.
@if(NVF_SURFACE_PLACE_READS)
fn place_reads_colour(reads: f32) -> vec3<f32> {
    if reads < 2.5 { return vec3(0.02, 0.1, 0.8); }
    if reads < 3.5 { return vec3(0.02, 0.6, 0.05); }
    if reads < 6.5 { return vec3(0.8, 0.7, 0.02); }
    if reads < 9.5 { return vec3(0.9, 0.25, 0.01); }
    return vec3(0.8, 0.01, 0.01);
}
