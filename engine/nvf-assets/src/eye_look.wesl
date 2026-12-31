// The eyes of people, drawn as eyes (NVF_EYE_LOOK; eye_look.rs) [design]. On an eye beside NVF_EYE,
// where the mesh brings the coordinates of a round iris (eye_look.rs `bake`), and on a face beside
// NVF_SKIN_SSS, for the lower lid's edge.
//
// `at` is a place on the eye as seen along its gaze, from the middle of the iris in radii of the
// iris, to the right and down as the picture goes. `uv` is the picture's own coordinate, by which
// the lids lie: on every head of the game the opening between them is from v 0.33 to 0.62
// [observed]. `fine` is a drawn pixel's width in radii of the iris: what is smaller fades, so that
// a far eye does not flicker.
import nvf_assets::nif_surface_bindings::{base_color_size, base_color_texel_level};

// The iris in every eye picture of the game (nif_material.wesl EYE_IRIS_CENTRE, EYE_IRIS_RADIUS).
const EYE_LOOK_CENTRE: vec2<f32> = vec2(0.50, 0.44);
const EYE_LOOK_RADIUS: f32 = 0.19;
// Where the picture is read by its own coordinates again, in radii: beyond, it goes round the ball.
const EYE_LOOK_ROUND_TO: f32 = 1.15;
const EYE_LOOK_PICTURE_FROM: f32 = 1.9;
// The iris below the cornea and the cornea's refraction (nif_material.wesl EYE_IRIS_DEPTH,
// EYE_CORNEA_ETA).
const EYE_LOOK_DEPTH: f32 = 0.17;
const EYE_LOOK_ETA: f32 = 0.7267;
// The pupil's radius, half the width of its edge, and what it keeps of the iris's colour.
const EYE_LOOK_PUPIL: f32 = 0.31;
const EYE_LOOK_PUPIL_EDGE: f32 = 0.05;
const EYE_LOOK_PUPIL_KEEP: f32 = 0.03;
// Half the width of the iris's own edge.
const EYE_LOOK_EDGE: f32 = 0.08;
// The iris's light by the pupil and at its rim, how much stronger its colour is than the picture's
// (which is painted pale for a face without light of its own), and how deep its fibres are.
const EYE_LOOK_INNER: f32 = 1.65;
const EYE_LOOK_RIM: f32 = 0.50;
const EYE_LOOK_COLOUR: f32 = 1.4;
const EYE_LOOK_FIBRES: f32 = 0.28;
// The white: the picture's, a little yellow, and a little darker.
const EYE_LOOK_WHITE: vec3<f32> = vec3(0.966, 0.892, 0.828);
// The lids' shade: under the upper one, at the lower one, in the corners; and the least light left.
const EYE_LOOK_LID: f32 = 0.60;
const EYE_LOOK_LOWER: f32 = 0.30;
const EYE_LOOK_CORNER: f32 = 0.42;
const EYE_LOOK_LEAST: f32 = 0.22;
// How hollow the iris is lit (nif_material.wesl `eye_iris_normal`: 1.15 there made its lower half
// as light as the white under a high sun).
const EYE_LOOK_HOLLOW: f32 = 0.45;
// The clear coat's strength and roughness, over the iris and over the white. Bevy's coat reflects
// 0.04 seen straight on, a cornea 0.025.
const EYE_LOOK_COAT: vec2<f32> = vec2(0.41, 0.18);
const EYE_LOOK_COAT_ROUGH: vec2<f32> = vec2(0.10, 0.20);
// The eyeball's radius, game units (nvforever sss.wesl NVF_GLINT_BALL).
const EYE_LOOK_BALL: f32 = 0.84;
// How much of its light the lower lid's edge loses.
const EYE_LOOK_LID_EDGE: f32 = 0.55;

// The step from `at` to the place of the iris that is seen there through the cornea
// (nif_material.wesl `eye_iris_shift`, in the round iris's coordinates).
fn eye_look_shift(at: vec2<f32>, dp_dx: vec3<f32>, dp_dy: vec3<f32>, dat_dx: vec2<f32>, dat_dy: vec2<f32>, n: vec3<f32>, v: vec3<f32>) -> vec2<f32> {
    let r = length(at);
    let dp2perp = cross(dp_dy, n);
    let dp1perp = cross(n, dp_dx);
    let det = dot(dp_dx, dp2perp);
    if r >= 1.0 || abs(det) < 1e-12 {
        return vec2(0.0);
    }
    let grad_x = (dp2perp * dat_dx.x + dp1perp * dat_dy.x) / det;
    let grad_y = (dp2perp * dat_dx.y + dp1perp * dat_dy.y) / det;
    let t = refract(-v, n, EYE_LOOK_ETA);
    let down = max(-dot(t, n), 0.25);
    let along = (t + n * down) * (EYE_LOOK_DEPTH * (1.0 - r * r) / down);
    return vec2(dot(grad_x, along), dot(grad_y, along));
}

// The mean colours of the picture's white (x 0) and of its iris (x 1), read where a texel is a 32nd
// of the picture: beside and below the iris, for the pictures are black above it.
fn eye_look_tone(ii: u32, x: u32) -> vec3<f32> {
    let size = vec2<f32>(base_color_size(ii));
    let level = max(log2(max(size.x, size.y) / 32.0), 0.0);
    if x == 0u {
        return (base_color_texel_level(ii, EYE_LOOK_CENTRE + 1.3 * EYE_LOOK_RADIUS * vec2(0.8660254, 0.5), level).rgb
            + base_color_texel_level(ii, EYE_LOOK_CENTRE + 1.3 * EYE_LOOK_RADIUS * vec2(0.0, 1.0), level).rgb
            + base_color_texel_level(ii, EYE_LOOK_CENTRE + 1.3 * EYE_LOOK_RADIUS * vec2(-0.8660254, 0.5), level).rgb) / 3.0;
    }
    return (base_color_texel_level(ii, EYE_LOOK_CENTRE + 0.68 * EYE_LOOK_RADIUS * vec2(1.0, 0.0), level).rgb
        + base_color_texel_level(ii, EYE_LOOK_CENTRE + 0.68 * EYE_LOOK_RADIUS * vec2(0.5, 0.8660254), level).rgb
        + base_color_texel_level(ii, EYE_LOOK_CENTRE + 0.68 * EYE_LOOK_RADIUS * vec2(-0.5, 0.8660254), level).rgb
        + base_color_texel_level(ii, EYE_LOOK_CENTRE + 0.68 * EYE_LOOK_RADIUS * vec2(-1.0, 0.0), level).rgb) / 4.0;
}

// Where in the picture `at` lies.
fn eye_look_picture(at: vec2<f32>, uv: vec2<f32>) -> vec2<f32> {
    return mix(EYE_LOOK_CENTRE + EYE_LOOK_RADIUS * at, uv, smoothstep(EYE_LOOK_ROUND_TO, EYE_LOOK_PICTURE_FROM, length(at)));
}

// How much of `at` is iris: 1 on it, 0 on the white.
fn eye_look_iris(at: vec2<f32>, fine: f32) -> f32 {
    let edge = max(EYE_LOOK_EDGE, 0.5 * fine);
    return 1.0 - smoothstep(1.0 - edge, 1.0 + edge, length(at));
}

// The light the lids leave the eye: red is dimmed least, blue most.
fn eye_look_shade(uv: vec2<f32>) -> vec3<f32> {
    let upper = EYE_LOOK_LID * (1.0 - smoothstep(0.31, 0.50, uv.y));
    let lower = EYE_LOOK_LOWER * smoothstep(0.54, 0.64, uv.y);
    let corner = EYE_LOOK_CORNER * smoothstep(0.18, 0.36, abs(uv.x - 0.5));
    return pow(vec3(max(1.0 - upper - lower - corner, EYE_LOOK_LEAST)), vec3(0.82, 0.96, 1.10));
}

fn eye_look_hash(x: i32, y: i32) -> f32 {
    var h = (u32(x) * 1597334677u) ^ (u32(y) * 3812015801u);
    h *= 0x27d4eb2du;
    h ^= h >> 15u;
    return f32(h) * (1.0 / 4294967295.0);
}

// Smooth noise round the iris: `turn` once round it, in `around` cells, and `depth` cells outward.
fn eye_look_noise(turn: f32, depth: f32, around: i32, row: i32) -> f32 {
    let x = turn * f32(around);
    let i = i32(floor(x));
    let j = i32(floor(depth));
    let f = smoothstep(0.0, 1.0, fract(x));
    let g = smoothstep(0.0, 1.0, fract(depth));
    let a = (i % around + around) % around;
    let b = (a + 1) % around;
    return mix(mix(eye_look_hash(a, j + row), eye_look_hash(b, j + row), f), mix(eye_look_hash(a, j + 1 + row), eye_look_hash(b, j + 1 + row), f), g);
}

// The iris's fibres, a factor round 1: none where a pixel is as wide as they are.
fn eye_look_fibres(at: vec2<f32>, fine: f32) -> f32 {
    let r = length(at);
    let depth = EYE_LOOK_FIBRES * smoothstep(0.22, 0.45, r) * (1.0 - smoothstep(0.86, 1.0, r)) * (1.0 - smoothstep(0.04, 0.12, fine));
    if depth <= 0.0 {
        return 1.0;
    }
    let straight = atan2(at.y, at.x) / 6.2831853 + 0.5;
    let turn = straight + 0.012 * (eye_look_noise(straight, r * 4.0, 24, 40) - 0.5);
    let strands = 0.6 * eye_look_noise(turn, r * 2.5, 72, 0) + 0.4 * eye_look_noise(turn, r * 4.0, 168, 20);
    return 1.0 + depth * (2.0 * smoothstep(0.2, 0.8, strands) - 1.0);
}

// The eye's colour at `at` before the lids' shade: `picture` is the picture's there, `white` and
// `iris` its tones (`eye_look_tone`). The pictures are black in their upper half, as the lid's
// shadow was painted, so the white comes from its tone, with the picture's own veins below; a white
// painted red or milky stays as it is. The iris is the picture's in its own colour, light by the
// pupil and dark at the rim.
fn eye_look_color(picture: vec3<f32>, white: vec3<f32>, iris: vec3<f32>, at: vec2<f32>, uv: vec2<f32>, fine: f32) -> vec3<f32> {
    let weights = vec3(0.2126, 0.7152, 0.0722);
    let r = length(at);
    let tone = max(white, vec3(1e-4));
    let veins = smoothstep(0.10, 0.55, dot(picture, weights) / dot(tone, weights)) * smoothstep(0.42, 0.56, uv.y) * smoothstep(1.12, 1.35, r);
    let most = max(tone.r, max(tone.g, tone.b));
    let painted = smoothstep(0.35, 0.60, (most - min(tone.r, min(tone.g, tone.b))) / most);
    var ball = tone * EYE_LOOK_WHITE * mix(vec3(1.0), clamp(picture / tone, vec3(0.45), vec3(1.6)), veins);
    ball = mix(ball, picture, painted);
    ball *= mix(vec3(1.0), vec3(1.0, 0.74, 0.68), 0.5 * smoothstep(0.20, 0.36, abs(uv.x - 0.5)));
    let drawn = mix(iris, clamp(picture, 0.5 * iris, 1.6 * iris), 0.6);
    let light = dot(drawn, weights);
    var ring = max(light + (drawn - light) * EYE_LOOK_COLOUR, vec3(0.15 * light));
    ring *= mix(EYE_LOOK_INNER, EYE_LOOK_RIM, smoothstep(0.35, 1.0, r)) * eye_look_fibres(at, fine);
    let edge = max(EYE_LOOK_PUPIL_EDGE, 0.5 * fine);
    ring *= mix(EYE_LOOK_PUPIL_KEEP, 1.0, smoothstep(EYE_LOOK_PUPIL - edge, EYE_LOOK_PUPIL + edge, r));
    return mix(ball, ring, eye_look_iris(at, fine));
}

// The normal the iris is lit by, a shallow bowl round `gaze`, where `share` of the place is iris.
fn eye_look_normal(n: vec3<f32>, gaze: vec3<f32>, share: f32) -> vec3<f32> {
    let ahead = dot(n, gaze);
    let bowl = normalize(gaze * max(ahead, 0.35) - (n - gaze * ahead) * EYE_LOOK_HOLLOW);
    return normalize(mix(n, bowl, share));
}

// The cornea's clear coat at `r` radii from the middle: its strength and its roughness. A pixel
// `pixel` game units wide holds normals that far apart on the ball, and the highlight is no
// narrower than they spread it (Kaplanyan et al. 2016, Tokuyoshi and Kaplanyan 2019): as much light
// in all, and none that flares up and goes out from picture to picture while a head turns.
fn eye_look_coat(r: f32, pixel: f32) -> vec2<f32> {
    let out = smoothstep(0.95, 1.35, r);
    let rough = mix(EYE_LOOK_COAT_ROUGH.x, EYE_LOOK_COAT_ROUGH.y, out);
    let spread = pixel / EYE_LOOK_BALL;
    return vec2(mix(EYE_LOOK_COAT.x, EYE_LOOK_COAT.y, out), sqrt(sqrt(rough * rough * rough * rough + min(0.5 * spread * spread, 0.18))));
}

// On a face: what the lower lid's edge keeps of its light. The edge is a ledge that looks up, under
// the brow and the lashes, and nothing in the lighting knows of them. Its place in the head's
// picture is the same on every head of the game [observed]; `up` is how far it looks up.
fn eye_look_lid(uv: vec2<f32>, up: f32) -> vec3<f32> {
    let left = smoothstep(0.350, 0.372, uv.x) * (1.0 - smoothstep(0.430, 0.447, uv.x));
    let right = smoothstep(0.553, 0.570, uv.x) * (1.0 - smoothstep(0.628, 0.650, uv.x));
    let edge = smoothstep(0.391, 0.3955, uv.y) * (1.0 - smoothstep(0.4035, 0.4105, uv.y));
    return pow(vec3(1.0 - EYE_LOOK_LID_EDGE * max(left, right) * edge * smoothstep(0.15, 0.60, up)), vec3(0.80, 1.0, 1.02));
}
