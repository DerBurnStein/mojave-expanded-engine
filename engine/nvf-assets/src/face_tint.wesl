// The tint of a face by the tone of its skin (NVF_FACE_TINT, with FACEGEN_TINT; face_tint.rs)
// [design]. All colours here are stored values, 0..255, but for `face_tint_skin`'s.
import nvf_assets::nif_surface_bindings::{base_color_size, base_color_texel_level};

// What a dark step (a brow, a nostril, the line of the lips) keeps of the depth it would lose
// on a darker skin; a bright one keeps none.
const FACE_TINT_KEEP: f32 = 0.5;
// The most a bright step of the offset adds, as a share of the skin's tone.
const FACE_TINT_RISE: f32 = 0.25;
// The least share of the picture's steps that is left on the darkest skins, so that a face whose
// tint comes near black, or is under it in one colour, still has its shape and highlights.
const FACE_TINT_LEAST: f32 = 0.35;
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

// `picture` with `offset`, where the picture's skin is `skin`, the offset's mean over it `mean`
// and the person's hair `hair`, at `v` down the picture. On a skin as light as the picture's it
// is picture + offset, but for the limit on bright steps and that of the hair.
fn face_tint(picture: vec3<f32>, offset: vec3<f32>, skin: vec3<f32>, mean: vec3<f32>, hair: vec3<f32>, v: f32) -> vec3<f32> {
    let tone = max(skin + mean, vec3(0.0));
    let lit = max(tone, FACE_TINT_LEAST * skin);
    let bright = min(lit / max(skin, vec3(1.0)), vec3(1.0));
    let dark = mix(bright, vec3(1.0), FACE_TINT_KEEP);
    let drawn = picture - skin;
    let shift = offset - mean;
    let rise = max(FACE_TINT_RISE * lit, vec3(1.0));
    let up = rise * (1.0 - exp(-max(shift, vec3(0.0)) * bright / rise));
    let ruled = tone + max(drawn, vec3(0.0)) * bright + min(drawn, vec3(0.0)) * dark + up + min(shift, vec3(0.0)) * dark;
    let lowest = min(tone + drawn * bright, min(hair, FACE_TINT_HAIR * tone));
    return mix(picture + offset, max(ruled, lowest), face_tint_share(v));
}
