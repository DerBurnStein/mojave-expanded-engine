// The fine relief of skin (NVF_SKIN_RELIEF, with NVF_SKIN_SSS; skin_relief.rs) [design]: fine
// furrows, pores and creases made here by rule, in the texture coordinates, so that they stay on
// the skin. Heights are millimetres. Nothing is taken from the game's pictures but the head
// texture's layout, in round numbers: the face lies symmetrically about u 0.5, the forehead at v
// 0.28, the outer corners of the eyes at 0.39, the nose at 0.45, the lips at 0.58 [observed:
// meshes\characters\head\headhuman.nif].
//
// Each part fades out as its cells come near two drawn pixels (`skin_show`): the pixel is the one
// that is rendered, not the screen's, so an upscaler is never given what it cannot hold.

struct SkinRelief {
    // The height's change, mm for each unit of the texture coordinates.
    slope: vec2<f32>,
    // Added to the perceptual roughness: skin's shine is uneven.
    roughness: f32,
    // How oily this part of the face is at least, 0 to 1 (as `skin_oil` in nif_material.wesl).
    oil: f32,
    // The colour's factor: darker in the pores.
    tint: f32,
    // The colour's factor for its two pigments, more in one place than in another.
    pigment: vec3<f32>,
}

// Heights, mm [hypothesis: furrows and pores of real skin are some hundredths to a tenth deep].
const SKIN_LINES_SMALL: f32 = 0.054;
const SKIN_LINES_LARGE: f32 = 0.065;
const SKIN_LINES_OLD: f32 = 0.040;
const SKIN_CREASE_BROW: f32 = 0.081;
const SKIN_CREASE_EYE: f32 = 0.090;
const SKIN_CREASE_LIPS: f32 = 0.144;
const SKIN_PORE: f32 = 0.090;
const SKIN_SHINE: f32 = 0.10;
const SKIN_PORE_TINT: f32 = 0.22;
// Which parts of a face shine [documented: Weyrich et al. 2006, "Analysis of Human Faces using a
// Measurement-Based Skin Reflectance Model", 149 people: the strongest reflection on the nose, the
// lids, the lips and the forehead, the nose the smoothest]. The game's own masks hold nearly the
// same everywhere, and least on the lips [observed: six of eight normal maps of heads]. How much
// is by eye [design].
const SKIN_OIL_NOSE: f32 = 0.62;
const SKIN_OIL_LIPS: f32 = 0.60;
const SKIN_OIL_LIDS: f32 = 0.45;
const SKIN_OIL_BROW: f32 = 0.35;
// Cells across one unit of the texture coordinates. A face and a hand are about 400 mm to the
// unit, a body's skin about three times that [observed: the race models].
const SKIN_PORE_CELLS: f32 = 310.0;
const SKIN_SHINE_CELLS: f32 = 52.0;
const SKIN_BODY_SCALE: f32 = 3.0;
// Skin's colour is uneven: blood shows through in patches, and the brown pigment stands in small
// clouds and spots. How much more or less of a pigment takes away of red, green and blue, for 1 of
// green, at 612, 549 and 466 nm [hypothesis: what the display's three lights stand for]. The brown
// one lies in a thin layer on top: its absorption alone [documented: S. L. Jacques, "Melanosome
// Absorption Coefficient", omlc.org: the wavelength to the power -3.48]. Blood lies in the depth,
// where red travels further than green and blue: its absorption [documented: S. Prahl, "Optical
// Absorption of Hemoglobin", omlc.org, with oxygen] times the way in skin, 1 over the root of
// absorption times scattering [documented: Jensen et al. 2001, "skin 1", as in sss.wesl].
const SKIN_BROWN: vec3<f32> = vec3(0.69, 1.0, 1.77);
const SKIN_BLOOD: vec3<f32> = vec3(0.08, 1.0, 0.48);
// How uneven, in natural logarithms of green [design: chosen by eye on a face at 1 m].
const SKIN_FLUSH: f32 = 0.15;
const SKIN_CLOUDS: f32 = 0.09;
const SKIN_SPOTS: f32 = 0.20;
const SKIN_AGE_SPOTS: f32 = 0.22;

fn skin_relief_hash(c: vec2<i32>) -> u32 {
    var h = (bitcast<u32>(c.x) * 1597334677u) ^ (bitcast<u32>(c.y) * 3812015801u);
    h = h * 0x27d4eb2du;
    h = h ^ (h >> 15u);
    return (h * 0x9e3779b1u) ^ (h >> 13u);
}

fn skin_relief_corner(c: vec2<i32>) -> f32 {
    return f32(skin_relief_hash(c) & 0xffffu) / 32767.5 - 1.0;
}

// Value noise from -1 to 1 (x) and its change per cell (yz).
fn skin_wave(p: vec2<f32>) -> vec3<f32> {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let a = skin_relief_corner(i);
    let b = skin_relief_corner(i + vec2(1, 0));
    let c = skin_relief_corner(i + vec2(0, 1));
    let d = skin_relief_corner(i + vec2(1, 1));
    let w = f * f * (3.0 - 2.0 * f);
    let dw = 6.0 * f * (1.0 - f);
    let k = a - b - c + d;
    return vec3(a + (b - a) * w.x + (c - a) * w.y + k * w.x * w.y, dw.x * (b - a + k * w.y), dw.y * (c - a + k * w.x));
}

// How much of a part whose cell is 1/`cells` wide a drawn pixel of width `pixel` can show: all of
// it from about three pixels a cell, nothing at two.
fn skin_show(cells: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(0.30, 0.50, cells * pixel);
}

// The slope of a crease, 1 deep and `wide` either side of where the wave is 0.
fn skin_crease(p: vec2<f32>, wide: f32) -> vec2<f32> {
    let wave = skin_wave(p);
    let t = min(abs(wave.x) / wide, 1.0);
    return wave.yz * (6.0 * t * (1.0 - t) / wide * sign(wave.x));
}

// Fine lines in two directions that cross, as skin's do; `bend` keeps them from being straight.
fn skin_lines(uv: vec2<f32>, bend: f32, cells: f32, pixel: f32) -> vec2<f32> {
    let show = skin_show(cells, pixel);
    if show <= 0.0 {
        return vec2(0.0);
    }
    let a = skin_crease(vec2(0.88 * uv.x + 0.47 * uv.y + bend, 0.88 * uv.y - 0.47 * uv.x - bend) * vec2(0.42, 1.0) * cells, 0.42) * vec2(0.42, 1.0);
    let b = skin_crease(vec2(0.72 * uv.x - 0.69 * uv.y + bend, 0.72 * uv.y + 0.69 * uv.x - bend) * vec2(0.42, 1.0) * cells, 0.42) * vec2(0.42, 1.0);
    let across = vec2(0.88 * a.x - 0.47 * a.y, 0.47 * a.x + 0.88 * a.y) + vec2(0.72 * b.x + 0.69 * b.y, 0.72 * b.y - 0.69 * b.x);
    return across * (cells * show);
}

// Long creases along the axis with the fewer cells.
fn skin_creases(uv: vec2<f32>, cells: vec2<f32>, pixel: f32) -> vec2<f32> {
    let show = skin_show(max(cells.x, cells.y), pixel);
    if show <= 0.0 {
        return vec2(0.0);
    }
    return skin_crease(uv * cells, 0.30) * cells * show;
}

// Pores: round pits, uneven in size and place. The slope for pits 1 deep (xy), how deep here (z).
fn skin_pores(uv: vec2<f32>, pixel: f32) -> vec3<f32> {
    let show = skin_show(SKIN_PORE_CELLS, pixel);
    if show <= 0.0 {
        return vec3(0.0);
    }
    let p = uv * SKIN_PORE_CELLS;
    let i = vec2<i32>(floor(p));
    var sum = vec3(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = i + vec2(x, y);
            let h = skin_relief_hash(cell + vec2(77, 0));
            let centre = vec2<f32>(cell) + 0.5 + 0.9 * (vec2(f32(h & 0xfffu), f32((h >> 12u) & 0xfffu)) / 4095.0 - 0.5);
            let size = f32(h >> 24u) / 255.0;
            let reach = 0.10 + 0.06 * size;
            let d = p - centre;
            let r = dot(d, d) / reach;
            if r < 1.0 {
                sum += size * (1.0 - r) * vec3(4.0 * d / reach * SKIN_PORE_CELLS, 1.0 - r);
            }
        }
    }
    return sum * show;
}

// Spots of the brown pigment: in `share` of the cells one, off its middle and bent out of round, 0
// to 1.
fn skin_spots(uv: vec2<f32>, bend: f32, cells: f32, share: f32, pixel: f32) -> f32 {
    let show = skin_show(2.0 * cells, pixel);
    let p = (uv + vec2(bend, -bend)) * cells;
    let h = skin_relief_hash(vec2<i32>(floor(p)) + vec2(31, 0));
    if show <= 0.0 || f32(h & 0xffu) >= 256.0 * share {
        return 0.0;
    }
    let centre = 0.32 + 0.36 * vec2(f32((h >> 8u) & 0xffu), f32((h >> 16u) & 0xffu)) / 255.0;
    let size = f32(h >> 24u) / 255.0;
    return show * (0.4 + 0.6 * size) * (1.0 - smoothstep(0.2, 1.0, length(fract(p) - centre) / (0.14 + 0.18 * size)));
}

// 1 in the middle of an oval of the face, 0 outside it; both sides of the face at once.
fn skin_oval(uv: vec2<f32>, centre: vec2<f32>, reach: vec2<f32>) -> f32 {
    return 1.0 - smoothstep(0.5, 1.0, length((vec2(abs(uv.x - 0.5), uv.y) - centre) / reach));
}

// The relief at `uv`; `pixel`: a drawn pixel's width there in texture coordinates; `kind`
// (skin_relief.rs `SkinKind`): 1 a face, 2 an old one, 3 a hand, 4 a body, 0 none.
fn skin_relief(uv: vec2<f32>, pixel: f32, kind: f32) -> SkinRelief {
    let scale = select(1.0, SKIN_BODY_SCALE, kind > 3.5);
    let at = uv * scale;
    let drawn = pixel * scale;
    if kind < 0.5 || drawn * SKIN_SHINE_CELLS >= 0.5 {
        return SkinRelief(vec2(0.0), 0.0, 0.0, 1.0, vec3(1.0));
    }
    let old = select(0.0, 1.0, kind > 1.5 && kind < 2.5);
    var brow = 0.0;
    var eye = 0.0;
    var nose = 0.0;
    var cheek = 0.0;
    var lips = 0.0;
    var lids = 0.0;
    if kind < 2.5 {
        brow = skin_oval(uv, vec2(0.0, 0.28), vec2(0.20, 0.09));
        eye = skin_oval(uv, vec2(0.165, 0.39), vec2(0.05, 0.05));
        nose = skin_oval(uv, vec2(0.0, 0.445), vec2(0.055, 0.07));
        cheek = skin_oval(uv, vec2(0.115, 0.47), vec2(0.11, 0.12));
        lips = skin_oval(uv, vec2(0.0, 0.58), vec2(0.075, 0.04));
        lids = skin_oval(uv, vec2(0.09, 0.385), vec2(0.06, 0.03));
    }
    // The fine lines are stronger in some places than in others, without a rule to the eye.
    let wide = skin_wave(at * 23.0).x;
    let cloud = skin_wave(at * 61.0 + vec2(7.0, 0.0)).x;
    let patchy = 0.675 + 0.325 * wide;
    let bend = 0.006 * cloud;
    let depth = patchy * (1.0 + 0.4 * nose - 0.6 * lips + 0.4 * old);
    var slope = skin_lines(at, bend, 430.0, drawn) * (SKIN_LINES_SMALL * depth);
    slope += skin_lines(at, bend, 200.0, drawn) * (SKIN_LINES_LARGE * depth);
    if old > 0.0 {
        slope += skin_lines(at, bend, 125.0, drawn) * (SKIN_LINES_OLD * depth);
    }
    if brow > 0.0 {
        slope += skin_creases(at, vec2(9.0, 120.0), drawn) * (SKIN_CREASE_BROW * brow * (0.5 + 0.9 * old));
    }
    if eye > 0.0 {
        slope += skin_creases(at, vec2(45.0, 150.0), drawn) * (SKIN_CREASE_EYE * eye * (0.3 + old));
    }
    if lips > 0.0 {
        slope += skin_creases(at, vec2(230.0, 40.0), drawn) * (SKIN_CREASE_LIPS * lips * (0.8 + 0.5 * old));
    }
    let pores = skin_pores(at, drawn) * ((0.15 + 0.85 * max(nose, max(0.8 * cheek, 0.4 * brow))) * (1.0 - lips));
    slope += pores.xy * SKIN_PORE;
    let far = skin_show(SKIN_SHINE_CELLS, drawn);
    let middle = far * skin_wave(at * SKIN_SHINE_CELLS + vec2(3.0, 0.0)).x;
    let small = skin_show(120.0, drawn) * skin_wave(at * 120.0 + vec2(0.0, 5.0)).x;
    let shine = 0.6 * middle + 0.4 * small;
    let oil = far * max(max(SKIN_OIL_NOSE * nose, SKIN_OIL_LIPS * lips), max(SKIN_OIL_LIDS * lids, SKIN_OIL_BROW * brow));
    // The pigments. A face's edges have as much as a body, so there is no seam at the neck.
    let red = max(nose, cheek);
    // Paler places less than redder ones: too little blood looks green.
    let flush = 0.35 * far * wide - 0.45 * middle + 0.40 * small;
    let blood = SKIN_FLUSH * (1.0 + 0.6 * red) * select(0.45 * flush, flush, flush > 0.0);
    let spots = SKIN_SPOTS * (0.35 + 0.65 * max(red, brow)) * (1.0 - lips) * skin_spots(at, bend, 62.0, 0.4, drawn);
    let aged = SKIN_AGE_SPOTS * old * (1.0 - lips) * skin_spots(at, bend, 27.0, 0.22, drawn);
    let brown = SKIN_CLOUDS * (0.6 * far * cloud + 0.5 * skin_show(210.0, drawn) * skin_wave(at * 210.0 + vec2(11.0, 0.0)).x) + spots + aged;
    let pigment = exp(-(blood * SKIN_BLOOD + brown * SKIN_BROWN));
    return SkinRelief(slope * scale, SKIN_SHINE * shine, oil, 1.0 - SKIN_PORE_TINT * min(pores.z, 1.0) + 0.03 * shine, pigment);
}
