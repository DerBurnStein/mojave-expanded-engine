//! Light through the thin parts of a body (`NVF_SKIN_THROUGH`; nvforever sss.wesl
//! `nvf_skin_through`, nvf-assets skin_thickness.rs): where it is compiled in, validated by Naga,
//! and its numbers, read from the WESL.

use crate::support;
use support::{Compiled, Compiler};

fn has_fn(compiled: &Compiled, name: &str) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(name)))
}

/// On skin with its def, in both lightings, under the screen blur, the sky's light and the sun's
/// visibility, bindless or not and beside the folds; not on the first-person arms, whose light
/// has to be linear in the shadow, and nowhere without its def.
#[test]
fn light_comes_through_skin_where_it_is_asked_to() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        let split: &[&str] = if physical { &["NVF_SKIN_SPLIT", "DEPTH_PREPASS", "NVF_SKIN_ALBEDO", "ENVIRONMENT_MAP"] } else { &["ENVIRONMENT_MAP"] };
        for more in [&[][..], split, &["VERTEX_UVS_B", "FACEGEN_TINT", "SKINNED"][..], &["VERTEX_UVS_B", "FIRST_PERSON_DEPTH", "SHADE_LIGHT"][..], &["BINDLESS"][..], &["NVF_SKIN_FOLDS"][..], &["NVF_SUN_VISIBILITY"][..]] {
            let mut defs = vec!["NVF_SKIN_SSS"];
            defs.extend(more);
            if physical {
                defs.push("NVF_PHYSICAL_PBR");
            }
            let without = compiler.compile("nvf_assets/nif_material.wesl", &defs);
            assert!(!has_fn(&without, "nvf_skin_through") && !has_fn(&without, "nvf_skin_slab"), "{defs:?}: none without its def");
            defs.push("NVF_SKIN_THROUGH");
            let with = compiler.compile("nvf_assets/nif_material.wesl", &defs);
            let arms = more.contains(&"SHADE_LIGHT");
            assert_eq!(has_fn(&with, "nvf_skin_through"), !arms, "physical {physical}, {defs:?}");
            assert_eq!(has_fn(&with, "nvf_skin_transmittance_profile"), arms, "physical {physical}, {defs:?}: one of the two");
        }
    }
}

fn text(path: &str) -> String {
    let path = format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

/// The numbers after `start` in `text`, up to `end`.
fn numbers(text: &str, start: &str, end: char) -> Vec<f32> {
    let rest = text.split_once(start).unwrap_or_else(|| panic!("{start}")).1;
    rest.split(end).next().unwrap().split(',').map(|n| n.trim().parse().unwrap_or_else(|e| panic!("{start}: {n}: {e}"))).collect()
}

/// The WESL's `nvf_skin_slab`.
fn slab(mm: f32) -> [f32; 3] {
    let wesl = text("nvforever/src/sss.wesl");
    let body = wesl.split_once("fn nvf_skin_slab(d_mm: f32) -> vec3<f32> {").unwrap().1;
    let (at, fall) = (numbers(body, "return vec3(", ')'), numbers(body, "exp(-vec3(", ')'));
    assert!(body.trim_start().contains("* max(d_mm, 1.5));"));
    std::array::from_fn(|k| at[k] * (-fall[k] * mm.max(1.5)).exp())
}

/// What the diffusion equation gives a slab of the measured skin.
fn diffusion(mm: f64) -> [f64; 3] {
    let (scatters, absorbs) = ([0.74, 0.88, 1.01], [0.032, 0.17, 0.48]);
    let index = 1.4f64;
    let back = -1.440 / (index * index) + 0.710 / index + 0.668 + 0.0636 * index;
    std::array::from_fn(|k| {
        let total: f64 = scatters[k] + absorbs[k];
        let (m, z0) = ((3.0 * absorbs[k] * total).sqrt(), 1.0 / total);
        let zb = 2.0 * (1.0 + back) / (1.0 - back) / (3.0 * total);
        (m * (z0 + zb)).sinh() * (m * zb).cosh() / (m * (mm + 2.0 * zb)).sinh()
    })
}

/// The exponentials are the slab's diffusion within 2.5 % (of the light, a thousandth, where hardly
/// any is left), so an ear's red is several times its green and blue is gone.
#[test]
fn the_slab_is_the_measured_skins() {
    for tenth in 15..100 {
        let mm = f64::from(tenth) / 10.0;
        let (ours, exact) = (slab(mm as f32), diffusion(mm));
        for k in 0..3 {
            let off = (f64::from(ours[k]) - exact[k]).abs();
            assert!(off < 0.025 * exact[k] + 1e-3, "{mm} mm, channel {k}: {} for {}", ours[k], exact[k]);
        }
    }
    let ear = slab(4.0);
    assert!((0.2..0.35).contains(&ear[0]) && ear[0] > 4.0 * ear[1] && ear[1] > 5.0 * ear[2], "{ear:?}");
}

/// The mesh side and the shader agree about the reach, and at the reach nothing is left, so a
/// place that counts as solid has no edge against one that does not.
#[test]
fn both_sides_have_one_reach() {
    let wesl = text("nvforever/src/sss.wesl");
    let rust = text("nvf-assets/src/skin_thickness.rs");
    assert_eq!(numbers(&wesl, "const NVF_SKIN_THROUGH_REACH: f32 = ", ';'), numbers(&rust, "pub const REACH: f32 = ", ';'));
    assert!(wesl.contains("let ends = 1.0 - deep * deep * deep * deep;"));
    let material = text("nvf-assets/src/nif_material.wesl");
    assert!(material.contains("nvf_skin_deep = clamp(1.0 + in.uv_b.y, 0.0, 1.0);"));
    assert!(text("nvf-assets/src/skin_curvature.rs").contains("uv[1] = deep / REACH - 1.0;"));
}
