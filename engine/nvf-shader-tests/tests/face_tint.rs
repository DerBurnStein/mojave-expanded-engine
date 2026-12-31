//! The tint of a face by the tone of its skin (`NVF_FACE_TINT`; nvf-assets face_tint.wesl): where
//! it is compiled in, validated by Naga, and what it does to a face by an f32 mirror of the WESL.
//! The mirror reads the constants from the WESL text, and `the_mirror_is_of_this_text` holds it to
//! the rest. The people here are made up.

use crate::support;
use support::{Compiled, Compiler};

const NIF: &str = "nvf_assets/nif_material.wesl";
const DEF: &str = "NVF_FACE_TINT";

fn has(compiled: &Compiled, needle: &str) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(needle)))
}

/// On a face or a body with an offset, under both lightings, with skin's own shading or without;
/// not without the def, and not on a shape without an offset.
#[test]
fn a_shape_with_an_offset_has_the_rule_where_it_is_asked_for() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        for more in [&[][..], &["NVF_SKIN_SSS"][..], &["NVF_SKIN_SSS", "NVF_SKIN_RELIEF", "SKINNED"][..], &["BINDLESS"][..], &["VERTEX_COLORS"][..], &["NVF_SKIN_SSS", "STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"][..]] {
            let mut defs = vec!["FACEGEN_TINT"];
            defs.extend(more);
            let plain = compiler.compile(NIF, &defs);
            assert!(!has(&plain, "face_tint") && has(&plain, "facegen_tint"), "{defs:?}: none without its def");
            defs.push(DEF);
            let ruled = compiler.compile(NIF, &defs);
            assert!(has(&ruled, "face_tint_share") && has(&ruled, "face_tint_skin") && has(&ruled, "facegen_note"), "physical {physical}, {defs:?}");
        }
        assert!(!has(&compiler.compile(NIF, &["NVF_SKIN_SSS", DEF]), "face_tint"), "no offset, no rule");
    }
}

fn wesl() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nvf-assets/src/face_tint.wesl");
    std::fs::read_to_string(path).expect("face_tint.wesl").replace("\r\n", "\n")
}

/// The two mirrored functions' text without comments, blank lines and indentation, as one FNV-1a
/// number.
#[test]
fn the_mirror_is_of_this_text() {
    let source = wesl();
    let code = &source[source.find("fn face_tint_share").expect("the first mirrored function")..];
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        for b in line.bytes().chain(*b"\n") {
            sum = (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, MIRRORED, "face_tint.wesl's functions changed: change the mirror in this file with them, then put this sum ({sum:#x}) in MIRRORED");
}

const MIRRORED: u64 = 0x5873_39d6_392c_d6e7;

fn number(name: &str) -> f32 {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let start = format!("const {name}: f32 = ");
    let line = TEXT.get_or_init(wesl).lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    line.trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn share(v: f32) -> f32 {
    let (from, to) = (number("FACE_TINT_NECK_FROM"), number("FACE_TINT_NECK_TO"));
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// One colour of `face_tint`.
fn tint(picture: f32, offset: f32, skin: f32, mean: f32, hair: f32, v: f32) -> f32 {
    let tone = (skin + mean).max(0.0);
    let lit = tone.max(number("FACE_TINT_LEAST") * skin);
    let bright = (lit / skin.max(1.0)).min(1.0);
    let dark = mix(bright, 1.0, number("FACE_TINT_KEEP"));
    let (drawn, shift) = (picture - skin, offset - mean);
    let rise = (number("FACE_TINT_RISE") * lit).max(1.0);
    let up = rise * (1.0 - (-shift.max(0.0) * bright / rise).exp());
    let ruled = tone + drawn.max(0.0) * bright + drawn.min(0.0) * dark + up + shift.min(0.0) * dark;
    let lowest = (tone + drawn * bright).min(hair.min(number("FACE_TINT_HAIR") * tone));
    mix(picture + offset, ruled.max(lowest), share(v))
}

const FACE: f32 = 0.45;
const SKIN: f32 = 150.0;
/// Black, brown and white hair, stored.
const HAIRS: [f32; 3] = [15.0, 45.0, 130.0];
/// Offsets that make a dark, a middle and a light person of the picture's skin.
const MEANS: [f32; 3] = [-90.0, -40.0, -5.0];

/// The skin takes the person's tone exactly: the rule changes steps, not people.
#[test]
fn the_skin_itself_keeps_the_persons_colour() {
    for mean in [-140.0, -90.0, -40.0, 0.0, 40.0] {
        for hair in HAIRS {
            assert!((tint(SKIN, mean, SKIN, mean, hair, FACE) - (SKIN + mean)).abs() < 1e-3, "{mean}");
        }
    }
}

/// A person as light as the picture, or lighter, has the game's own sum, but that a bright step
/// of the offset is held below a quarter of the tone.
#[test]
fn a_light_face_is_the_games_own() {
    for mean in [0.0, 25.0] {
        for picture in [30.0, 90.0, 150.0, 190.0] {
            for step in [-30.0, -8.0, 0.0] {
                let sum = picture + mean + step;
                assert!((tint(picture, mean + step, SKIN, mean, 0.0, FACE) - sum).abs() < 1e-3, "{picture} {mean} {step}");
            }
            for step in [4.0f32, 30.0, 120.0] {
                let gain = tint(picture, mean + step, SKIN, mean, 0.0, FACE) - (picture + mean);
                assert!(gain > 0.0 && gain < step && gain <= 0.25 * (SKIN + mean), "{picture} {mean} {step}: {gain}");
            }
        }
    }
}

/// The mask: a lid the offset brightens by the same number of steps on everyone. By the plain sum
/// it is a pale band on a dark face; by the rule it is never more than a quarter over the skin.
#[test]
fn no_step_of_the_offset_makes_a_pale_band() {
    let (lid, step) = (135.0, 70.0);
    for mean in MEANS {
        let tone = SKIN + mean;
        let ruled = tint(lid, mean + step, SKIN, mean, 0.0, FACE);
        assert!(ruled <= 1.25 * tone, "{mean}: {ruled} on {tone}");
    }
    assert!(lid + MEANS[0] + step > 1.9 * (SKIN + MEANS[0]), "the plain sum's lid is about twice the dark skin");
}

/// Brows, nostrils and the line of the lips: on a dark face deeper than an even share of the
/// picture's, so that it does not go flat, but not at black; and no darker than the hair, unless an
/// even share is already.
#[test]
fn dark_steps_stay_deep_and_never_go_under_the_hair() {
    for mean in &MEANS[..2] {
        let tone = SKIN + mean;
        for (picture, step) in [(70.0, 0.0), (95.0, -25.0), (60.0, -80.0), (100.0, -120.0)] {
            let even = picture * tone / SKIN;
            for hair in HAIRS {
                let ruled = tint(picture, mean + step, SKIN, *mean, hair, FACE);
                assert!(ruled <= even + 1e-3, "{mean} {picture} {step} {hair}: {ruled} against {even}");
                assert!(ruled > 0.0 && ruled >= even.min(hair).min(0.5 * tone) - 1e-3, "{mean} {picture} {step} {hair}: {ruled}");
            }
            // The hair's floor aside.
            let black = tint(picture, mean + step, SKIN, *mean, 0.0, FACE);
            assert!(black < 0.9 * even, "{mean} {picture} {step}: {black} against {even}, deeper than an even share");
        }
    }
    const { assert!(100.0 + MEANS[0] - 120.0 < 0.0, "the plain sum's brow is held at black") };
}

/// The darkest tints, down to those that are under black: what is lighter in the picture or the
/// offset stays lighter by at least a third of its step, or the face would lose its shape.
#[test]
fn the_darkest_skins_keep_shape_and_highlights() {
    for mean in [-100.0, -120.0, -140.0, -150.0, -200.0] {
        let skin = tint(SKIN, mean, SKIN, mean, 0.0, FACE);
        assert_eq!(skin, (SKIN + mean).max(0.0), "{mean}: the skin's own colour, never under black");
        let mut last = skin;
        for highlight in [160.0, 175.0, 190.0, 220.0] {
            let now = tint(highlight, mean, SKIN, mean, 0.0, FACE);
            assert!(now > last && now - skin >= 0.33 * (highlight - SKIN), "{mean} {highlight}: {now} on {skin}");
            last = now;
        }
        assert!(tint(SKIN, mean + 40.0, SKIN, mean, 0.0, FACE) - skin > 5.0, "{mean}: a bright step of the offset shows as well");
    }
}

/// Where the body begins, face and body differ exactly as they did: below 0.93 down the picture
/// the plain sum is untouched, for every tone, and the rule fades towards it without a jump.
#[test]
fn the_neck_meets_the_body_as_before() {
    for mean in MEANS {
        for picture in [40.0, 100.0, 150.0, 200.0] {
            for step in [-60.0, 0.0, 60.0] {
                for v in [0.93, 0.95, 0.966, 1.0] {
                    assert_eq!(tint(picture, mean + step, SKIN, mean, 30.0, v), picture + mean + step, "{mean} {picture} {step} at {v}");
                }
            }
        }
    }
    let mut last = share(0.0);
    assert_eq!(last, 1.0);
    for i in 1..=512u16 {
        let now = share(f32::from(i) / 512.0);
        assert!(now <= last && last - now < 0.02, "a step of {} at {i}", last - now);
        last = now;
    }
    assert_eq!(share(0.77), 1.0, "the whole face, down to the chin");
}
