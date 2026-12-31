//! The eyes of people drawn as eyes (`NVF_EYE_LOOK`; nvf-assets eye_look.wesl): where it is
//! compiled in, validated by Naga, and what it makes of an eye by an f32 mirror of the WESL. The
//! mirror reads the constants from the WESL text, and `the_mirror_is_of_this_text` holds it to the
//! rest. The eyes here are made up.

use crate::support;
use support::{Compiled, Compiler};

const NIF: &str = "nvf_assets/nif_material.wesl";
const DEF: &str = "NVF_EYE_LOOK";

fn has(compiled: &Compiled, needle: &str) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(needle)))
}

/// On an eye with the coordinates of its round iris: the look in place of the plain eye's own iris,
/// ring and lighting, with every light the eye can have.
#[test]
fn an_eye_has_the_look_where_it_is_asked_for() {
    for (physical, pairing) in [(false, false), (true, false), (true, true)] {
        let mut compiler = Compiler::for_run(physical, true, false, pairing);
        for more in [&[][..], &["ENVIRONMENT_MAP", "NVF_PBR_REFLECT"][..], &["ENVIRONMENT_MAP", "NVF_AMBIENT_OCCLUSION", "NVF_RTGI_VOLUME"][..], &["FACEGEN_TINT", "NVF_FACE_TINT"][..], &["BINDLESS"][..], &["VERTEX_COLORS", "STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"][..]] {
            let mut defs = vec!["NVF_EYE", "STANDARD_MATERIAL_CLEARCOAT", "VERTEX_UVS_B"];
            defs.extend(more);
            if physical {
                defs.push("NVF_PHYSICAL_PBR");
            }
            let plain = compiler.compile(NIF, &defs);
            assert!(!has(&plain, "eye_look") && has(&plain, "eye_iris_shift"), "{defs:?}: none without its def");
            defs.extend([DEF, "NVF_EYE_GLINT"]);
            let look = compiler.compile(NIF, &defs);
            for part in ["eye_look_shift", "eye_look_color", "eye_look_shade", "eye_look_coat", "eye_look_normal", "eye_look_tone"] {
                assert!(has(&look, part), "physical {physical}, {defs:?}: {part}");
            }
            assert!(!has(&look, "eye_look_lid") && !has(&look, "eye_limbus") && !has(&look, "eye_iris_"), "{defs:?}: the plain eye's own parts are gone");
        }
    }
}

/// On a face with an offset image, the lower lid's edge and nothing of the eye; not on skin without
/// one, nor in the depth-only passes.
#[test]
fn a_face_has_the_edge_of_its_lids_shaded() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        for more in [&[][..], &["NVF_FACE_TINT"][..], &["NVF_SKIN_RELIEF", "VERTEX_UVS_B", "SKINNED"][..], &["BINDLESS"][..]] {
            let mut defs = vec!["NVF_SKIN_SSS", "FACEGEN_TINT", DEF];
            defs.extend(more);
            let face = compiler.compile(NIF, &defs);
            assert!(has(&face, "eye_look_lid") && has(&face, "facegen_note") && !has(&face, "eye_look_color"), "{defs:?}");
        }
        assert!(!has(&compiler.compile(NIF, &["NVF_SKIN_SSS", DEF]), "eye_look"), "skin without an offset");
    }
}

fn wesl(path: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace("\r\n", "\n")
}

const LOOK: &str = "nvf-assets/src/eye_look.wesl";

/// The mirrored functions' text without comments, blank lines and indentation, as one FNV-1a
/// number.
#[test]
fn the_mirror_is_of_this_text() {
    let source = wesl(LOOK);
    let code = &source[source.find("fn eye_look_iris").expect("the first mirrored function")..];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        for b in line.bytes().chain(*b"\n") {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, MIRRORED, "eye_look.wesl's functions changed: change the mirror in this file with them, then put this sum ({sum:#x}) in MIRRORED");
}

const MIRRORED: u64 = 0x64c2_6066_165f_dfb7;

/// A constant of the WESL, `1`, `2` or `3` numbers.
fn numbers<const N: usize>(name: &str) -> [f32; N] {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let start = format!("const {name}: ");
    let line = TEXT.get_or_init(|| wesl(LOOK)).lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    let value = line.split_once(" = ").expect("a value").1.trim_end_matches(';');
    let inner = value.split_once('(').map_or(value, |(_, v)| v.trim_end_matches(')'));
    let all: Vec<f32> = inner.split(',').map(|v| v.trim().parse().unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
    all.try_into().unwrap_or_else(|v| panic!("{name}: {v:?}"))
}

fn number(name: &str) -> f32 {
    numbers::<1>(name)[0]
}

type Rgb = [f32; 3];

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

fn light(c: Rgb) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(1_597_334_677) ^ (y as u32).wrapping_mul(3_812_015_801);
    h = h.wrapping_mul(0x27d4_eb2d);
    h ^= h >> 15;
    h as f32 * (1.0 / 4_294_967_295.0)
}

fn noise(turn: f32, depth: f32, around: i32, row: i32) -> f32 {
    let x = turn * around as f32;
    let (i, j) = (x.floor() as i32, depth.floor() as i32);
    let (f, g) = (smoothstep(0.0, 1.0, x - x.floor()), smoothstep(0.0, 1.0, depth - depth.floor()));
    let a = (i % around + around) % around;
    let b = (a + 1) % around;
    mix(mix(hash(a, j + row), hash(b, j + row), f), mix(hash(a, j + 1 + row), hash(b, j + 1 + row), f), g)
}

fn fibres(at: [f32; 2], fine: f32) -> f32 {
    let r = at[0].hypot(at[1]);
    let depth = number("EYE_LOOK_FIBRES") * smoothstep(0.22, 0.45, r) * (1.0 - smoothstep(0.86, 1.0, r)) * (1.0 - smoothstep(0.04, 0.12, fine));
    if depth <= 0.0 {
        return 1.0;
    }
    let straight = at[1].atan2(at[0]) / std::f32::consts::TAU + 0.5;
    let turn = straight + 0.012 * (noise(straight, r * 4.0, 24, 40) - 0.5);
    let strands = 0.6 * noise(turn, r * 2.5, 72, 0) + 0.4 * noise(turn, r * 4.0, 168, 20);
    1.0 + depth * (2.0 * smoothstep(0.2, 0.8, strands) - 1.0)
}

fn iris_share(at: [f32; 2], fine: f32) -> f32 {
    let edge = number("EYE_LOOK_EDGE").max(0.5 * fine);
    1.0 - smoothstep(1.0 - edge, 1.0 + edge, at[0].hypot(at[1]))
}

fn shade(uv: [f32; 2]) -> Rgb {
    let upper = number("EYE_LOOK_LID") * (1.0 - smoothstep(0.31, 0.50, uv[1]));
    let lower = number("EYE_LOOK_LOWER") * smoothstep(0.54, 0.64, uv[1]);
    let corner = number("EYE_LOOK_CORNER") * smoothstep(0.18, 0.36, (uv[0] - 0.5).abs());
    let left = (1.0 - upper - lower - corner).max(number("EYE_LOOK_LEAST"));
    [0.82, 0.96, 1.10].map(|p| left.powf(p))
}

fn color(picture: Rgb, white: Rgb, iris: Rgb, at: [f32; 2], uv: [f32; 2], fine: f32) -> Rgb {
    let r = at[0].hypot(at[1]);
    let tone = white.map(|c| c.max(1e-4));
    let veins = smoothstep(0.10, 0.55, light(picture) / light(tone)) * smoothstep(0.42, 0.56, uv[1]) * smoothstep(1.12, 1.35, r);
    let most = tone[0].max(tone[1].max(tone[2]));
    let painted = smoothstep(0.35, 0.60, (most - tone[0].min(tone[1].min(tone[2]))) / most);
    let (look_white, rose) = (numbers::<3>("EYE_LOOK_WHITE"), 0.5 * smoothstep(0.20, 0.36, (uv[0] - 0.5).abs()));
    let ball: Rgb = std::array::from_fn(|k| {
        let own = tone[k] * look_white[k] * mix(1.0, (picture[k] / tone[k]).clamp(0.45, 1.6), veins);
        mix(own, picture[k], painted) * mix(1.0, [1.0, 0.74, 0.68][k], rose)
    });
    let drawn: Rgb = std::array::from_fn(|k| mix(iris[k], picture[k].clamp(0.5 * iris[k], 1.6 * iris[k]), 0.6));
    let y = light(drawn);
    let edge = number("EYE_LOOK_PUPIL_EDGE").max(0.5 * fine);
    let gain = mix(number("EYE_LOOK_INNER"), number("EYE_LOOK_RIM"), smoothstep(0.35, 1.0, r))
        * fibres(at, fine)
        * mix(number("EYE_LOOK_PUPIL_KEEP"), 1.0, smoothstep(number("EYE_LOOK_PUPIL") - edge, number("EYE_LOOK_PUPIL") + edge, r));
    let share = iris_share(at, fine);
    std::array::from_fn(|k| mix(ball[k], (y + (drawn[k] - y) * number("EYE_LOOK_COLOUR")).max(0.15 * y) * gain, share))
}

fn coat(r: f32, pixel: f32) -> [f32; 2] {
    let (strength, rough, out) = (numbers::<2>("EYE_LOOK_COAT"), numbers::<2>("EYE_LOOK_COAT_ROUGH"), smoothstep(0.95, 1.35, r));
    let spread = pixel / number("EYE_LOOK_BALL");
    [mix(strength[0], strength[1], out), (mix(rough[0], rough[1], out).powi(4) + (0.5 * spread * spread).min(0.18)).sqrt().sqrt()]
}

fn lid(uv: [f32; 2], up: f32) -> Rgb {
    let left = smoothstep(0.350, 0.372, uv[0]) * (1.0 - smoothstep(0.430, 0.447, uv[0]));
    let right = smoothstep(0.553, 0.570, uv[0]) * (1.0 - smoothstep(0.628, 0.650, uv[0]));
    let edge = smoothstep(0.391, 0.3955, uv[1]) * (1.0 - smoothstep(0.4035, 0.4105, uv[1]));
    [0.80, 1.0, 1.02].map(|p| (1.0 - number("EYE_LOOK_LID_EDGE") * left.max(right) * edge * smoothstep(0.15, 0.60, up)).powf(p))
}

/// Made-up tones: a white, and a brown, a dark brown, a blue, a green and a grey iris.
const WHITE: Rgb = [0.42, 0.40, 0.38];
const IRISES: [(&str, Rgb); 5] = [("brown", [0.10, 0.065, 0.04]), ("dark brown", [0.045, 0.03, 0.02]), ("blue", [0.09, 0.14, 0.20]), ("green", [0.09, 0.13, 0.07]), ("grey", [0.14, 0.15, 0.16])];

/// The picture's coordinates of a place on an eye that is not stretched.
fn uv(at: [f32; 2]) -> [f32; 2] {
    let (middle, radius) = (numbers::<2>("EYE_LOOK_CENTRE"), number("EYE_LOOK_RADIUS"));
    [middle[0] + radius * at[0], middle[1] + radius * at[1]]
}

/// The eye's colour with its lids' shade, where the picture is of the tones alone.
fn eye(iris: Rgb, at: [f32; 2], fine: f32) -> Rgb {
    let picture = if at[0].hypot(at[1]) < 1.0 { iris } else { WHITE };
    let (color, shade) = (color(picture, WHITE, iris, at, uv(at), fine), shade(uv(at)));
    std::array::from_fn(|k| color[k] * shade[k])
}

/// The mean over a ring of radius `r` below and beside the middle, where the lids leave it light.
fn ring(iris: Rgb, r: f32) -> Rgb {
    let around: Vec<Rgb> = (0..180).map(|i| (i as f32).to_radians()).map(|a| eye(iris, [r * a.cos(), 0.6 * r * a.sin()], 0.01)).collect();
    std::array::from_fn(|k| around.iter().map(|c| c[k]).sum::<f32>() / around.len() as f32)
}

/// Every eye has a pupil that is near black, a rim darker than the iris, and a white lighter than
/// all of it.
#[test]
fn an_eye_has_a_pupil_a_rim_and_a_white() {
    for (name, iris) in IRISES {
        let [pupil, inner, rim, white] = [0.1, 0.55, 0.95, 1.6].map(|r| light(ring(iris, r)));
        assert!(pupil < 0.05 * inner, "{name}: pupil {pupil} iris {inner}");
        assert!(rim < 0.75 * inner, "{name}: rim {rim} iris {inner}");
        assert!(white > 1.1 * inner, "{name}: white {white} iris {inner}");
    }
}

/// A blue eye is blue, a green one green and a grey one grey: the colours keep their order, and
/// their distance from grey grows by no more than the look's own share.
#[test]
fn an_iris_keeps_its_colour() {
    for (name, iris) in IRISES {
        let got = ring(iris, 0.55);
        let y = light(got);
        for k in 0..3 {
            let (before, after) = (iris[k] / light(iris) - 1.0, got[k] / y - 1.0);
            assert!((after - number("EYE_LOOK_COLOUR") * before).abs() < 0.12, "{name} {k}: {before} became {after}");
        }
        let most = |c: Rgb| (0..3).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap();
        assert_eq!(most(iris), most(got), "{name}: {got:?}");
    }
}

/// The pictures are black above the iris; the eye is white there, in the lid's shade. A white that
/// is painted red stays as painted.
#[test]
fn the_white_is_the_pictures_tone_and_not_its_painted_shadow() {
    let above = [1.4, -0.5];
    let got = color([0.01; 3], WHITE, IRISES[0].1, above, uv(above), 0.01);
    let below = [1.4, 0.5];
    let free = color(WHITE, WHITE, IRISES[0].1, below, uv(below), 0.01);
    assert!((light(got) / light(free) - 1.0).abs() < 0.05, "{got:?} {free:?}");
    assert!(free[0] > free[1] && free[1] > free[2] && free[2] > 0.7 * free[0], "a little yellow: {free:?}");
    let red = [0.5, 0.12, 0.08];
    let kept = color(red, red, IRISES[0].1, below, uv(below), 0.01);
    assert!((kept[0] - red[0]).abs() < 1e-4 && kept[1] <= red[1] && kept[1] > 0.8 * red[1], "{kept:?}");
}

/// The shade is deepest under the upper lid, and never black.
#[test]
fn the_lids_shade_the_eye() {
    let [under, middle, low, corner] = [[0.5, 0.33], [0.5, 0.51], [0.5, 0.62], [0.86, 0.51]].map(|uv| shade(uv)[1]);
    assert!(under < 0.55 && under < low && low < middle && corner < middle, "{under} {middle} {low} {corner}");
    assert!(middle > 0.97);
    for uv in [[0.1, 0.1], [0.9, 0.9], [0.5, 0.0]] {
        assert!(shade(uv).iter().all(|&c| c > 0.15 && c <= 1.0), "{uv:?}");
    }
}

/// Far off the fibres are gone, and the edges of the pupil and the iris are at least a pixel wide,
/// so that a small eye's light does not hang on where its pixels lie: moved across them by parts of
/// a pixel, an eye of six pixels sends the same light to a few hundredths.
#[test]
fn a_far_eye_does_not_flicker() {
    assert!((fibres([0.5, 0.2], 0.12) - 1.0).abs() < 1e-6);
    let fine = 0.35;
    let sum = |shift: f32| -> f32 {
        let mut sum = 0.0;
        for j in -8..=8 {
            for i in -8..=8 {
                let at = [(i as f32 + shift) * fine, (j as f32 + 0.5 * shift) * fine];
                if at[0].hypot(at[1]) < 1.2 {
                    let one = eye(IRISES[1].1, at, fine);
                    sum += light(WHITE) - light(one) / shade(uv(at))[1];
                }
            }
        }
        sum
    };
    let all: Vec<f32> = (0..10).map(|i| sum(i as f32 * 0.1)).collect();
    let mean = all.iter().sum::<f32>() / 10.0;
    assert!(all.iter().all(|s| (s / mean - 1.0).abs() < 0.08), "{all:?}");
}

/// The highlight's roughness grows with the pixel, from the cornea's own; its peak (which goes with
/// one over the square of the squared roughness) falls as its width grows.
#[test]
fn the_highlight_is_no_smaller_than_a_pixel() {
    let [near, close, far, farther] = [0.0, 0.02, 0.11, 0.4].map(|pixel| coat(0.5, pixel)[1]);
    assert!((near - numbers::<2>("EYE_LOOK_COAT_ROUGH")[0]).abs() < 1e-6);
    assert!(near <= close && close < far && far < farther && farther < 0.75, "{near} {close} {far} {farther}");
    // The lobe's width in the normal's slope, against the slope between two pixels.
    assert!(far * far > 0.6 * 0.11 / number("EYE_LOOK_BALL"), "{far}");
    assert!(coat(2.0, 0.0)[0] < 0.5 * coat(0.0, 0.0)[0], "the white is less wet than the cornea");
}

/// The lower lid's edge loses about half its light where it looks up, and nothing else of the face
/// changes.
#[test]
fn the_lids_edge_and_nothing_else() {
    for x in [0.40, 0.60] {
        assert!((0.4..0.5).contains(&lid([x, 0.40], 1.0)[1]), "{x}");
        assert_eq!(lid([x, 0.40], 0.1), [1.0; 3], "an edge that does not look up");
    }
    for uv in [[0.5, 0.40], [0.40, 0.45], [0.40, 0.38], [0.36, 0.48], [0.64, 0.48], [0.5, 0.6]] {
        assert_eq!(lid(uv, 1.0), [1.0; 3], "{uv:?}");
    }
}

/// The look's own catchlight (nvforever sss.wesl), of a person who looks at the viewer: on the
/// iris, beside and above the pupil and clear of it.
#[test]
fn the_catchlight_lies_beside_the_pupil() {
    let source = wesl("nvforever/src/sss.wesl");
    let lines: Vec<&str> = source.lines().collect();
    let of = |name: &str| -> Vec<f32> {
        let at = lines.iter().enumerate().position(|(i, l)| i > 0 && lines[i - 1] == "@if(NVF_EYE_LOOK)" && l.starts_with(&format!("const {name}: "))).unwrap_or_else(|| panic!("{name}"));
        let value = lines[at].split_once(" = ").unwrap().1.trim_end_matches(';');
        value.trim_start_matches("vec2(").trim_end_matches(')').split(',').map(|v| v.trim().parse().unwrap()).collect()
    };
    let (up, side, half) = (of("NVF_GLINT_UP")[0], of("NVF_GLINT_SIDE")[0], of("NVF_GLINT_HALF"));
    // Where a ball mirrors the direction (side, up, 1) toward (0, 0, 1): its normal lies half-way.
    // The iris is a disc of about 0.45 of the ball's radius.
    let mirrored = |x: f32, y: f32| {
        let long = (x * x + y * y + 1.0).sqrt();
        let n = [x, y, 1.0 + long];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        [n[0] / len / 0.45, n[1] / len / 0.45]
    };
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = mirrored(side + x * half[0], up + y * half[1]);
        let r = at[0].hypot(at[1]);
        assert!(at[0] > 0.0 && at[1] > 0.0 && r > number("EYE_LOOK_PUPIL") + 0.1 && r < 1.0, "{at:?}");
    }
}
