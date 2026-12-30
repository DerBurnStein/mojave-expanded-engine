//! The catchlight of an eye (`NVF_EYE_GLINT`; nvforever sss.wesl `nvf_eye_glint`): where it is
//! compiled in, validated by Naga, and its numbers by a line-by-line f32 mirror of the WESL
//! (pinned to the WESL text by `the_mirror_copies_the_wesl_lines`).

use crate::support;
use glam::{vec3, Vec2, Vec3};
use support::{Compiled, Compiler};

const EYE: [&str; 3] = ["NVF_EYE", "STANDARD_MATERIAL_CLEARCOAT", "NVF_PHYSICAL_PBR"];

fn has_glint(compiled: &Compiled) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains("nvf_eye_glint")))
}

/// Under Physical lighting with the sky's light, with and without the bounce light, the
/// occlusion and the reflection pairing; without its def the eye has none.
#[test]
fn an_eye_under_physical_lighting_has_a_catchlight() {
    for pairing in [false, true] {
        let mut compiler = Compiler::for_run(true, true, false, pairing);
        for more in [&[][..], &["NVF_AMBIENT_OCCLUSION"][..], &["NVF_RTGI_VOLUME"][..], &["NVF_AMBIENT_OCCLUSION", "NVF_RTGI_VOLUME"][..], &["FACEGEN_TINT", "NVF_PBR_REFLECT"][..]] {
            for sky in [false, true] {
                let mut defs = EYE.to_vec();
                defs.extend(more);
                if sky {
                    defs.push("ENVIRONMENT_MAP");
                }
                assert!(!has_glint(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "{defs:?}: none without its def");
                defs.push("NVF_EYE_GLINT");
                assert_eq!(has_glint(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), sky, "pairing {pairing}, {defs:?}");
            }
        }
    }
}

/// The display-value sum has none, whatever the def.
#[test]
fn the_display_sum_has_no_catchlight() {
    let mut compiler = Compiler::with_sss(false);
    let defs = ["NVF_EYE", "STANDARD_MATERIAL_CLEARCOAT", "ENVIRONMENT_MAP", "NVF_PBR_REFLECT", "NVF_EYE_GLINT"];
    assert!(!has_glint(&compiler.compile("nvf_assets/nif_material.wesl", &defs)));
}

// The mirror, in f32: each function copies the WESL lines of `MIRRORED`, one Rust line per WESL
// line. The constants are read from the WESL.

struct Glint {
    up: f32,
    side: f32,
    half: Vec2,
    soft: f32,
    share: f32,
    f0: f32,
    ball: f32,
}

fn wesl() -> String {
    let path = format!("{}/../nvforever/src/sss.wesl", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

impl Glint {
    fn read() -> Self {
        let source = wesl();
        let number = |name: &str| -> f32 {
            let start = format!("const {name}: f32 = ");
            let line = source.lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
            line.trim_end().trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let pair = source.lines().find_map(|l| l.strip_prefix("const NVF_GLINT_HALF: vec2<f32> = vec2(")).expect("NVF_GLINT_HALF");
        let (x, y) = pair.trim_end().trim_end_matches(");").split_once(", ").expect("two half-widths");
        Self {
            up: number("NVF_GLINT_UP"),
            side: number("NVF_GLINT_SIDE"),
            half: Vec2::new(x.parse().unwrap(), y.parse().unwrap()),
            soft: number("NVF_GLINT_SOFT"),
            share: number("NVF_GLINT_SHARE"),
            f0: number("NVF_GLINT_F0"),
            ball: number("NVF_GLINT_BALL"),
        }
    }

    fn towards(&self, v: Vec3) -> Vec3 {
        let side = safe_normalize(vec3(0.0, 1.0, 0.0).cross(v), vec3(1.0, 0.0, 0.0));
        (v + self.side * side + self.up * v.cross(side)).normalize()
    }

    fn at(&self, n: Vec3, v: Vec3, towards: Vec3, pixel: f32) -> f32 {
        let mirrored = reflect(-v, safe_normalize(n, v));
        let ahead = mirrored.dot(towards);
        if ahead <= 0.2 {
            return 0.0;
        }
        let across = safe_normalize(vec3(0.0, 1.0, 0.0).cross(towards), vec3(1.0, 0.0, 0.0));
        let upward = towards.cross(across);
        let wide = self.soft.max(2.0 * pixel / self.ball);
        let seen = cover(mirrored.dot(across) / ahead, self.half.x, wide) * cover(mirrored.dot(upward) / ahead, self.half.y, wide);
        seen * self.f0 * self.share * std::f32::consts::PI / (4.0 * self.half.x * self.half.y)
    }
}

fn reflect(e1: Vec3, e2: Vec3) -> Vec3 {
    e1 - 2.0 * e2.dot(e1) * e2
}

fn safe_normalize(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.length() > 1e-6 { v.normalize() } else { fallback }
}

fn cover(x: f32, reach: f32, wide: f32) -> f32 {
    ((x + 0.5 * wide).min(reach) - (x - 0.5 * wide).max(-reach)).max(0.0) / wide
}

/// The WESL the mirror copies: each function's first line and its body's lines.
const MIRRORED: [(&str, &[&str]); 3] = [
    (
        "fn nvf_eye_glint_towards(V: vec3<f32>) -> vec3<f32> {",
        &[
            "let side = nvf_sss_safe_normalize(cross(vec3(0.0, 1.0, 0.0), V), vec3(1.0, 0.0, 0.0));",
            "return normalize(V + NVF_GLINT_SIDE * side + NVF_GLINT_UP * cross(V, side));",
        ],
    ),
    (
        "fn nvf_eye_glint_cover(x: f32, reach: f32, wide: f32) -> f32 {",
        &["return max(min(x + 0.5 * wide, reach) - max(x - 0.5 * wide, -reach), 0.0) / wide;"],
    ),
    (
        "fn nvf_eye_glint(N: vec3<f32>, V: vec3<f32>, towards: vec3<f32>, pixel: f32) -> f32 {",
        &[
            "let mirrored = reflect(-V, nvf_sss_safe_normalize(N, V));",
            "let ahead = dot(mirrored, towards);",
            "if ahead <= 0.2 {",
            "return 0.0;",
            "}",
            "let across = nvf_sss_safe_normalize(cross(vec3(0.0, 1.0, 0.0), towards), vec3(1.0, 0.0, 0.0));",
            "let upward = cross(towards, across);",
            "let wide = max(NVF_GLINT_SOFT, 2.0 * pixel / NVF_GLINT_BALL);",
            "let seen = nvf_eye_glint_cover(dot(mirrored, across) / ahead, NVF_GLINT_HALF.x, wide) * nvf_eye_glint_cover(dot(mirrored, upward) / ahead, NVF_GLINT_HALF.y, wide);",
            "return seen * NVF_GLINT_F0 * NVF_GLINT_SHARE * PI / (4.0 * NVF_GLINT_HALF.x * NVF_GLINT_HALF.y);",
        ],
    ),
];

#[test]
fn the_mirror_copies_the_wesl_lines() {
    let source = wesl();
    let lines: Vec<&str> = source.lines().collect();
    for (signature, body) in MIRRORED {
        let start = lines.iter().position(|l| *l == signature).unwrap_or_else(|| panic!("sss.wesl: {signature}"));
        let found: Vec<&str> = lines[start + 1..].iter().take_while(|l| **l != "}").map(|l| l.trim()).collect();
        assert_eq!(found, body, "sss.wesl `{signature}` changed; change the Rust mirror in this file with it");
    }
}

/// The front of an eyeball seen from `v`, in pixels `pixel` game units wide: for each pixel of the
/// picture (right and up from the ball's middle, in radii) the catchlight there.
fn picture(glint: &Glint, v: Vec3, pixel: f32) -> Vec<(f32, f32, f32)> {
    let right = vec3(0.0, 1.0, 0.0).cross(v).normalize();
    let up = v.cross(right);
    let (towards, step) = (glint.towards(v), pixel / glint.ball);
    let count = (1.0 / step).ceil() as i32;
    let mut out = Vec::new();
    // The ball's middle a little off the middle of a pixel, as it happens to be in play.
    for j in -count..=count {
        for i in -count..=count {
            let (x, y) = ((i as f32 + 0.3) * step, (j as f32 - 0.2) * step);
            let rest = 1.0 - x * x - y * y;
            if rest > 0.0 {
                out.push((x, y, glint.at(right * x + up * y + v * rest.sqrt(), v, towards, pixel)));
            }
        }
    }
    out
}

/// The views the tests take: level, from below, from above, from the side.
fn views() -> [Vec3; 4] {
    [vec3(0.0, 0.0, 1.0), vec3(0.0, -0.35, 1.0), vec3(0.3, 0.5, 1.0), vec3(-1.0, 0.1, 0.2)].map(Vec3::normalize)
}

/// On a person who looks at the viewer it lies in the upper half of the iris (a disc of about
/// half the ball's radius), to the viewer's right, and is a small part of it.
#[test]
fn it_is_a_small_spot_in_the_upper_half_of_the_iris() {
    let glint = Glint::read();
    for v in views() {
        let picture = picture(&glint, v, 0.01);
        let peak = picture.iter().map(|p| p.2).fold(0.0, f32::max);
        let bright: Vec<_> = picture.iter().filter(|p| p.2 > 0.5 * peak).collect();
        assert!(bright.iter().all(|(x, y, _)| *y > 0.0 && *x > -0.02 && x.hypot(*y) < 0.45), "{v}: outside the upper iris");
        let iris = picture.iter().filter(|(x, y, _)| x.hypot(*y) < 0.5).count();
        let part = bright.len() as f32 / iris as f32;
        assert!((0.01..0.08).contains(&part), "{v}: {part} of the iris");
    }
}

/// It takes no more than its share of the light and stays far below the light itself: brighter
/// than a dark iris in the same light (which gives back some hundredths), fainter than a white wall.
#[test]
fn it_is_brighter_than_an_iris_and_fainter_than_the_light() {
    let glint = Glint::read();
    let peak = picture(&glint, Vec3::Z, 0.01).iter().map(|p| p.2).fold(0.0, f32::max);
    assert!((0.10..0.30).contains(&peak), "{peak}");
    // The opening seen as a flat square of that brightness holds the share of the light.
    let held = peak / glint.f0 * 4.0 * glint.half.x * glint.half.y / std::f32::consts::PI;
    assert!((held - glint.share).abs() < 0.02 * glint.share, "{held} for a share of {}", glint.share);
}

/// A far person's eye sends as much of it as a near one's: it fades into its pixels and neither
/// grows, vanishes nor flickers as the eye moves across them.
#[test]
fn it_fades_evenly_with_the_distance() {
    let glint = Glint::read();
    let sum = |pixel: f32| picture(&glint, Vec3::Z, pixel).iter().map(|p| p.2 * pixel * pixel).sum::<f32>();
    let near = sum(0.01);
    for pixel in [0.02, 0.05, 0.1, 0.2] {
        let far = sum(pixel);
        assert!((far / near - 1.0).abs() < 0.25, "a pixel of {pixel} units: {far} against {near}");
    }
    let peak = |pixel: f32| picture(&glint, Vec3::Z, pixel).iter().map(|p| p.2).fold(0.0, f32::max);
    assert!(peak(0.4) < 0.5 * peak(0.01), "a pixel half as wide as the ball holds little of it");
}

/// Seen from straight above or below there is a direction all the same.
#[test]
fn it_is_finite_from_everywhere() {
    let glint = Glint::read();
    for v in [Vec3::Y, Vec3::NEG_Y, Vec3::X, vec3(1e-9, 1.0, 0.0)] {
        let towards = glint.towards(v);
        assert!((towards.length() - 1.0).abs() < 1e-5, "{v}: {towards}");
        for n in [v, towards, Vec3::ZERO, -v] {
            let g = glint.at(n, v, towards, 0.05);
            assert!(g.is_finite() && g >= 0.0, "{v}, {n}: {g}");
        }
    }
}
