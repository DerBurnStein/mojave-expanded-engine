//! Materials that let light in or through (`NVF_SOFT_MATERIAL`; nvforever soft_materials.wesl):
//! where they are compiled in, validated by Naga, and their numbers by a line-by-line f32 mirror
//! of the WESL (pinned to its text by `the_mirror_copies_the_wesl_lines`): light from behind is
//! more than none and never more than what falls in, and full shade stays dark.

use crate::support;
use glam::{vec3, Vec3};
use std::f32::consts::PI;
use support::{Compiled, Compiler};

const DEF: &str = "NVF_SOFT_MATERIAL";
const NIF: &str = "nvf_assets/nif_material.wesl";
const TREE: &str = "nvforever/tree.wesl";

fn has(compiled: &Compiled, needle: &str) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(needle)))
}

/// Under Physical lighting, with and without skin's scattering, the lamps' traced shadows, the
/// sky's light, the occlusion and the bounce light: a soft shape has its light through, and the
/// same shape without the def has none of it.
#[test]
fn a_soft_shape_lets_light_through_under_physical_lighting() {
    for (sss, traced, pairing) in [(false, false, false), (true, false, false), (true, true, false), (true, false, true)] {
        let mut compiler = Compiler::for_run(true, sss, traced, pairing);
        for more in [
            &[][..],
            &["NVF_AMBIENT_OCCLUSION"][..],
            &["NVF_RTGI_VOLUME"][..],
            &["NVF_AMBIENT_OCCLUSION", "NVF_RTGI_VOLUME", "NVF_SUN_VISIBILITY"][..],
            &["NO_ARRAY_TEXTURES_SUPPORT"][..],
            &["SHADE_LIGHT"][..],
            &["FIRST_PERSON_DEPTH"][..],
        ] {
            for sky in [false, true] {
                let mut defs = vec!["NVF_PHYSICAL_PBR"];
                defs.extend(more);
                if sky {
                    defs.push("ENVIRONMENT_MAP");
                }
                assert!(!has(&compiler.compile(NIF, &defs), "nvf_soft_"), "{defs:?}: none without its def");
                defs.push(DEF);
                let compiled = compiler.compile(NIF, &defs);
                for part in ["nvf_soft_prepare", "nvf_soft_lamp", "nvf_soft_directional"] {
                    assert!(has(&compiled, part), "{defs:?}: {part}");
                }
                assert_eq!(has(&compiled, "nvf_soft_indirect"), sky, "{defs:?}: the sky's light through");
            }
        }
    }
}

/// The leaf cards of the engine's own trees, whose crown shades itself, and the distant ones.
#[test]
fn leaves_let_light_through() {
    let mut compiler = Compiler::for_run(true, true, false, false);
    for kind in [&["TREE_LEAVES", "NVF_CROWN_SHADOW"][..], &["TREE_BILLBOARD"][..]] {
        for more in [&[][..], &["ENVIRONMENT_MAP"][..], &["ENVIRONMENT_MAP", "NVF_AMBIENT_OCCLUSION"][..]] {
            let mut defs = vec!["NVF_CANOPY", "NVF_PHYSICAL_PBR"];
            defs.extend(kind);
            defs.extend(more);
            assert!(!has(&compiler.compile(TREE, &defs), "nvf_soft_"), "{defs:?}: none without its def");
            defs.push(DEF);
            assert!(has(&compiler.compile(TREE, &defs), "nvf_soft_directional"), "{defs:?}");
        }
    }
}

/// The display-value sum has none, whatever the def: it makes no difference to the shader's text.
#[test]
fn the_display_sum_has_no_soft_materials() {
    let mut compiler = Compiler::with_sss(false);
    let defs = ["ENVIRONMENT_MAP", "NVF_AMBIENT_OCCLUSION"];
    let without = compiler.compile(NIF, &defs).wgsl.clone();
    let with = compiler.compile(NIF, &[&defs[..], &[DEF]].concat()).wgsl.clone();
    assert_same(&with, &without, "the def changed the display-value sum's shader");
}

/// Without the def the light loop is, to the letter, the one without the hook's lines.
#[test]
fn off_is_the_shader_without_the_hook() {
    let path = format!("{}/../vendor/bevy_pbr/src/render/pbr_functions.wesl", env!("CARGO_MANIFEST_DIR"));
    let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n");
    let bare = without_hook(&source);
    assert!(!bare.contains("nvf_soft") && !bare.contains("NVF_SOFT"), "every line of the hook is under its def");
    for sss in [false, true] {
        for defs in [&["NVF_PHYSICAL_PBR"][..], &["NVF_PHYSICAL_PBR", "ENVIRONMENT_MAP", "NVF_AMBIENT_OCCLUSION", "NVF_RTGI_VOLUME"][..]] {
            let with = Compiler::for_run(true, sss, false, false).compile(NIF, defs).wgsl.clone();
            let without = Compiler::for_run_and_source(true, sss, "bevy_pbr/render/pbr_functions.wesl", &bare).compile(NIF, defs).wgsl.clone();
            assert_same(&with, &without, &format!("{defs:?}: the hook changes a shader without its def"));
        }
    }
}

/// Two shaders have the same items, each to the letter; else what only one of them has is told.
/// The WESL compiler links the items in another order from one composition to the next
/// (camera_relative_derivatives.rs `items`), so their order is left out.
fn assert_same(a: &str, b: &str, what: &str) {
    let (a, b) = (items(a), items(b));
    if a == b {
        return;
    }
    let only = |x: &[String], y: &[String]| x.iter().filter(|i| !y.contains(i)).take(3).cloned().collect::<Vec<_>>().join("\n");
    panic!("{what}: {} and {} items\nonly in the first:\n{}\nonly in the second:\n{}", a.len(), b.len(), only(&a, &b), only(&b, &a));
}

/// The top-level items of a composed shader, each whole, in sorted order.
fn items(wgsl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut item, mut depth) = (String::new(), 0i32);
    for line in wgsl.lines().filter(|l| !l.trim().is_empty()) {
        item.push_str(line);
        item.push('\n');
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if depth == 0 && line.trim_end().ends_with([';', '}']) {
            out.push(std::mem::take(&mut item));
        }
    }
    assert!(item.is_empty() && depth == 0, "the text ends inside an item: {item}");
    out.sort();
    out
}

/// `source` without the items under the hook's def: an `@if` with it on a line of its own takes
/// the statement or the block after it, one with more on its line that line.
fn without_hook(source: &str) -> String {
    let mut out = String::new();
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        if !(line.trim_start().starts_with("@if(") && line.contains(DEF)) {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut depth = line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if line.trim_end().ends_with(';') && depth == 0 {
            continue;
        }
        let mut whole = String::new();
        // Up to the end of the block, or of the statement where it has none.
        for line in lines.by_ref() {
            whole.push_str(line);
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            let end = line.trim_end();
            if depth == 0 && (end.ends_with(';') || end.ends_with('}')) {
                break;
            }
        }
        assert!(whole.contains("nvf_soft"), "took something else: {whole}");
    }
    out
}

// The mirror, in f32: each function copies the WESL lines of `MIRRORED`. The constants are read
// from the WESL.

const COLOURS: [[f32; 3]; 5] = [[0.02, 0.02, 0.02], [0.2, 0.3, 0.1], [0.5, 0.4, 0.3], [0.8, 0.8, 0.75], [1.0, 1.0, 1.0]];

fn wesl(file: &str) -> String {
    let path = format!("{}/../nvforever/src/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn number(name: &str) -> f32 {
    let source = wesl("soft_materials.wesl");
    let start = format!("const {name}: f32 = ");
    let line = source.lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{name}"));
    line.trim_end().trim_end_matches(';').parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn map(f: impl Fn(usize) -> f32) -> Vec3 {
    vec3(f(0), f(1), f(2))
}

fn through(base: Vec3, clean_t: Vec3, clean_r: f32, power: f32) -> Vec3 {
    let clean = (base / clean_r.max(0.01)).clamp(Vec3::ZERO, Vec3::ONE);
    (clean_t * map(|k| clean[k].powf(power))).min((Vec3::ONE - base).max(Vec3::ZERO))
}

fn slab(depth_mm: f32, length_mm: Vec3, base: Vec3) -> Vec3 {
    let x = map(|k| (-depth_mm / length_mm[k].max(0.01)).exp());
    let r2 = base * base;
    let t = (Vec3::ONE - r2) * x / (Vec3::ONE - r2 * x * x).max(Vec3::splat(1e-4));
    t.min((Vec3::ONE - base).max(Vec3::ZERO)) * map(|k| base[k].max(0.0).sqrt())
}

fn lobe(v: Vec3, l: Vec3, forward: f32) -> f32 {
    let c = v.dot(-l).clamp(0.0, 1.0);
    1.0 + (3.0 * c * c * c * c - 1.0) * forward
}

fn leaf_cloud(v: Vec3, l: Vec3) -> f32 {
    let c = v.dot(-l).clamp(-1.0, 1.0);
    ((2.0 / (3.0 * PI)) * ((1.0 - c * c).sqrt() + (PI - c.acos()) * c)).max(0.0)
}

fn skin_lobe(u: Vec3, sigma: Vec3) -> Vec3 {
    let s = sigma.max(Vec3::splat(1e-4));
    let z = (u / s).clamp(Vec3::splat(-20.0), Vec3::splat(20.0));
    let phi_cdf = map(|k| 1.0 / (1.0 + (-1.702 * z[k]).exp()));
    let phi_pdf = map(|k| 0.398_942_28 * (-0.5 * z[k] * z[k]).exp());
    ((u * phi_cdf + s * phi_pdf) * map(|k| (-0.5 * s[k] * s[k]).exp())).max(Vec3::ZERO)
}

fn wrap(u: Vec3, sigma: Vec3) -> Vec3 {
    skin_lobe(u, sigma) * map(|k| (0.5 * sigma[k] * sigma[k]).exp()) / (Vec3::ONE + sigma * sigma)
}

/// A body of a radius and diffusion lengths, mm.
struct Body {
    base: Vec3,
    length_mm: Vec3,
    radius_mm: f32,
    sigma: Vec3,
}

impl Body {
    fn new(base: Vec3, length_mm: Vec3, radius_mm: f32) -> Self {
        Self { base, length_mm, radius_mm, sigma: (length_mm / radius_mm).min(Vec3::splat(number("NVF_SOFT_SIGMA_MAX"))) }
    }

    fn adds(&self, n: Vec3, ng: Vec3, l: Vec3, lit: f32, behind: f32, depth_mm: f32) -> Vec3 {
        let ndl = n.dot(l);
        let bump = number("NVF_SOFT_BUMP_MM");
        let even = self.length_mm * self.length_mm / (self.length_mm * self.length_mm + Vec3::splat(bump * bump));
        let wrap = wrap(Vec3::splat(ndl) + (Vec3::splat(ng.dot(l)) - Vec3::splat(ndl)) * even, self.sigma);
        if ndl > 0.0 {
            return self.base * (wrap - Vec3::splat(ndl)) * lit;
        }
        (self.base * wrap).max(slab(depth_mm, self.length_mm, self.base) * -ndl) * behind
    }

    fn chord_mm(&self, n: Vec3, l: Vec3) -> f32 {
        2.0 * self.radius_mm * (-n.dot(l)).clamp(0.0, 1.0)
    }
}

fn crown_left(middle: Vec3, radius: f32, p: Vec3, l: Vec3) -> f32 {
    let from_middle = p - middle;
    let b = from_middle.dot(l);
    let disc = b * b - (from_middle.dot(from_middle) - radius * radius);
    if disc <= 0.0 {
        return 1.0;
    }
    let way = (disc.sqrt() - b).max(0.0);
    (-number("NVF_SOFT_CROWN") * way / (2.0 * radius)).exp()
}

/// The WESL the mirror copies: each function's first line and its body's lines.
const MIRRORED: [(&str, &[&str]); 9] = [
    (
        "fn nvf_soft_through(base: vec3<f32>, clean_t: vec3<f32>, clean_r: f32, power: f32) -> vec3<f32> {",
        &[
            "let clean = clamp(base / max(clean_r, 0.01), vec3(0.0), vec3(1.0));",
            "return min(clean_t * pow(clean, vec3(power)), max(vec3(1.0) - base, vec3(0.0)));",
        ],
    ),
    (
        "fn nvf_soft_slab(depth_mm: f32, length_mm: vec3<f32>, base: vec3<f32>) -> vec3<f32> {",
        &[
            "let x = exp(-vec3(depth_mm) / max(length_mm, vec3(0.01)));",
            "let r2 = base * base;",
            "let t = (vec3(1.0) - r2) * x / max(vec3(1.0) - r2 * x * x, vec3(1e-4));",
            "return min(t, max(vec3(1.0) - base, vec3(0.0))) * sqrt(max(base, vec3(0.0)));",
        ],
    ),
    (
        "fn nvf_soft_lobe(v: vec3<f32>, l: vec3<f32>, forward: f32) -> f32 {",
        &[
            "let c = saturate(dot(v, -l));",
            "return mix(1.0, 3.0 * c * c * c * c, forward);",
        ],
    ),
    (
        "fn nvf_soft_leaf_cloud(v: vec3<f32>, l: vec3<f32>) -> f32 {",
        &[
            "let c = clamp(dot(v, -l), -1.0, 1.0);",
            "return max((2.0 / (3.0 * PI)) * (sqrt(1.0 - c * c) + (PI - acos(c)) * c), 0.0);",
        ],
    ),
    (
        "fn nvf_soft_most(c: vec3<f32>) -> f32 {",
        &[
            "return max(c.r, max(c.g, c.b));",
        ],
    ),
    (
        "fn nvf_soft_wrap(u: vec3<f32>, sigma: vec3<f32>) -> vec3<f32> {",
        &[
            "return nvf_skin_lobe(u, sigma) * exp(0.5 * sigma * sigma) / (vec3(1.0) + sigma * sigma);",
        ],
    ),
    (
        "fn nvf_soft_body(s: ptr<function, NvfSoft>, l: vec3<f32>, lit: f32, behind: f32, depth_mm: f32) -> vec3<f32> {",
        &[
            "let ndl = dot((*s).n, l);",
            "let even = (*s).length_mm * (*s).length_mm / ((*s).length_mm * (*s).length_mm + vec3(NVF_SOFT_BUMP_MM * NVF_SOFT_BUMP_MM));",
            "let wrap = nvf_soft_wrap(mix(vec3(ndl), vec3(dot((*s).ng, l)), even), (*s).sigma);",
            "if ndl > 0.0 {",
            "return (*s).base * (wrap - vec3(ndl)) * lit;",
            "}",
            "return max((*s).base * wrap, nvf_soft_slab(depth_mm, (*s).length_mm, (*s).base) * -ndl) * behind;",
        ],
    ),
    (
        "fn nvf_soft_chord_mm(s: ptr<function, NvfSoft>, l: vec3<f32>) -> f32 {",
        &[
            "return 2.0 * (*s).radius_mm * saturate(-dot((*s).n, l));",
        ],
    ),
    (
        "fn nvf_soft_crown_left(crown: vec4<f32>, p: vec3<f32>, l: vec3<f32>) -> f32 {",
        &[
            "let from_middle = p - crown.xyz;",
            "let b = dot(from_middle, l);",
            "let disc = b * b - (dot(from_middle, from_middle) - crown.w * crown.w);",
            "if disc <= 0.0 {",
            "return 1.0;",
            "}",
            "let way = max(sqrt(disc) - b, 0.0);",
            "return exp(-NVF_SOFT_CROWN * way / (2.0 * crown.w));",
        ],
    ),
];

/// The skin's own function the wrap is made of (sss.wesl).
const SKIN: (&str, &[&str]) = (
    "fn nvf_skin_lobe(u: vec3<f32>, sigma: vec3<f32>) -> vec3<f32> {",
    &[
        "let s = max(sigma, vec3(1e-4));",
        "let z = clamp(u / s, vec3(-20.0), vec3(20.0));",
        "let phi_cdf = vec3(1.0) / (vec3(1.0) + exp(-1.702 * z));",
        "let phi_pdf = 0.39894228 * exp(-0.5 * z * z);",
        "return max(vec3(0.0), (u * phi_cdf + s * phi_pdf) * exp(-0.5 * s * s));",
    ],
);

#[test]
fn the_mirror_copies_the_wesl_lines() {
    for (file, (signature, body)) in MIRRORED.iter().map(|m| ("soft_materials.wesl", *m)).chain([("sss.wesl", SKIN)]) {
        let source = wesl(file);
        let lines: Vec<&str> = source.lines().collect();
        let start = lines.iter().position(|l| *l == signature).unwrap_or_else(|| panic!("{file}: {signature}"));
        let found: Vec<&str> = lines[start + 1..].iter().take_while(|l| **l != "}").map(|l| l.trim()).collect();
        assert_eq!(found, body, "{file} `{signature}` changed; change the Rust mirror in this file with it");
    }
}

/// Unit vectors spread evenly over the whole ball.
fn every_way(count: usize) -> impl Iterator<Item = Vec3> {
    (0..count).map(move |i| {
        let z = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        let turn = i as f32 * 2.399_963_2;
        let r = (1.0 - z * z).sqrt();
        vec3(r * turn.cos(), r * turn.sin(), z)
    })
}

/// A sheet with the light behind it gives some, and what it lets through and sends back is never
/// more than what falls in, over all ways out and for every colour of its picture.
#[test]
fn a_sheet_gives_light_from_behind_and_never_more_than_falls_in() {
    let (cloth, back) = (vec3(0.30, 0.29, 0.26), 0.67);
    for base in COLOURS.map(Vec3::from_array) {
        let t = through(base, cloth, back, 1.7);
        assert!(t.min_element() > 0.0 || base.max_element() >= 1.0, "{base}: {t}");
        assert!((base + t).max_element() <= 1.0 + 1e-6, "{base}: {t}");
    }
    assert!((through(Vec3::splat(back), cloth, back, 1.7) - cloth).abs().max_element() < 1e-6, "a clean piece as measured");
    for forward in [0.0, 0.25, 1.0] {
        for tilt in [0.0f32, 0.6, 1.2, 1.5] {
            let l = -vec3(tilt.sin(), 0.0, tilt.cos());
            // Out on the far side of the light: the mean over the ways of cosine and lobe.
            let count = 20000;
            let out: f32 = every_way(count).filter(|v| v.z > 0.0).map(|v| lobe(v, l, forward) * v.z).sum::<f32>() * 4.0 * PI / count as f32 / PI;
            assert!(out <= 1.0 + 2e-3, "forward {forward}, tilt {tilt}: {out}");
            // The part that keeps its way leaves a sheet the less the flatter it comes: at least
            // the 3/16 of a ray along the sheet (the lobe 3 c^4 over the half of it that is out).
            assert!(out >= 1.0 - forward + forward * 3.0 / 16.0 - 2e-3, "forward {forward}, tilt {tilt}: {out}");
        }
    }
}

/// Leaves that lie every way, counted one by one, give what the formula gives; against the light
/// the most, with it none.
#[test]
fn leaves_glow_against_the_light_and_not_with_it() {
    let v = Vec3::Z;
    for angle in [0.0f32, 0.7, 1.5, 2.3, PI] {
        let goes = vec3(angle.sin(), 0.0, angle.cos());
        let (mut got, mut seen) = (0.0, 0.0);
        for n in every_way(40000) {
            seen += n.dot(v).abs();
            if n.dot(v) * n.dot(goes) > 0.0 {
                got += n.dot(v).abs() * n.dot(goes).abs();
            }
        }
        let formula = leaf_cloud(v, -goes);
        assert!((got / seen - formula).abs() < 5e-3, "{angle}: {} and {formula}", got / seen);
    }
    assert!((leaf_cloud(v, -v) - 2.0 / 3.0).abs() < 1e-6 && leaf_cloud(v, v).abs() < 1e-6);
    // Through a crown the far side gets less than the near one, and beside it all.
    let (near, far) = (crown_left(Vec3::ZERO, 50.0, vec3(0.0, 0.0, 49.0), v), crown_left(Vec3::ZERO, 50.0, vec3(0.0, 0.0, -49.0), v));
    assert!(near > 0.98 && far < 0.5 && far > 0.2, "{near}, {far}");
    assert_eq!(crown_left(Vec3::ZERO, 50.0, vec3(80.0, 0.0, 0.0), v), 1.0);
}

/// A ball of each material in the sun: with its scattering it sends out no more than falls on it,
/// the turn to the shade gets light, red farther than blue, and full shade none.
#[test]
fn a_ball_never_sends_out_more_than_falls_on_it() {
    let lengths = [vec3(8.51, 5.57, 3.95), vec3(6.96, 6.40, 1.90), vec3(14.27, 7.23, 2.04), vec3(11.61, 3.88, 1.75), vec3(4.82, 1.69, 1.09), vec3(10.90, 6.58, 2.51)];
    let l = Vec3::Z;
    for base in COLOURS.map(Vec3::from_array) {
        for length in lengths {
            for radius in [5.0, 10.0, 25.0, 60.0] {
                let ball = Body::new(base, length, radius);
                let steps = 800;
                let mut out = Vec3::ZERO;
                for i in 0..steps {
                    let z = -1.0 + 2.0 * (i as f32 + 0.5) / steps as f32;
                    let n = vec3((1.0 - z * z).sqrt(), 0.0, z);
                    let all = base * z.max(0.0) + ball.adds(n, n, l, 1.0, 1.0, ball.chord_mm(n, l));
                    assert!(all.min_element() >= 0.0, "{length} {radius} at {z}: {all}");
                    out += all * 4.0 / steps as f32;
                    assert_eq!(ball.adds(n, n, l, 0.0, 0.0, ball.chord_mm(n, l)).abs(), Vec3::ZERO, "full shade");
                }
                assert!(out.max_element() <= 1.012, "{base} {length} {radius}: {out}");
            }
        }
    }
    let shade = Body::new(Vec3::splat(0.6), lengths[3], 30.0);
    let n = vec3(0.995, 0.0, -0.1).normalize();
    let dark = shade.adds(n, n, l, 1.0, 1.0, shade.chord_mm(n, l));
    assert!(dark.x > dark.y && dark.y > dark.z && dark.z > 0.0, "{dark}");
}
