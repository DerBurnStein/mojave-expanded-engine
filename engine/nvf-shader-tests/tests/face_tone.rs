//! The face in the tone of the same person's body (`NVF_FACE_TONE`; nvf-assets face_tone.wesl):
//! where it is compiled in, validated by Naga, and what it does to a face by an f32 mirror of the
//! WESL, held to its text as in `face_tint.rs`. The people here are made up.

use crate::face_tint::{dot, has, light, mix, number as tint_number, person, share};
use crate::support::Compiler;

const NIF: &str = "nvf_assets/nif_material.wesl";
const DEFS: [&str; 3] = ["FACEGEN_TINT", "NVF_FACE_TINT", "NVF_FACE_TONE"];

/// On a face or a body with an offset, under both lightings; not without the def, and not on a
/// shape without an offset.
#[test]
fn a_shape_with_an_offset_has_the_rule_where_it_is_asked_for() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        for more in [&[][..], &["NVF_SKIN_SSS"][..], &["NVF_SKIN_SSS", "NVF_SKIN_RELIEF", "SKINNED"][..], &["BINDLESS"][..], &["VERTEX_COLORS"][..], &["NVF_SKIN_SSS", "NVF_EYE_LOOK", "STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"][..]] {
            let mut defs = DEFS[..2].to_vec();
            defs.extend(more);
            assert!(!has(&compiler.compile(NIF, &defs), "face_tone"), "{defs:?}: none without its def");
            defs.push(DEFS[2]);
            let toned = compiler.compile(NIF, &defs);
            assert!(has(&toned, "face_tone_texel") && has(&toned, "facegen_neck_note"), "physical {physical}, {defs:?}");
            let skin = more.contains(&"NVF_SKIN_SSS");
            assert_eq!((has(&toned, "face_tone_oil"), has(&toned, "face_tone_shine")), (skin, skin), "physical {physical}, {defs:?}");
        }
        assert!(!has(&compiler.compile(NIF, &["NVF_SKIN_SSS", DEFS[1], DEFS[2]]), "face_tone"), "no offset, no rule");
    }
}

fn wesl() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nvf-assets/src/face_tone.wesl");
    std::fs::read_to_string(path).expect("face_tone.wesl").replace("\r\n", "\n")
}

/// The functions' text without comments, blank lines and indentation, as one FNV-1a number.
#[test]
fn the_mirror_is_of_this_text() {
    let source = wesl();
    let code = &source[source.find("fn face_tone_skin").expect("the first mirrored function")..];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        for b in line.bytes().chain(*b"\n") {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, MIRRORED, "face_tone.wesl's functions changed: change the mirror in this file with them, then put this sum ({sum:#x}) in MIRRORED");
}

const MIRRORED: u64 = 0x6f6f_0a9f_0af1_391b;

fn number(name: &str) -> f32 {
    let start = format!("const {name}: f32 = ");
    let text = wesl();
    let line = text.lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    line.trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn darkest() -> [f32; 3] {
    ["FACE_TONE_DARKEST_RED", "FACE_TONE_DARKEST_GREEN", "FACE_TONE_DARKEST_BLUE"].map(number)
}

fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sum(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + b[k])
}

fn between(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| mix(a[k], b[k], t))
}

/// `face_tone_skin`: the skin and how far it went over to the darkest one.
fn skin_of(sum: [f32; 3]) -> ([f32; 3], f32) {
    let skin = sum.map(|c| c.max(0.0));
    let over = (1.0 - light(skin) / light(darkest())).clamp(0.0, 1.0).sqrt();
    (between(skin, darkest(), over), over)
}

/// `face_tone_plain`.
fn plain(picture: [f32; 3], offset: [f32; 3], around: [f32; 3]) -> [f32; 3] {
    let (skin, over) = skin_of(sum(around, offset));
    let even = (light(skin) / light(around).max(0.0001)).powf(1.0 / 2.2).min(1.0);
    std::array::from_fn(|k| skin[k] + (picture[k] - around[k]) * mix(1.0, even, over))
}

/// `face_tone_takes`.
fn takes(body: [f32; 3], skin: [f32; 3]) -> f32 {
    1.0 - smooth(number("FACE_TONE_DARK"), number("FACE_TONE_LIGHT"), light(body) / light(skin).max(0.0001))
}

/// A person: the picture's skin, the offset over it, the hair, the sum at the neck.
struct Who {
    skin: [f32; 3],
    mean: [f32; 3],
    hair: [f32; 3],
    neck: [f32; 3],
}

/// `face_tone`.
fn face(who: &Who, picture: [f32; 3], offset: [f32; 3], around: [f32; 3], v: f32) -> [f32; 3] {
    let (own, own_over) = person(who.skin, who.mean);
    let (body, body_over) = skin_of(who.neck);
    let takes = takes(body, who.skin);
    let tone = between(own, body, takes);
    let base = light(who.skin).max(0.0001);
    let even = mix(
        (light(own) / base).powf(1.0 / 2.2).clamp(tint_number("FACE_TINT_LEAST"), 1.0),
        (light(tone) / base).powf(number("FACE_TONE_CONTRAST") / 2.2).min(1.0),
        takes,
    );
    let deep = mix(even, 1.0, tint_number("FACE_TINT_KEEP") * (1.0 - 0.5 * takes));
    let grey = [0.3, 0.59, 0.11];
    let drawn: [f32; 3] = std::array::from_fn(|k| picture[k] - who.skin[k]);
    let shift: [f32; 3] = std::array::from_fn(|k| offset[k] - who.mean[k]);
    let (drawn_light, shift_light) = (dot(drawn, grey), dot(shift, grey));
    let left = 1.0 - 0.5 * (own_over * (1.0 - takes)).max(body_over * takes);
    let rise = (tint_number("FACE_TINT_RISE") * dot(tone, grey)).max(1.0);
    let up = rise * (1.0 - (-shift_light.max(0.0) * even / rise).exp());
    let step = drawn_light.max(0.0) * even + drawn_light.min(0.0) * deep + up + shift_light.min(0.0) * deep * left;
    let below = plain(picture, offset, around);
    std::array::from_fn(|k| {
        let ruled = tone[k] + step + (drawn[k] - drawn_light) * even + (shift[k] - shift_light) * even * left;
        let lowest = (tone[k] + drawn[k] * even).min(who.hair[k].min(tint_number("FACE_TINT_HAIR") * tone[k]));
        mix(below[k], ruled.max(lowest), share(v))
    })
}

const SKIN: [f32; 3] = [150.0, 116.0, 103.0];
const NECK: [f32; 3] = [158.0, 124.0, 100.0];
const CHEEK: f32 = 0.45;

/// A person with these offsets over the cheeks and at the neck, whose picture is the neck's there.
fn who(mean: [f32; 3], neck: [f32; 3]) -> Who {
    Who { skin: SKIN, mean, hair: [20.0, 18.0, 15.0], neck: sum(NECK, neck) }
}

/// Dark people whose face the game tints lighter, redder or darker than the body.
const DARK: [([f32; 3], [f32; 3]); 4] = [
    ([-43.0, -53.0, -57.0], [-77.0, -67.0, -62.0]),
    ([-57.0, -64.0, -101.0], [-110.0, -100.0, -100.0]),
    ([-52.0, -69.0, -95.0], [-155.0, -125.0, -110.0]),
    ([-90.0, -85.0, -80.0], [-80.0, -72.0, -66.0]),
];

/// The skin of a dark face is the skin of the same person's body: the same light and the same hue.
#[test]
fn a_dark_face_has_the_skin_of_its_body() {
    for (mean, neck) in DARK {
        let who = who(mean, neck);
        let body = plain(NECK, neck, NECK);
        assert_eq!(takes(skin_of(who.neck).0, SKIN), 1.0, "{mean:?}: dark");
        let got = face(&who, SKIN, mean, SKIN, CHEEK);
        for k in 0..3 {
            assert!((got[k] - body[k]).abs() < 0.01, "{mean:?}: face {got:?}, body {body:?}");
        }
        assert!(light(got) < 0.45 * light(SKIN), "clearly dark: {got:?}");
    }
}

/// A person whose body is about as light as the picture keeps the face of the game, however far
/// its tone is from the body's.
#[test]
fn a_light_person_keeps_the_games_face() {
    for (mean, neck) in [([8.0, -2.0, -6.0], [12.0, -5.0, -11.0]), ([2.0, -8.0, -30.0], [40.0, 15.0, 0.0]), ([-6.0, 2.0, -11.0], [8.0, 7.0, 5.0])] {
        let who = who(mean, neck);
        for step in [-30.0, 0.0, 20.0] {
            let picture = SKIN.map(|c| c + step);
            let got = face(&who, picture, mean, SKIN, CHEEK);
            for k in 0..3 {
                assert!((got[k] - (picture[k] + mean[k])).abs() < 3.0, "{mean:?} {step}: {got:?}");
            }
        }
        assert_eq!(plain(NECK, neck, NECK), sum(NECK, neck), "nor does the body change");
    }
}

/// From a dark person to a light one no step of the tint moves the face by more than a little: two
/// people who are nearly alike in the game are nearly alike here.
#[test]
fn between_dark_and_light_nothing_jumps() {
    let at = |t: f32| {
        let who = who([-60.0 * t, -60.0 * t, -60.0 * t], [-120.0 * t, -110.0 * t, -100.0 * t]);
        face(&who, SKIN, who.mean, SKIN, CHEEK)
    };
    let mut last = at(0.0);
    for i in 1..=200u8 {
        let now = at(f32::from(i) / 200.0);
        for k in 0..3 {
            assert!((now[k] - last[k]).abs() < 2.5, "{i}: {now:?} after {last:?}");
        }
        last = now;
    }
}

/// A body is never darker than on the way to the darkest brown, keeps the steps of its picture, and
/// is the game's own as soon as it is lighter than that brown.
#[test]
fn a_body_near_black_goes_over_to_a_very_dark_brown() {
    let black = plain(NECK, [-200.0; 3], NECK);
    for k in 0..3 {
        assert!((black[k] - darkest()[k]).abs() < 0.01, "{black:?}");
    }
    let patch = plain(NECK.map(|c| c - 40.0), [-200.0; 3], NECK);
    assert!((0..3).all(|k| patch[k] < black[k] - 5.0 && patch[k] >= 0.0), "a dirty patch stays darker: {patch:?}");
    let picture = [140.0, 90.0, 80.0];
    assert_eq!(plain(picture, [-60.0, -50.0, -45.0], NECK), sum(picture, [-60.0, -50.0, -45.0]));
}

/// Down at the open edge of the neck the head is drawn as the body is.
#[test]
fn the_neck_meets_the_body() {
    for (mean, neck) in DARK {
        for v in [0.93, 0.966, 1.0] {
            assert_eq!(face(&who(mean, neck), NECK, neck, NECK, v), plain(NECK, neck, NECK), "{mean:?} at {v}");
        }
    }
}

/// Light and dark steps of the picture stay light and dark on the darkest face, and in proportion:
/// a highlight no longer stands out as far as on a light skin.
#[test]
fn a_dark_face_keeps_its_shape_without_pale_patches() {
    for (mean, neck) in DARK {
        let who = who(mean, neck);
        let at = |step: f32| face(&who, SKIN.map(|c| c + step), mean, SKIN, CHEEK)[1];
        assert!(at(20.0) > at(0.0) + 5.0 && at(-20.0) < at(0.0) - 5.0, "{mean:?}");
        assert!(at(20.0) - at(0.0) < 0.85 * 20.0, "{mean:?}: less than NVF_FACE_TINT alone leaves of it");
    }
}

/// Faces are less oily than their picture says, and a dark skin throws back a little less light.
#[test]
fn faces_shine_less() {
    let (share, most) = (number("FACE_TONE_OIL"), number("FACE_TONE_OIL_MOST"));
    assert!((0.0..1.0).contains(&share) && (0.0..=share).contains(&most));
    let (from, to) = (number("FACE_TONE_SHINE_DARK"), number("FACE_TONE_SHINE_LIGHT"));
    assert!((0.5..1.0).contains(&number("FACE_TONE_SHINE")) && from < to);
    assert!(light(SKIN) > to && light(darkest()) < 0.5 * (from + to), "a light skin as before, the darkest with the least");
}
