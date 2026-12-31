// The tint of a face by the tone of its skin (NVF_FACE_TINT, with FACEGEN_TINT; face_tint.rs)
// [design]. All colours here are stored values, 0..255, but for `face_tint_skin`'s.
import nvf_assets::nif_surface_bindings::{base_color_size, base_color_texel_level};
import bevy_render::color_operations::srgb_to_linear;

// What a dark step (a brow, a nostril, the line of the lips) keeps of the depth it would lose
// on a darker skin; a bright one keeps none.
const FACE_TINT_KEEP: f32 = 0.5;
// The most light a bright step of the offset adds, as a share of the skin's tone.
const FACE_TINT_RISE: f32 = 0.50;
// The least share of the picture's steps that is left on the darkest skins, so that a dark face
// still has its shape and highlights.
const FACE_TINT_LEAST: f32 = 0.85;
// A very dark brown skin (stored): no person's is drawn darker than on the way to it.
const FACE_TINT_DARKEST_RED: f32 = 62.0;
const FACE_TINT_DARKEST_GREEN: f32 = 44.0;
const FACE_TINT_DARKEST_BLUE: f32 = 34.0;
// Nothing is raised over this share of the skin's tone for being darker than the hair.
const FACE_TINT_HAIR: f32 = 0.5;
// Down the picture: where the rule begins to give way to the plain sum, and where it has. The
// open edge of the neck, where the body begins, lies below it on every head of the game
// [observed].
const FACE_TINT_NECK_FROM: f32 = 0.78;
const FACE_TINT_NECK_TO: f32 = 0.93;

// The mean colour (linear) of the picture's cheeks, read where a texel is a 32nd of the picture.
fn face_tint_skin(ii: u32) -> vec3<f32> {
    let size = vec2<f32>(base_color_size(ii));
    let level = max(log2(max(size.x, size.y) / 32.0), 0.0);
    let sum = base_color_texel_level(ii, vec2(0.364, 0.428), level).rgb
        + base_color_texel_level(ii, vec2(0.364, 0.484), level).rgb
        + base_color_texel_level(ii, vec2(0.632, 0.428), level).rgb
        + base_color_texel_level(ii, vec2(0.632, 0.484), level).rgb;
    return sum / 4.0;
}

// How much of the rule holds at `v` down the picture: all over the face, none at the neck.
fn face_tint_share(v: f32) -> f32 {
    return 1.0 - smoothstep(FACE_TINT_NECK_FROM, FACE_TINT_NECK_TO, v);
}

// The light (linear) of a stored colour.
fn face_tint_light(stored: vec3<f32>) -> f32 {
    return dot(srgb_to_linear(clamp(stored, vec3(0.0), vec3(255.0)) / 255.0), vec3(0.2126, 0.7152, 0.0722));
}

// The person's skin: the picture's `skin` with the offset's `mean` over it. Where that is darker
// than a very dark brown it goes over to that brown, and w says how far: so near black the sum is
// cut off at 0 in one colour after the other, and what is left has no skin's hue.
fn face_tint_tone(skin: vec3<f32>, mean: vec3<f32>) -> vec4<f32> {
    let darkest = vec3(FACE_TINT_DARKEST_RED, FACE_TINT_DARKEST_GREEN, FACE_TINT_DARKEST_BLUE);
    let sum = max(skin + mean, vec3(0.0));
    let over = sqrt(saturate(1.0 - face_tint_light(sum) / face_tint_light(darkest)));
    return vec4(mix(sum, darkest, over), over);
}

// `picture` with `offset`, where the picture's skin is `skin`, the offset's mean over it `mean`
// and the person's hair `hair`, at `v` down the picture. All three colours have one contrast, by
// the light of the person's skin beside the picture's, and each step is parted into its light and
// its colour, so that a skin with little blue or green in it keeps its hue in every step. On a
// skin as light as the picture's it is picture + offset, but for the limit on bright steps and
// that of the hair.
fn face_tint(picture: vec3<f32>, offset: vec3<f32>, skin: vec3<f32>, mean: vec3<f32>, hair: vec3<f32>, v: f32) -> vec3<f32> {
    let person = face_tint_tone(skin, mean);
    let tone = person.rgb;
    let even = clamp(pow(face_tint_light(tone) / max(face_tint_light(skin), 0.0001), 1.0 / 2.2), FACE_TINT_LEAST, 1.0);
    let deep = mix(even, 1.0, FACE_TINT_KEEP);
    let grey = vec3(0.3, 0.59, 0.11);
    let drawn = picture - skin;
    let shift = offset - mean;
    let drawn_light = dot(drawn, grey);
    let shift_light = dot(shift, grey);
    // The offset of a nearly black skin is mostly what was cut off at 0.
    let left = 1.0 - 0.5 * person.w;
    let rise = max(FACE_TINT_RISE * dot(tone, grey), 1.0);
    let up = rise * (1.0 - exp(-max(shift_light, 0.0) * even / rise));
    let light = max(drawn_light, 0.0) * even + min(drawn_light, 0.0) * deep + up + min(shift_light, 0.0) * deep * left;
    let ruled = tone + light + (drawn - drawn_light) * even + (shift - shift_light) * even * left;
    let lowest = min(tone + drawn * even, min(hair, FACE_TINT_HAIR * tone));
    return mix(picture + offset, max(ruled, lowest), face_tint_share(v));
}
