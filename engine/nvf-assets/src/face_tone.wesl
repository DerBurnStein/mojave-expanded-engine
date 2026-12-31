// The face in the tone of the same person's body (NVF_FACE_TONE, only with NVF_FACE_TINT and
// FACEGEN_TINT; face_tone.rs) [design]. All colours here are stored values, 0..255, but for what
// the pictures give and take.
import nvf_assets::face_tint::{face_tint_light, face_tint_share, face_tint_tone, face_tint_skin, FACE_TINT_KEEP, FACE_TINT_RISE, FACE_TINT_LEAST, FACE_TINT_HAIR};
import nvf_assets::nif_surface_bindings::{base_color_size, base_color_texel_level, facegen_note, facegen_neck_note};
import bevy_render::color_operations::{linear_to_srgb, srgb_to_linear};

// A very dark brown skin: a body whose tint would leave it darker goes over to it, and its face
// with it.
const FACE_TONE_DARKEST_RED: f32 = 64.0;
const FACE_TONE_DARKEST_GREEN: f32 = 42.0;
const FACE_TONE_DARKEST_BLUE: f32 = 29.0;
// The light of the body beside that of the picture's skin: up to the first the face takes the
// body's tone, from the second on it keeps its own, as the game has it.
const FACE_TONE_DARK: f32 = 0.45;
const FACE_TONE_LIGHT: f32 = 0.8;
// The steps of a face in the body's tone go by this power of the light of its skin: at 1 they
// would weigh as much as on the picture, and a dark face would look flat.
const FACE_TONE_CONTRAST: f32 = 0.75;
// The oil on a face as a share of what its picture says, and the most of it.
const FACE_TONE_OIL: f32 = 0.5;
const FACE_TONE_OIL_MOST: f32 = 0.3;
// The reflectance of the darkest skins as a share of a light one's, and the light (linear) of the
// skin where that begins and ends.
const FACE_TONE_SHINE: f32 = 0.75;
const FACE_TONE_SHINE_DARK: f32 = 0.02;
const FACE_TONE_SHINE_LIGHT: f32 = 0.12;

// A skin that would be `sum`: darker than the darkest brown it goes over to that brown, and w says
// how far.
fn face_tone_skin(sum: vec3<f32>) -> vec4<f32> {
    let darkest = vec3(FACE_TONE_DARKEST_RED, FACE_TONE_DARKEST_GREEN, FACE_TONE_DARKEST_BLUE);
    let skin = max(sum, vec3(0.0));
    let over = sqrt(saturate(1.0 - face_tint_light(skin) / face_tint_light(darkest)));
    return vec4(mix(skin, darkest, over), over);
}

// A body, a hand or a neck: `picture` with `offset`, where the picture is `around` in the mean
// round about. The plain sum, but where that skin would be darker than the darkest brown it is
// that brown with the picture's steps on it.
fn face_tone_plain(picture: vec3<f32>, offset: vec3<f32>, around: vec3<f32>) -> vec3<f32> {
    let skin = face_tone_skin(around + offset);
    let even = min(pow(face_tint_light(skin.rgb) / max(face_tint_light(around), 0.0001), 1.0 / 2.2), 1.0);
    return skin.rgb + (picture - around) * mix(1.0, even, skin.w);
}

// How much of its body's tone a face takes: all of it on a dark skin, none on one that is about as
// light as the picture's.
fn face_tone_takes(body: vec3<f32>, skin: vec3<f32>) -> f32 {
    return 1.0 - smoothstep(FACE_TONE_DARK, FACE_TONE_LIGHT, face_tint_light(body) / max(face_tint_light(skin), 0.0001));
}

// face_tint.wesl's `face_tint` with the tone and the contrast of a face that takes its body's
// tone: `neck` is the sum at the neck, where the head's offset is the body's.
fn face_tone(picture: vec3<f32>, offset: vec3<f32>, skin: vec3<f32>, mean: vec3<f32>, hair: vec3<f32>, neck: vec3<f32>, around: vec3<f32>, v: f32) -> vec3<f32> {
    let own = face_tint_tone(skin, mean);
    let body = face_tone_skin(neck);
    let takes = face_tone_takes(body.rgb, skin);
    let tone = mix(own.rgb, body.rgb, takes);
    let base = max(face_tint_light(skin), 0.0001);
    let even = mix(
        clamp(pow(face_tint_light(own.rgb) / base, 1.0 / 2.2), FACE_TINT_LEAST, 1.0),
        min(pow(face_tint_light(tone) / base, FACE_TONE_CONTRAST / 2.2), 1.0),
        takes,
    );
    let deep = mix(even, 1.0, FACE_TINT_KEEP * (1.0 - 0.5 * takes));
    let grey = vec3(0.3, 0.59, 0.11);
    let drawn = picture - skin;
    let shift = offset - mean;
    let drawn_light = dot(drawn, grey);
    let shift_light = dot(shift, grey);
    let left = 1.0 - 0.5 * max(own.w * (1.0 - takes), body.w * takes);
    let rise = max(FACE_TINT_RISE * dot(tone, grey), 1.0);
    let up = rise * (1.0 - exp(-max(shift_light, 0.0) * even / rise));
    let light = max(drawn_light, 0.0) * even + min(drawn_light, 0.0) * deep + up + min(shift_light, 0.0) * deep * left;
    let ruled = tone + light + (drawn - drawn_light) * even + (shift - shift_light) * even * left;
    let lowest = min(tone + drawn * even, min(hair, FACE_TINT_HAIR * tone));
    return mix(face_tone_plain(picture, offset, around), max(ruled, lowest), face_tint_share(v));
}

// The colour (linear) of `texel` (linear, as sampled at `uv`) with the offset `offset`: a face
// whose offset image notes its person by `face_tone`, any other shape by `face_tone_plain`.
fn face_tone_texel(ii: u32, uv: vec2<f32>, texel: vec3<f32>, offset: vec3<f32>) -> vec3<f32> {
    let size = vec2<f32>(base_color_size(ii));
    let level = max(log2(max(size.x, size.y) / 16.0), 0.0);
    let stored = linear_to_srgb(saturate(texel)) * 255.0;
    let around = linear_to_srgb(saturate(base_color_texel_level(ii, uv, level).rgb)) * 255.0;
    var sum = face_tone_plain(stored, offset, around);
    if facegen_note(ii, 6) != 0.0 {
        let neck = 0.5 * (base_color_texel_level(ii, vec2(0.4, 0.96), level).rgb + base_color_texel_level(ii, vec2(0.6, 0.96), level).rgb);
        sum = face_tone(
            stored,
            offset,
            linear_to_srgb(saturate(face_tint_skin(ii))) * 255.0,
            vec3(facegen_note(ii, 0), facegen_note(ii, 1), facegen_note(ii, 2)),
            vec3(facegen_note(ii, 3), facegen_note(ii, 4), facegen_note(ii, 5)),
            linear_to_srgb(saturate(neck)) * 255.0 + vec3(facegen_neck_note(ii, 0), facegen_neck_note(ii, 1), facegen_neck_note(ii, 2)),
            around,
            fract(uv.y),
        );
    }
    return srgb_to_linear(clamp(sum, vec3(0.0), vec3(255.0)) / 255.0);
}

// How oily a face is whose picture says `oil`.
fn face_tone_oil(oil: f32) -> f32 {
    return min(oil * FACE_TONE_OIL, FACE_TONE_OIL_MOST);
}

// The share of its reflectance a skin of colour `colour` (linear) keeps: what a dark skin sends
// back is nearly all reflection, and the sky's makes it grey.
fn face_tone_shine(colour: vec3<f32>) -> f32 {
    return mix(FACE_TONE_SHINE, 1.0, smoothstep(FACE_TONE_SHINE_DARK, FACE_TONE_SHINE_LIGHT, dot(colour, vec3(0.2126, 0.7152, 0.0722))));
}
