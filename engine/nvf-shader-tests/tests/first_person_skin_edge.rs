//! The edge of the sun's light on the skin of the first-person arms (`SHADE_LIGHT` with
//! `NVF_SKIN_SSS`; nvf-assets nif_material.wesl `apply_shade_light`): the shadow is read as far past
//! the edge as skin's light reaches, as on every other skin, so the light ends softly; and the red
//! border is as wide as light goes under skin. Composed and validated by Naga, and worked out from
//! the numbers in the WESL.

use crate::support;
use support::Compiler;

fn text(path: &str) -> String {
    let path = format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

#[test]
fn an_arms_skin_compiles_with_its_shade_light() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        for skin in [&[][..], &["NVF_SKIN_SSS"][..], &["NVF_SKIN_SSS", "VERTEX_UVS_B", "SKINNED"][..], &["NVF_SKIN_SSS", "VERTEX_UVS_B", "NVF_SKIN_FOLDS", "NVF_SKIN_RELIEF"][..]] {
            for arms in [&[][..], &["SHADE_LIGHT"][..], &["FIRST_PERSON_DEPTH", "SHADE_LIGHT"][..]] {
                let mut defs = [skin, arms].concat();
                if physical {
                    defs.push("NVF_PHYSICAL_PBR");
                }
                let compiled = compiler.compile("nvf_assets/nif_material.wesl", &defs);
                assert!(compiled.module.entry_points.iter().any(|e| e.stage == naga::ShaderStage::Fragment), "physical {physical}, {defs:?}");
            }
        }
    }
}

/// The arms' shadow is read wherever the light's loop reads any other skin's.
#[test]
fn the_shade_light_is_read_as_far_as_any_skins_shadow() {
    let loops = text("vendor/bevy_pbr/src/render/pbr_functions.wesl");
    assert!(loops.contains("@elif(NVF_SKIN_SSS || NVF_HAIR)\n        let nvf_faces = dot(in.world_normal, (*light).direction_to_light) > -0.5;"));
    let nif = text("nvf-assets/src/nif_material.wesl");
    let shade = nif.split_once("fn apply_shade_light(in: PbrInput)").unwrap().1.split("\n}\n").next().unwrap();
    assert!(shade.contains("@if(NVF_SKIN_SSS || NVF_HAIR) let faces = dot(in.world_normal, to_sun) > -0.5;"));
    assert!(shade.contains("@if(!NVF_SKIN_SSS && !NVF_HAIR) let faces = dot(in.N, to_sun) > 0.0;"));
    assert!(shade.contains("if !faces {\n        out.nvf_shade_shadow = 0.0;"));
}

/// sss.wesl's `nvf_skin_lobe`.
fn lobe(u: f32, s: f32) -> f32 {
    let s = s.max(1e-4);
    let z = (u / s).clamp(-20.0, 20.0);
    ((u / (1.0 + (-1.702 * z).exp()) + s * 0.398_942_28 * (-0.5 * z * z).exp()) * (-0.5 * s * s).exp()).max(0.0)
}

/// sss.wesl's `nvf_preintegrated_skin`, red and green.
fn skin(ndotl: f32, k: f32) -> [f32; 2] {
    [[0.36, 0.20, 0.64, 1.95], [0.791, 0.14, 0.209, 0.50]].map(|[w1, s1, w2, s2]| (w1 * lobe(ndotl, s1 * k) + w2 * lobe(ndotl, s2 * k)).clamp(0.0, 1.0))
}

/// The least curvature after `defs` in nif_material.wesl.
fn least(defs: &str) -> f32 {
    let nif = text("nvf-assets/src/nif_material.wesl");
    let start = format!("@if(NVF_SKIN_SSS && !PREPASS_PIPELINE && VERTEX_UVS_B && {defs}) let SKIN_CURVATURE_MIN = ");
    nif.split_once(&start).unwrap_or_else(|| panic!("{start}")).1.split(';').next().unwrap().parse().unwrap()
}

/// Across the edge of the light on skin bent with `radius` mm, in steps of a tenth of one: the
/// width where red stands out over green by three tenths, in mm, and red's largest step.
fn edge(radius: f32, least: f32, ends_at_the_edge: bool) -> (f32, f32) {
    const SKY: f32 = 0.05;
    let k = (1.5 / radius).clamp(least, 0.45);
    let (mut wide, mut step, mut last) = (0.0, 0.0f32, None);
    for i in -900..300 {
        let ndotl = (i as f32 * 0.1 / radius).clamp(-1.5, 1.5).sin();
        let [red, green] = if ends_at_the_edge && ndotl <= 0.0 { [0.0; 2] } else { skin(ndotl, k) };
        if (red + SKY) / (green + SKY) > 1.3 {
            wide += 0.1;
        }
        if let Some(last) = last.replace(red) {
            step = step.max((red - last).abs());
        }
    }
    (wide, step)
}

/// On a finger and on the flat back of a hand the light ends softly, in a red border of a few
/// millimetres. Cut at the edge, red ended in one step of the sky's own strength; at the least
/// curvature a face has, the border on the back of the hand was a centimetre wide.
#[test]
fn the_red_border_is_soft_and_a_few_millimetres_wide() {
    let sss = text("nvforever/src/sss.wesl");
    for line in [
        "let w1 = vec3(0.36, 0.791, 0.649);",
        "let w2 = vec3(0.64, 0.209, 0.351);",
        "let s1 = vec3(0.20, 0.14, 0.08) * k;",
        "let s2 = vec3(1.95, 0.50, 0.24) * k;",
        "return max(vec3(0.0), (u * phi_cdf + s * phi_pdf) * exp(-0.5 * s * s));",
    ] {
        assert!(sss.contains(line), "sss.wesl changed; change this mirror with it: {line}");
    }
    assert!(text("nvf-assets/src/nif_material.wesl").contains("let SKIN_CURVATURE_SCALE = 1.5;"));
    let (arm, face) = (least("SHADE_LIGHT"), least("!SHADE_LIGHT"));
    for radius in [8.0, 12.0, 20.0, 30.0, 50.0, 80.0] {
        let (wide, step) = edge(radius, arm, false);
        assert!((1.0..5.0).contains(&wide) && step < 0.02, "a bend of {radius} mm: {wide} mm wide, red's largest step {step}");
        assert!(edge(radius, face, true).1 > 0.04, "a bend of {radius} mm: cut at the edge it was a line");
    }
    assert!(edge(50.0, face, false).0 > 10.0);
}
