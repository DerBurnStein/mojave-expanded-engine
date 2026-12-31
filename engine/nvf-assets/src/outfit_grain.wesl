// The grain of cloth and leather that people wear (NVF_OUTFIT_GRAIN, with NVF_OUTFIT;
// outfit_grain.rs) [design], made here by rule, in millimetres on the garment. One picture covers
// a whole suit, 2 to 4 metres of it, so a texel is 1.5 to 3.5 mm wide [observed: the clothes most
// people wear], several drawn pixels on somebody one talks to: a coat has no threads, no small
// creases and no wear there. Nothing is taken from the game's pictures.
//
// Each part fades out as its cells come near two drawn pixels (`skin_show`), as skin's do.

import nvf_assets::skin_relief::{skin_wave, skin_show, skin_crease, skin_lines};

struct OutfitGrain {
    // The height's change, mm for each mm along the texture's two ways.
    slope: vec2<f32>,
    // Added to the perceptual roughness.
    roughness: f32,
    // The colour's factor.
    tint: f32,
}

// Heights, mm; the colour's change and the roughness's as shares [design: chosen by eye on the
// torso of six garments at 1 m].
const CLOTH_WEAVE: f32 = 0.035;
const CLOTH_THREADS: f32 = 0.13;
const CLOTH_CREASES: f32 = 0.20;
const CLOTH_THREAD_TINT: f32 = 0.26;
const CLOTH_WEAR_TINT: f32 = 0.13;
const LEATHER_GRAIN: f32 = 0.15;
const LEATHER_CREASES: f32 = 0.38;
const LEATHER_TINT: f32 = 0.18;
const LEATHER_SHINE: f32 = 0.16;

// A picture's size on the garment, mm across and down, from the lane of the material that holds it
// (outfit_grain.rs `lane`: both in steps of 4 mm, 12 bits each); 0 where it is not known.
fn outfit_picture_size(lane: f32) -> vec2<f32> {
    let down = floor(lane / 4096.0);
    return 4.0 * vec2(lane - 4096.0 * down, down);
}

// Threads along one way of the cloth, uneven in thickness: value (x) and its change per mm (yz).
fn outfit_threads(p: vec2<f32>, wide: f32, long: f32, pixel: f32) -> vec3<f32> {
    let cells = vec2(1.0 / wide, 1.0 / long);
    let wave = skin_wave(p * cells);
    return vec3(wave.x, wave.yz * cells) * skin_show(cells.x, pixel);
}

// Small creases that run any way, `size` mm apart: their slope for a height of 1 mm.
fn outfit_creases(p: vec2<f32>, size: f32, pixel: f32) -> vec2<f32> {
    let cells = 1.0 / size;
    let show = skin_show(2.0 * cells, pixel);
    if show <= 0.0 {
        return vec2(0.0);
    }
    let a = skin_crease(vec2(0.80 * p.x + 0.60 * p.y, 0.80 * p.y - 0.60 * p.x) * vec2(0.45, 1.0) * cells, 0.30) * vec2(0.45, 1.0);
    let b = skin_crease((vec2(0.92 * p.x - 0.39 * p.y, 0.92 * p.y + 0.39 * p.x) * vec2(1.0, 0.45) + 37.0) * cells, 0.30) * vec2(1.0, 0.45);
    return (vec2(0.80 * a.x - 0.60 * a.y, 0.60 * a.x + 0.80 * a.y) + vec2(0.92 * b.x + 0.39 * b.y, 0.92 * b.y - 0.39 * b.x)) * (cells * show);
}

// The grain at `p`, mm on the garment; `pixel`: a drawn pixel's width there, mm; `kind`: 1
// leather, 2 cloth (nif_spawn.rs `OUTFIT_*`), metal has none.
fn outfit_grain(p: vec2<f32>, pixel: f32, kind: f32) -> OutfitGrain {
    if kind > 2.5 || pixel >= 12.0 {
        return OutfitGrain(vec2(0.0), 0.0, 1.0);
    }
    // Wear: large patches and small ones.
    let wear = 0.5 * skin_show(1.0 / 24.0, pixel) * skin_wave(p / 24.0).x + 0.5 * skin_show(1.0 / 6.5, pixel) * skin_wave(p / 6.5 + 19.0).x;
    let creases = outfit_creases(p, 21.0, pixel) + 0.6 * outfit_creases(p + 71.0, 9.0, pixel);
    // Not everywhere the same.
    let patchy = 0.65 + 0.35 * skin_wave(p / 40.0 + 5.0).x;
    if kind < 1.5 {
        let bend = 0.9 * skin_wave(p / 7.0 + 3.0).x;
        let grain = skin_lines(p, bend, 1.0 / 1.9, pixel) + 1.2 * skin_lines(p, bend, 1.0 / 4.2, pixel);
        return OutfitGrain(patchy * (LEATHER_GRAIN * grain + LEATHER_CREASES * creases), LEATHER_SHINE * wear, 1.0 + LEATHER_TINT * wear);
    }
    // Threads down and across, single ones and, in rough cloth, thicker ones; from very close the
    // weave itself.
    let down = outfit_threads(p, 1.3, 17.0, pixel) + 0.8 * outfit_threads(p + 11.0, 3.4, 34.0, pixel);
    let across = outfit_threads(p.yx + 23.0, 1.3, 17.0, pixel) + 0.8 * outfit_threads(p.yx + 47.0, 3.4, 34.0, pixel);
    let weave = skin_show(1.0 / 1.2, pixel) * 5.236 * vec2(-sin(5.236 * p.x) * cos(5.236 * p.y), -cos(5.236 * p.x) * sin(5.236 * p.y));
    let slope = CLOTH_WEAVE * weave + CLOTH_THREADS * (down.yz + across.zy) + (CLOTH_CREASES * patchy) * creases;
    return OutfitGrain(slope, 0.0, 1.0 + CLOTH_THREAD_TINT * 0.5 * (down.x + across.x) + CLOTH_WEAR_TINT * wear);
}
