//! The grain of clothes (`NVF_OUTFIT_GRAIN`; nvf-assets outfit_grain.wesl): where it is compiled in,
//! validated by Naga, and its numbers by an f32 mirror of the WESL. The mirror reads the constants
//! from the WESL text, `the_mirror_is_of_this_text` holds it to the rest, and the functions shared
//! with the skin's relief are mirrored in skin_relief.rs.

use crate::skin_relief::{crease, lines, show, wave};
use crate::support;
use glam::{vec2, Vec2};
use support::{Compiled, Compiler};

fn has_grain(compiled: &Compiled) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains("outfit_threads")))
}

/// On clothes with its def, lit by the sky or not, in the first-person view too; not without its
/// def, without texture coordinates or on what is no garment.
#[test]
fn clothes_have_the_grain_where_it_is_asked_for() {
    let mut compiler = Compiler::with_sss(true);
    let garment = ["NVF_OUTFIT", "NVF_PHYSICAL_PBR", "VERTEX_UVS", "VERTEX_UVS_A", "STANDARD_MATERIAL_BASE_COLOR_TEXTURE"];
    for more in [&[][..], &["ENVIRONMENT_MAP"][..], &["SKINNED"][..], &["FIRST_PERSON_DEPTH", "SHADE_LIGHT"][..], &["STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"][..], &["BINDLESS"][..]] {
        let mut defs = garment.to_vec();
        defs.extend(more);
        assert!(!has_grain(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "{defs:?}: none without its def");
        defs.push("NVF_OUTFIT_GRAIN");
        assert!(has_grain(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "{defs:?}");
    }
    for other in [&["NVF_PHYSICAL_PBR"][..], &["NVF_PHYSICAL_PBR", "NVF_SKIN_SSS"][..], &["NVF_PHYSICAL_PBR", "NVF_HAIR"][..]] {
        assert!(!has_grain(&compiler.compile("nvf_assets/nif_material.wesl", &[other, &["NVF_OUTFIT_GRAIN"][..]].concat())), "{other:?}");
    }
}

fn wesl() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nvf-assets/src/outfit_grain.wesl");
    std::fs::read_to_string(path).expect("outfit_grain.wesl").replace("\r\n", "\n")
}

/// The functions' text without comments, blank lines and indentation, as one FNV-1a number.
#[test]
fn the_mirror_is_of_this_text() {
    let source = wesl();
    let code = &source[source.find("fn outfit_picture_size").expect("the first function")..];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        for b in line.bytes().chain([b'\n']) {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, MIRRORED, "outfit_grain.wesl's functions changed: change the mirror in this file with them, then put this sum ({sum:#x}) in MIRRORED");
}

const MIRRORED: u64 = 0x608d_0f09_79ff_41c4;

fn number(name: &str) -> f32 {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let start = format!("const {name}: f32 = ");
    let line = TEXT.get_or_init(wesl).lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    line.trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

// The mirror.
struct Constants {
    weave: f32,
    threads: f32,
    creases: f32,
    thread_tint: f32,
    wear_tint: f32,
    leather_grain: f32,
    leather_creases: f32,
    leather_tint: f32,
    leather_shine: f32,
}

fn constants() -> Constants {
    Constants {
        weave: number("CLOTH_WEAVE"),
        threads: number("CLOTH_THREADS"),
        creases: number("CLOTH_CREASES"),
        thread_tint: number("CLOTH_THREAD_TINT"),
        wear_tint: number("CLOTH_WEAR_TINT"),
        leather_grain: number("LEATHER_GRAIN"),
        leather_creases: number("LEATHER_CREASES"),
        leather_tint: number("LEATHER_TINT"),
        leather_shine: number("LEATHER_SHINE"),
    }
}

struct Grain {
    slope: Vec2,
    roughness: f32,
    tint: f32,
}

fn threads(p: Vec2, wide: f32, long: f32, pixel: f32) -> (f32, Vec2) {
    let cells = vec2(1.0 / wide, 1.0 / long);
    let (at, change) = wave(p * cells);
    let show = show(cells.x, pixel);
    (at * show, change * cells * show)
}

fn creases(p: Vec2, size: f32, pixel: f32) -> Vec2 {
    let cells = 1.0 / size;
    let show = show(2.0 * cells, pixel);
    if show <= 0.0 {
        return Vec2::ZERO;
    }
    let a = crease(vec2(0.80 * p.x + 0.60 * p.y, 0.80 * p.y - 0.60 * p.x) * vec2(0.45, 1.0) * cells, 0.30) * vec2(0.45, 1.0);
    let b = crease((vec2(0.92 * p.x - 0.39 * p.y, 0.92 * p.y + 0.39 * p.x) * vec2(1.0, 0.45) + 37.0) * cells, 0.30) * vec2(1.0, 0.45);
    (vec2(0.80 * a.x - 0.60 * a.y, 0.60 * a.x + 0.80 * a.y) + vec2(0.92 * b.x + 0.39 * b.y, 0.92 * b.y - 0.39 * b.x)) * (cells * show)
}

fn grain(k: &Constants, p: Vec2, pixel: f32, kind: f32) -> Grain {
    if kind > 2.5 || pixel >= 12.0 {
        return Grain { slope: Vec2::ZERO, roughness: 0.0, tint: 1.0 };
    }
    let wear = 0.5 * show(1.0 / 24.0, pixel) * wave(p / 24.0).0 + 0.5 * show(1.0 / 6.5, pixel) * wave(p / 6.5 + 19.0).0;
    let folds = creases(p, 21.0, pixel) + 0.6 * creases(p + 71.0, 9.0, pixel);
    let patchy = 0.65 + 0.35 * wave(p / 40.0 + 5.0).0;
    if kind < 1.5 {
        let bend = 0.9 * wave(p / 7.0 + 3.0).0;
        let grain = lines(p, bend, 1.0 / 1.9, pixel) + 1.2 * lines(p, bend, 1.0 / 4.2, pixel);
        return Grain { slope: patchy * (k.leather_grain * grain + k.leather_creases * folds), roughness: k.leather_shine * wear, tint: 1.0 + k.leather_tint * wear };
    }
    let both = |p: Vec2, apart: [f32; 2]| {
        let (fine, coarse) = (threads(p + apart[0], 1.3, 17.0, pixel), threads(p + apart[1], 3.4, 34.0, pixel));
        (fine.0 + 0.8 * coarse.0, fine.1 + 0.8 * coarse.1)
    };
    let (down, across) = (both(p, [0.0, 11.0]), both(vec2(p.y, p.x), [23.0, 47.0]));
    let (x, y) = (5.236 * p.x, 5.236 * p.y);
    let weave = show(1.0 / 1.2, pixel) * 5.236 * vec2(-x.sin() * y.cos(), -x.cos() * y.sin());
    let slope = k.weave * weave + k.threads * (down.1 + vec2(across.1.y, across.1.x)) + (k.creases * patchy) * folds;
    Grain { slope, roughness: 0.0, tint: 1.0 + k.thread_tint * 0.5 * (down.0 + across.0) + k.wear_tint * wear }
}
// The mirror's end.

const LEATHER: f32 = 1.0;
const CLOTH: f32 = 2.0;
const METAL: f32 = 3.0;

/// A drawn pixel on somebody 1 m away, mm: 2560 x 1440 with an upscaler's 1706 x 960.
const TALKING: f32 = 0.9;

/// The grain at 200 x 200 places of a square `wide` mm across.
fn patch(kind: f32, wide: f32, pixel: f32) -> Vec<Grain> {
    let k = constants();
    (0..200 * 200).map(|n| grain(&k, vec2(700.0, 900.0) + vec2((n % 200) as f32, (n / 200) as f32) * (wide / 199.0), pixel, kind)).collect()
}

/// The root mean square of the normal's tilt, degrees.
fn tilt(patch: &[Grain]) -> f32 {
    (patch.iter().map(|g| g.slope.length_squared()).sum::<f32>() / patch.len() as f32).sqrt().atan().to_degrees()
}

/// The root mean square of the colour's change.
fn uneven(patch: &[Grain]) -> f32 {
    (patch.iter().map(|g| (g.tint - 1.0).powi(2)).sum::<f32>() / patch.len() as f32).sqrt()
}

/// Threads and creases tilt the normal by some degrees, where the micro-grain in their place does
/// by some hundredths of one: its slope lacks the number of repeats, so what stands there is its
/// height for a whole garment (worked out here from nif_material.wesl's numbers on a picture of
/// 1.5 to 3.7 m), and its threads are 5 to 13 mm wide.
#[test]
fn it_tilts_the_normal_by_some_degrees() {
    for (name, kind) in [("leather", LEATHER), ("cloth", CLOTH)] {
        let near = patch(kind, 60.0, 0.2);
        let t = tilt(&near);
        assert!((3.0..16.0).contains(&t), "{name}: {t} degrees");
        let steepest = near.iter().map(|g| g.slope.length()).fold(0.0, f32::max);
        assert!(steepest < 1.0, "{name}: {steepest}, past 45 degrees");
        let talking = tilt(&patch(kind, 60.0, TALKING));
        assert!((1.5..t).contains(&talking), "{name}, 1 m away: {talking} degrees");
    }
    for picture in [1500.0f32, 3700.0] {
        let old = (0.045 * std::f32::consts::SQRT_2 * 14.3 / picture).atan().to_degrees();
        assert!(old < 0.04, "the twill's steepest: {old} degrees");
        assert!((5.0..14.0).contains(&(picture / 280.0)), "its threads: {} mm", picture / 280.0);
    }
}

/// Nothing is finer than two drawn pixels and it goes evenly, to nothing at the far limit, not
/// with a step there.
#[test]
fn it_shows_nothing_finer_than_the_drawn_pixels() {
    for kind in [LEATHER, CLOTH] {
        let mut last = (f32::MAX, f32::MAX);
        for pixel in [0.2f32, 0.4, 0.6, 0.9, 1.3, 1.9, 2.6, 3.5, 5.0, 7.0, 9.0, 10.5, 11.9] {
            let p = patch(kind, 400.0, pixel);
            let now = (tilt(&p), uneven(&p));
            assert!(now.0 <= last.0 * 1.0001 && now.1 <= last.1 * 1.0001, "kind {kind}: a pixel of {pixel} mm shows {now:?}, a finer one {last:?}");
            last = now;
        }
        assert!(last.0 == 0.0 && last.1 < 0.001, "kind {kind}: a step at the far limit, {last:?}");
        assert!(patch(kind, 400.0, 12.0).iter().all(|g| (g.slope, g.roughness, g.tint) == (Vec2::ZERO, 0.0, 1.0)));
    }
}

/// It keeps the garment's own shape, colour and shine on average.
#[test]
fn it_keeps_the_mean_of_the_garment() {
    for kind in [LEATHER, CLOTH] {
        let all = patch(kind, 900.0, 0.5);
        let n = all.len() as f32;
        let mean = all.iter().fold(Vec2::ZERO, |s, g| s + g.slope) / n;
        assert!(mean.length() < 0.004, "kind {kind}: leans by {mean}");
        assert!((all.iter().map(|g| g.tint).sum::<f32>() / n - 1.0).abs() < 0.02, "kind {kind}: tint");
        assert!((all.iter().map(|g| g.roughness).sum::<f32>() / n).abs() < 0.01, "kind {kind}: roughness");
        assert!(all.iter().all(|g| (0.45..1.55).contains(&g.tint) && g.roughness.abs() <= 0.2), "kind {kind}: bounds");
    }
}

/// On somebody one talks to the colour is still uneven by some hundredths; plates of metal have
/// none of it.
#[test]
fn it_shows_at_talking_distance_and_not_on_metal() {
    for kind in [LEATHER, CLOTH] {
        let u = uneven(&patch(kind, 200.0, TALKING));
        assert!((0.03..0.15).contains(&u), "kind {kind}: {u}");
    }
    assert!(patch(METAL, 200.0, TALKING).iter().all(|g| (g.slope, g.roughness, g.tint) == (Vec2::ZERO, 0.0, 1.0)));
}

/// Threads run down and across, evenly; moved along by 4 to 40 mm the cloth does not fall on
/// itself again, so that no tiles show.
#[test]
fn it_does_not_repeat() {
    let k = constants();
    let square = patch(CLOTH, 200.0, TALKING).iter().fold(Vec2::ZERO, |s, g| s + g.slope * g.slope);
    assert!((0.6..1.7).contains(&(square.x / square.y)), "{square}");
    for kind in [LEATHER, CLOTH] {
        let at = |moved: Vec2| (0..80 * 80).map(|n| grain(&k, vec2(300.0, 500.0) + vec2((n % 80) as f32, (n / 80) as f32) * 0.7 + moved, TALKING, kind).slope).collect::<Vec<_>>();
        let here = at(Vec2::ZERO);
        let power: f32 = here.iter().map(|s| s.length_squared()).sum();
        for step in 8..80 {
            for way in [vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.7, 0.7)] {
                let same: f32 = here.iter().zip(&at(way * (step as f32 * 0.5))).map(|(a, b)| a.dot(*b)).sum();
                assert!(same.abs() < 0.5 * power, "kind {kind}, {} mm {way}: {}", step as f32 * 0.5, same / power);
            }
        }
    }
}
