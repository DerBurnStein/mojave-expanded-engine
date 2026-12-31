//! The fine relief of skin (`NVF_SKIN_RELIEF`; nvf-assets skin_relief.wesl): where it is compiled
//! in, validated by Naga, and its numbers by an f32 mirror of the WESL. The mirror reads the
//! constants from the WESL text, and `the_mirror_is_of_this_text` holds it to the rest.

use crate::support;
use glam::{vec2, Vec2};
use support::{Compiled, Compiler};

fn has_relief(compiled: &Compiled) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains("skin_pores")))
}

/// On skin with its def under both lightings, on faces and bodies, rigid or skinned; not without
/// the def, without texture coordinates or on anything else.
#[test]
fn skin_has_the_relief_where_it_is_asked_for() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        for more in [&[][..], &["SKINNED"][..], &["VERTEX_UVS_B"][..], &["FACEGEN_TINT"][..], &["STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS", "FACEGEN_TINT"][..]] {
            let mut defs = vec!["NVF_SKIN_SSS"];
            defs.extend(more);
            assert!(!has_relief(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "{defs:?}: none without its def");
            defs.push("NVF_SKIN_RELIEF");
            assert!(has_relief(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "physical {physical}, {defs:?}");
        }
        for other in ["NVF_HAIR", "NVF_EYE", "NVF_FOLIAGE_SSS"] {
            assert!(!has_relief(&compiler.compile("nvf_assets/nif_material.wesl", &[other, "NVF_SKIN_RELIEF"])), "{other}");
        }
    }
}

fn wesl() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nvf-assets/src/skin_relief.wesl");
    std::fs::read_to_string(path).expect("skin_relief.wesl").replace("\r\n", "\n")
}

/// The functions' text without comments, blank lines and indentation, as one FNV-1a number.
#[test]
fn the_mirror_is_of_this_text() {
    let source = wesl();
    let code = &source[source.find("fn skin_relief_hash").expect("the first function")..];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        for b in line.bytes().chain([b'\n']) {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, MIRRORED, "skin_relief.wesl's functions changed: change the mirror in this file with them, then put this sum ({sum:#x}) in MIRRORED");
}

const MIRRORED: u64 = 0xafbe_f31b_0ab1_1b0b;

fn number(name: &str) -> f32 {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let start = format!("const {name}: f32 = ");
    let line = TEXT.get_or_init(wesl).lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    line.trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn three(name: &str) -> [f32; 3] {
    let start = format!("const {name}: vec3<f32> = vec3(");
    let text = wesl();
    let line = text.lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    let mut parts = line.trim_end_matches(");").split(", ").map(|n| n.parse().unwrap_or_else(|e| panic!("{name}: {e}")));
    std::array::from_fn(|_| parts.next().unwrap_or_else(|| panic!("{name}: three numbers")))
}

// The mirror.
struct Constants {
    small: f32,
    large: f32,
    old: f32,
    brow: f32,
    eye: f32,
    lips: f32,
    pore: f32,
    shine: f32,
    pore_tint: f32,
    pore_cells: f32,
    shine_cells: f32,
    body: f32,
    brown: [f32; 3],
    blood: [f32; 3],
    flush: f32,
    clouds: f32,
    spots: f32,
    age_spots: f32,
    oily: [f32; 4],
}

fn constants() -> Constants {
    Constants {
        small: number("SKIN_LINES_SMALL"),
        large: number("SKIN_LINES_LARGE"),
        old: number("SKIN_LINES_OLD"),
        brow: number("SKIN_CREASE_BROW"),
        eye: number("SKIN_CREASE_EYE"),
        lips: number("SKIN_CREASE_LIPS"),
        pore: number("SKIN_PORE"),
        shine: number("SKIN_SHINE"),
        pore_tint: number("SKIN_PORE_TINT"),
        pore_cells: number("SKIN_PORE_CELLS"),
        shine_cells: number("SKIN_SHINE_CELLS"),
        body: number("SKIN_BODY_SCALE"),
        brown: three("SKIN_BROWN"),
        blood: three("SKIN_BLOOD"),
        flush: number("SKIN_FLUSH"),
        clouds: number("SKIN_CLOUDS"),
        spots: number("SKIN_SPOTS"),
        age_spots: number("SKIN_AGE_SPOTS"),
        oily: ["NOSE", "LIPS", "LIDS", "BROW"].map(|part| number(&format!("SKIN_OIL_{part}"))),
    }
}

struct Relief {
    slope: Vec2,
    roughness: f32,
    oil: f32,
    tint: f32,
    pigment: [f32; 3],
}

fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(1597334677) ^ (y as u32).wrapping_mul(3812015801);
    h = h.wrapping_mul(0x27d4eb2d);
    h ^= h >> 15;
    h.wrapping_mul(0x9e3779b1) ^ (h >> 13)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn wave(p: Vec2) -> (f32, Vec2) {
    let (i, j) = (p.x.floor(), p.y.floor());
    let f = vec2(p.x - i, p.y - j);
    let corner = |x: i32, y: i32| (hash(i as i32 + x, j as i32 + y) & 0xffff) as f32 / 32767.5 - 1.0;
    let (a, b, c, d) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let w = vec2(f.x * f.x * (3.0 - 2.0 * f.x), f.y * f.y * (3.0 - 2.0 * f.y));
    let dw = vec2(6.0 * f.x * (1.0 - f.x), 6.0 * f.y * (1.0 - f.y));
    let k = a - b - c + d;
    (a + (b - a) * w.x + (c - a) * w.y + k * w.x * w.y, vec2(dw.x * (b - a + k * w.y), dw.y * (c - a + k * w.x)))
}

pub(crate) fn show(cells: f32, pixel: f32) -> f32 {
    1.0 - smoothstep(0.30, 0.50, cells * pixel)
}

pub(crate) fn crease(p: Vec2, wide: f32) -> Vec2 {
    let (at, change) = wave(p);
    let t = (at.abs() / wide).min(1.0);
    let sign = if at > 0.0 { 1.0 } else if at < 0.0 { -1.0 } else { 0.0 };
    change * (6.0 * t * (1.0 - t) / wide * sign)
}

pub(crate) fn lines(uv: Vec2, bend: f32, cells: f32, pixel: f32) -> Vec2 {
    let show = show(cells, pixel);
    if show <= 0.0 {
        return vec2(0.0, 0.0);
    }
    let long = vec2(0.42, 1.0);
    let a = crease(vec2(0.88 * uv.x + 0.47 * uv.y + bend, 0.88 * uv.y - 0.47 * uv.x - bend) * long * cells, 0.42) * long;
    let b = crease(vec2(0.72 * uv.x - 0.69 * uv.y + bend, 0.72 * uv.y + 0.69 * uv.x - bend) * long * cells, 0.42) * long;
    let across = vec2(0.88 * a.x - 0.47 * a.y, 0.47 * a.x + 0.88 * a.y) + vec2(0.72 * b.x + 0.69 * b.y, 0.72 * b.y - 0.69 * b.x);
    across * (cells * show)
}

fn creases(uv: Vec2, cells: Vec2, pixel: f32) -> Vec2 {
    let show = show(cells.x.max(cells.y), pixel);
    if show <= 0.0 {
        return vec2(0.0, 0.0);
    }
    crease(uv * cells, 0.30) * cells * show
}

fn pores(k: &Constants, uv: Vec2, pixel: f32) -> (Vec2, f32) {
    let show = show(k.pore_cells, pixel);
    if show <= 0.0 {
        return (vec2(0.0, 0.0), 0.0);
    }
    let p = uv * k.pore_cells;
    let (i, j) = (p.x.floor() as i32, p.y.floor() as i32);
    let (mut slope, mut deep) = (vec2(0.0, 0.0), 0.0);
    for y in -1..=1 {
        for x in -1..=1 {
            let h = hash(i + x + 77, j + y);
            let off = |bits: u32| 0.5 + 0.9 * ((bits & 0xfff) as f32 / 4095.0 - 0.5);
            let centre = vec2((i + x) as f32 + off(h), (j + y) as f32 + off(h >> 12));
            let size = (h >> 24) as f32 / 255.0;
            let reach = 0.10 + 0.06 * size;
            let d = p - centre;
            let r = (d.x * d.x + d.y * d.y) / reach;
            if r < 1.0 {
                slope = slope + d * (size * (1.0 - r) * 4.0 / reach * k.pore_cells);
                deep += size * (1.0 - r) * (1.0 - r);
            }
        }
    }
    (slope * show, deep * show)
}

fn spots(uv: Vec2, bend: f32, cells: f32, share: f32, pixel: f32) -> f32 {
    let show = show(2.0 * cells, pixel);
    let p = (uv + vec2(bend, -bend)) * cells;
    let (i, j) = (p.x.floor(), p.y.floor());
    let h = hash(i as i32 + 31, j as i32);
    if show <= 0.0 || (h & 0xff) as f32 >= 256.0 * share {
        return 0.0;
    }
    let off = |bits: u32| 0.32 + 0.36 * (bits & 0xff) as f32 / 255.0;
    let size = (h >> 24) as f32 / 255.0;
    let d = vec2(p.x - i - off(h >> 8), p.y - j - off(h >> 16)).length();
    show * (0.4 + 0.6 * size) * (1.0 - smoothstep(0.2, 1.0, d / (0.14 + 0.18 * size)))
}

fn oval(uv: Vec2, centre: Vec2, reach: Vec2) -> f32 {
    let d = vec2(((uv.x - 0.5).abs() - centre.x) / reach.x, (uv.y - centre.y) / reach.y);
    1.0 - smoothstep(0.5, 1.0, d.length())
}

fn relief(k: &Constants, uv: Vec2, pixel: f32, kind: f32) -> Relief {
    let scale = if kind > 3.5 { k.body } else { 1.0 };
    let (at, drawn) = (uv * scale, pixel * scale);
    if kind < 0.5 || drawn * k.shine_cells >= 0.5 {
        return Relief { slope: vec2(0.0, 0.0), roughness: 0.0, oil: 0.0, tint: 1.0, pigment: [1.0; 3] };
    }
    let old = if kind > 1.5 && kind < 2.5 { 1.0 } else { 0.0 };
    let place = |x: f32, y: f32, w: f32, h: f32| if kind < 2.5 { oval(uv, vec2(x, y), vec2(w, h)) } else { 0.0 };
    let brow = place(0.0, 0.28, 0.20, 0.09);
    let eye = place(0.165, 0.39, 0.05, 0.05);
    let nose = place(0.0, 0.445, 0.055, 0.07);
    let cheek = place(0.115, 0.47, 0.11, 0.12);
    let lips = place(0.0, 0.58, 0.075, 0.04);
    let lids = place(0.09, 0.385, 0.06, 0.03);
    let wide = wave(at * 23.0).0;
    let cloud = wave(at * 61.0 + vec2(7.0, 0.0)).0;
    let patchy = 0.675 + 0.325 * wide;
    let bend = 0.006 * cloud;
    let depth = patchy * (1.0 + 0.4 * nose - 0.6 * lips + 0.4 * old);
    let mut slope = lines(at, bend, 430.0, drawn) * (k.small * depth);
    slope = slope + lines(at, bend, 200.0, drawn) * (k.large * depth);
    slope = slope + lines(at, bend, 125.0, drawn) * (k.old * depth * old);
    slope = slope + creases(at, vec2(9.0, 120.0), drawn) * (k.brow * brow * (0.5 + 0.9 * old));
    slope = slope + creases(at, vec2(45.0, 150.0), drawn) * (k.eye * eye * (0.3 + old));
    slope = slope + creases(at, vec2(230.0, 40.0), drawn) * (k.lips * lips * (0.8 + 0.5 * old));
    let share = (0.15 + 0.85 * nose.max((0.8 * cheek).max(0.4 * brow))) * (1.0 - lips);
    let (pits, deep) = pores(k, at, drawn);
    slope = slope + pits * (share * k.pore);
    let far = show(k.shine_cells, drawn);
    let middle = far * wave(at * k.shine_cells + vec2(3.0, 0.0)).0;
    let small = show(120.0, drawn) * wave(at * 120.0 + vec2(0.0, 5.0)).0;
    let shine = 0.6 * middle + 0.4 * small;
    let oil = far * [nose, lips, lids, brow].iter().zip(k.oily).fold(0.0, |most: f32, (at, oil)| most.max(at * oil));
    let red = nose.max(cheek);
    let flush = 0.35 * far * wide - 0.45 * middle + 0.40 * small;
    let blood = k.flush * (1.0 + 0.6 * red) * if flush > 0.0 { flush } else { 0.45 * flush };
    let dots = k.spots * (0.35 + 0.65 * red.max(brow)) * (1.0 - lips) * spots(at, bend, 62.0, 0.4, drawn);
    let aged = k.age_spots * old * (1.0 - lips) * spots(at, bend, 27.0, 0.22, drawn);
    let brown = k.clouds * (0.6 * far * cloud + 0.5 * show(210.0, drawn) * wave(at * 210.0 + vec2(11.0, 0.0)).0) + dots + aged;
    let pigment = std::array::from_fn(|c| (-(blood * k.blood[c] + brown * k.brown[c])).exp());
    Relief { slope: slope * scale, roughness: k.shine * shine, oil, tint: 1.0 - k.pore_tint * (deep * share).min(1.0) + 0.03 * shine, pigment }
}
// The mirror's end.

/// Millimetres to one unit of a face's and a body's texture coordinates, about.
const FACE_MM: f32 = 400.0;
const BODY_MM: f32 = 1300.0;

/// The relief at 160 x 160 places of the square of `wide` round `centre`.
fn patch(kind: f32, centre: Vec2, wide: f32, pixel: f32) -> Vec<Relief> {
    let k = constants();
    (0..160 * 160).map(|n| relief(&k, centre + (vec2((n % 160) as f32, (n / 160) as f32) / 159.0 - 0.5) * wide, pixel, kind)).collect()
}

/// The root mean square of the normal's tilt, degrees, across (x) and along (y) the coordinates.
fn tilt(patch: &[Relief], mm: f32) -> Vec2 {
    let sum = patch.iter().fold(Vec2::ZERO, |s, r| s + (r.slope / mm) * (r.slope / mm)) / patch.len() as f32;
    vec2(sum.x.sqrt().atan().to_degrees(), sum.y.sqrt().atan().to_degrees())
}

const CHEEK: Vec2 = vec2(0.40, 0.47);
const BROW: Vec2 = vec2(0.50, 0.28);
const LIPS: Vec2 = vec2(0.50, 0.58);

/// Seen from close the normal tilts by some degrees: more than the hundredth of a degree the
/// value noise it replaces gives (nif_material.wesl `micro_uv_bump` on a face, worked out here
/// from its own numbers), less than a rough stone's.
#[test]
fn it_tilts_the_normal_by_some_degrees() {
    let near = 0.2 / FACE_MM;
    for (name, kind, centre, mm, pixel) in [("cheek", 1.0, CHEEK, FACE_MM, near), ("hand", 3.0, vec2(0.3, 0.6), FACE_MM, near), ("body", 4.0, vec2(0.3, 0.6), BODY_MM, 0.2 / BODY_MM)] {
        let t = tilt(&patch(kind, centre, 0.04, pixel), mm).length();
        assert!((2.0..14.0).contains(&t), "{name}: {t} degrees");
        let steepest = patch(kind, centre, 0.04, pixel).iter().map(|r| (r.slope / mm).length()).fold(0.0, f32::max);
        assert!(steepest < 1.0, "{name}: {steepest}, past 45 degrees");
    }
    // The old one: 0.012 x 4 x the noise's change over a quarter of a cell (at most 1) x the
    // coordinates' change for a game unit of 14.3 mm.
    let old_most = (0.012 * 4.0 * 14.3 / FACE_MM).atan().to_degrees();
    assert!(old_most < 0.1, "{old_most}");
}

/// Nothing is finer than two drawn pixels, and it goes evenly: a face that walks away loses it bit
/// by bit, and far off there is none, no shine and no tint either.
#[test]
fn it_shows_nothing_finer_than_the_drawn_pixels() {
    let mut last = f32::MAX;
    for mm in [0.2f32, 0.4, 0.6, 0.8, 1.0, 1.3, 1.6, 2.0, 3.0] {
        let now = tilt(&patch(1.0, CHEEK, 0.04, mm / FACE_MM), FACE_MM).length();
        assert!(now <= last * 1.0001, "a pixel of {mm} mm shows {now} degrees, a finer one {last}");
        last = now;
    }
    assert_eq!(last, 0.0, "the cheek's finest cells are 1 to 2 mm");
    for (cells, pixel) in [(430.0, 0.5 / 430.0), (200.0, 0.6 / 200.0)] {
        assert_eq!(show(cells, pixel), 0.0);
        assert_eq!(show(cells, 0.3 / cells), 1.0);
    }
    for r in patch(2.0, CHEEK, 0.3, 0.01) {
        assert_eq!((r.slope, r.roughness, r.oil, r.tint, r.pigment), (Vec2::ZERO, 0.0, 0.0, 1.0, [1.0; 3]));
    }
}

/// It changes neither the skin's own shape nor its colour on average, only what is small.
#[test]
fn it_keeps_the_mean_of_the_surface() {
    for kind in [1.0, 2.0, 3.0, 4.0] {
        let all = patch(kind, vec2(0.5, 0.45), 0.5, 0.5 / FACE_MM);
        let n = all.len() as f32;
        let mean = all.iter().fold(Vec2::ZERO, |s, r| s + r.slope) / n / FACE_MM;
        assert!(mean.length() < 0.004, "kind {kind}: leans by {mean}");
        assert!((all.iter().map(|r| r.tint).sum::<f32>() / n - 1.0).abs() < 0.02, "kind {kind}: tint");
        assert!((all.iter().map(|r| r.roughness).sum::<f32>() / n).abs() < 0.01, "kind {kind}: roughness");
        assert!(all.iter().all(|r| (0.7..1.1).contains(&r.tint) && r.roughness.abs() <= 0.1), "kind {kind}: bounds");
    }
}

/// The root mean square of one channel's change of colour, in natural logarithms.
fn uneven(patch: &[Relief], channel: usize) -> f32 {
    (patch.iter().map(|r| r.pigment[channel].ln().powi(2)).sum::<f32>() / patch.len() as f32).sqrt()
}

/// The two pigments make the colour uneven by some hundredths, red least of all, without making
/// the skin darker or another colour; and it still shows where a drawn pixel is 0.9 mm wide (a
/// face at 1 m with an upscaler), where pores and fine lines are gone.
#[test]
fn the_colour_is_uneven_and_the_same_on_average() {
    for kind in [1.0, 2.0, 3.0, 4.0] {
        let all = patch(kind, vec2(0.5, 0.45), 0.5, 0.5 / FACE_MM);
        for c in 0..3 {
            let mean = all.iter().map(|r| r.pigment[c]).sum::<f32>() / all.len() as f32;
            assert!((mean - 1.0).abs() < 0.03, "kind {kind}, channel {c}: {mean}");
            assert!(all.iter().all(|r| (0.55..1.22).contains(&r.pigment[c])), "kind {kind}, channel {c}: bounds");
        }
    }
    let cheek = patch(1.0, CHEEK, 0.10, 0.9 / FACE_MM);
    let [red, green, blue] = [0, 1, 2].map(|c| uneven(&cheek, c));
    assert!((0.03..0.12).contains(&green) && red < 0.6 * green && blue > red, "red {red}, green {green}, blue {blue}");
}

/// It fades to nothing before the far limit, not at it, and a face's edge has as much of it as a
/// body, so that no seam shows at the neck.
#[test]
fn the_uneven_colour_ends_without_an_edge() {
    let limit = 0.5 / number("SKIN_SHINE_CELLS");
    assert!(uneven(&patch(1.0, CHEEK, 0.10, limit * 0.97), 1) < 0.002, "a step where it ends");
    let mut last = f32::MAX;
    for part in [0.2, 0.4, 0.6, 0.7, 0.8, 0.9, 1.0] {
        let now = uneven(&patch(1.0, CHEEK, 0.10, limit * part), 1);
        assert!(now <= last * 1.0001 && (last == f32::MAX || last - now < 0.03), "at {part} of the limit {now}, before {last}");
        last = now;
    }
    let neck = uneven(&patch(1.0, vec2(0.5, 0.92), 0.10, 0.5 / FACE_MM), 1);
    let body = uneven(&patch(4.0, vec2(0.3, 0.6), 0.10 * FACE_MM / BODY_MM, 0.5 / BODY_MM), 1);
    assert!((0.7..1.4).contains(&(neck / body)), "{neck} at the neck, {body} on the body");
}

/// The nose shines most, then lips, lids and forehead; the jaw, the neck, hands and bodies are
/// left as their pictures have them, and far off everything is.
#[test]
fn the_nose_the_lips_the_lids_and_the_forehead_shine() {
    let k = constants();
    let near = 0.5 / FACE_MM;
    let oil = |x: f32, y: f32| [1.0, 2.0].map(|kind| relief(&k, vec2(x, y), near, kind).oil);
    let [nose, lips, lid, brow] = [(0.5, 0.445), (0.5, 0.58), (0.41, 0.385), (0.5, 0.28)].map(|(x, y)| oil(x, y)[0]);
    assert!(nose >= lips && lips > lid && lid > brow && brow > 0.2 && nose < 0.8, "nose {nose}, lips {lips}, lid {lid}, forehead {brow}");
    assert_eq!(oil(0.59, 0.385)[0], lid, "both sides alike");
    for (part, x, y) in [("jaw", 0.25, 0.62), ("temple", 0.18, 0.30), ("neck", 0.5, 0.92)] {
        assert_eq!(oil(x, y), [0.0; 2], "{part}");
    }
    for kind in [3.0, 4.0] {
        assert!(patch(kind, vec2(0.5, 0.45), 0.5, near).iter().all(|r| r.oil == 0.0), "kind {kind}");
    }
    let fading = [0.5, 0.7, 0.9, 1.0].map(|part| relief(&k, vec2(0.5, 0.445), 0.5 / k.shine_cells * part, 1.0).oil);
    assert!(fading[0] == nose && fading[1] < nose && fading[2] < fading[1] && fading[3] == 0.0, "{fading:?}");
}

/// Each part of the face has its own: creases run across the forehead and down the lips, an old
/// face's are deeper, pores are on the nose and the inner cheek.
#[test]
fn the_parts_of_the_face_differ() {
    // From a distance at which the fine lines and pores are gone and creases of 3 mm are not.
    let far = 0.29 / 120.0;
    let forehead = tilt(&patch(2.0, BROW, 0.08, far), FACE_MM);
    assert!(forehead.y > 3.0 * forehead.x, "across the forehead: {forehead}");
    let young = tilt(&patch(1.0, BROW, 0.08, far), FACE_MM);
    assert!(forehead.length() > 1.5 * young.length() && young.length() > 0.0, "{forehead} old, {young} young");
    let lips = tilt(&patch(1.0, LIPS, 0.03, 0.2 / FACE_MM), FACE_MM);
    assert!(lips.x > 1.5 * lips.y, "down the lips: {lips}");
    let dark = |centre: Vec2| patch(1.0, centre, 0.04, 0.2 / FACE_MM).iter().filter(|r| r.tint < 0.93).count();
    let (nose, temple) = (dark(vec2(0.5, 0.45)), dark(vec2(0.2, 0.3)));
    assert!(nose > 4 * temple.max(1), "{nose} dark places on the nose, {temple} at the temple");
    assert_eq!(tilt(&patch(0.0, CHEEK, 0.04, 0.0001), FACE_MM), Vec2::ZERO, "skin of its own kind has none");
}

/// No honeycomb and no orange peel: moved along by any distance up to 12 mm, the cheek's relief
/// does not fall on itself again.
#[test]
fn it_does_not_repeat() {
    let k = constants();
    let place = |n: usize| CHEEK + vec2((n % 60) as f32, (n / 60) as f32) * (0.25 / FACE_MM);
    let at = |moved: Vec2| (0..3600).map(|n| relief(&k, place(n) + moved, 0.3 / FACE_MM, 1.0).slope).collect::<Vec<_>>();
    let here = at(Vec2::ZERO);
    let power: f32 = here.iter().map(|s| s.length_squared()).sum();
    for step in 6..48 {
        for way in [vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.7, 0.7)] {
            let there = at(way * (step as f32 * 0.25 / FACE_MM));
            let same: f32 = here.iter().zip(&there).map(|(a, b)| a.dot(*b)).sum();
            assert!(same.abs() < 0.35 * power, "{} mm {way}: {}", step as f32 * 0.25, same / power);
        }
    }
}
