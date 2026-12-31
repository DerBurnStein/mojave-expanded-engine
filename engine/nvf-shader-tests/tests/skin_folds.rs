//! The folds of skin's normal map in its diffuse light (`NVF_SKIN_FOLDS`; nvf-assets
//! nif_material.wesl `skin_fold_level`, nvforever sss.wesl `nvf_skin_fold_normal`): where it is
//! compiled in, validated by Naga, and what it keeps and smooths, from the numbers in the WESL.

use crate::support;
use support::{Compiled, Compiler};

const MAPPED: [&str; 2] = ["STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"];

fn has_fn(compiled: &Compiled, name: &str) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(name)))
}

fn has_normal(compiled: &Compiled) -> bool {
    compiled.module.global_variables.iter().any(|(_, g)| g.name.as_deref().is_some_and(|n| n.contains("nvf_skin_fold_normal")))
}

/// On skin with its def, in both lightings, under the screen blur and the sky's light, on the
/// first-person arms, bindless or not and beside the fine relief; without its def nothing of it is
/// in the shader. A shape without a normal map keeps its own normal and reads none.
#[test]
fn skin_keeps_its_folds_where_it_is_asked_to() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        let split: &[&str] = if physical { &["NVF_SKIN_SPLIT", "DEPTH_PREPASS", "NVF_SKIN_ALBEDO", "ENVIRONMENT_MAP"] } else { &["ENVIRONMENT_MAP"] };
        for more in [&[][..], split, &["VERTEX_UVS_B", "FACEGEN_TINT", "SKINNED"][..], &["FIRST_PERSON_DEPTH", "SHADE_LIGHT"][..], &["BINDLESS"][..], &["NVF_SKIN_RELIEF"][..]] {
            for mapped in [false, true] {
                let mut defs = vec!["NVF_SKIN_SSS"];
                defs.extend(more);
                if physical {
                    defs.push("NVF_PHYSICAL_PBR");
                }
                if mapped {
                    defs.extend(MAPPED);
                }
                let without = compiler.compile("nvf_assets/nif_material.wesl", &defs);
                assert!(!has_fn(&without, "skin_fold_level") && !has_normal(&without), "{defs:?}: none without its def");
                defs.push("NVF_SKIN_FOLDS");
                let with = compiler.compile("nvf_assets/nif_material.wesl", &defs);
                assert!(has_normal(&with), "physical {physical}, {defs:?}: the normal the light goes toward");
                assert_eq!(has_fn(&with, "skin_fold_level"), mapped, "physical {physical}, {defs:?}");
            }
        }
    }
}

fn text(path: &str) -> String {
    let path = format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

/// The number after `start` in `text`, up to a `;`.
fn number(text: &str, start: &str) -> f32 {
    let rest = text.split_once(start).unwrap_or_else(|| panic!("{start}")).1;
    rest.split(';').next().unwrap().trim().parse().unwrap_or_else(|e| panic!("{start}: {e}"))
}

/// Texels to a unit of the coordinates at which the folds are read, on a face and on a body.
fn cells() -> [f32; 2] {
    let wesl = text("nvf-assets/src/nif_material.wesl");
    [number(&wesl, "const SKIN_FOLD_CELLS: f32 = "), number(&wesl, "const SKIN_FOLD_CELLS_BODY: f32 = ")]
}

/// The WESL's `skin_fold_level`, line by line.
fn level(size: f32, drawn_texels: f32, bias: f32, kind: f32) -> f32 {
    let wesl = text("nvf-assets/src/nif_material.wesl");
    for line in [
        "let cells = select(SKIN_FOLD_CELLS, SKIN_FOLD_CELLS_BODY, kind > 3.5);",
        "let drawn = 0.5 * log2(max(max(dot(dx, dx), dot(dy, dy)) * size * size, 1e-12)) + bias;",
        "return max(max(log2(size / cells), drawn), 0.0);",
    ] {
        assert!(wesl.contains(line), "nif_material.wesl changed; change this mirror with it: {line}");
    }
    let [face, body] = cells();
    let cells = if kind > 3.5 { body } else { face };
    let drawn = 0.5 * (drawn_texels * drawn_texels).max(1e-12).log2() + bias;
    (size / cells).log2().max(drawn).max(0.0)
}

/// The level of any map holds texels of about 3 mm on a face and on a body, a map too small for it
/// is read whole, and a far face's is the level it is drawn at, so nothing flickers.
#[test]
fn the_level_is_three_millimetres_or_what_is_drawn() {
    for (kind, mm) in [(1.0, 400.0), (3.0, 400.0), (4.0, 1300.0)] {
        for size in [512.0f32, 1024.0, 2048.0, 4096.0] {
            let texel = mm / (size / level(size, 0.5, 0.0, kind).exp2());
            assert!((2.5..3.7).contains(&texel), "kind {kind}, a map of {size}: {texel} mm");
        }
    }
    assert_eq!(level(64.0, 0.01, 0.0, 1.0), 0.0);
    assert!(level(1024.0, 0.0, -0.58, 1.0).is_finite());
    let near = level(1024.0, 1.0, 0.0, 1.0);
    for drawn in [8.0f32, 9.0, 20.0, 200.0] {
        for bias in [0.0, -0.58] {
            let at = level(1024.0, drawn, bias, 1.0);
            assert!(at >= near && at >= drawn.log2() + bias - 1e-4, "{drawn} texels to a pixel, bias {bias}: level {at}");
        }
    }
}

/// How much of a wave `mm` long is left at texels of `texel` mm: the average a level's texel holds
/// and the linear mix between texels.
fn left(mm: f32, texel: f32) -> f32 {
    let x = std::f32::consts::PI * texel / mm;
    let s = x.sin() / x;
    if texel >= mm { 0.0 } else { s * s * s }
}

/// A fold of a centimetre and more keeps most of its shading, in red too, where the light went
/// toward the mesh's normal before and red kept a fifth; a pore keeps no more than it did.
#[test]
fn folds_stay_and_pores_go() {
    let sss = text("nvforever/src/sss.wesl");
    let smooth: Vec<f32> = sss.split_once("const NVF_SKIN_NORMAL_SMOOTH: vec3<f32> = vec3(").unwrap().1.split(')').next().unwrap().split(',').map(|n| n.trim().parse().unwrap()).collect();
    assert_eq!(smooth.len(), 3);
    let texel = 400.0 / cells()[0];
    for (channel, &w) in smooth.iter().enumerate() {
        let before = 1.0 - w;
        let now = |mm: f32| 1.0 - w * (1.0 - left(mm, texel));
        for mm in [10.0, 15.0, 25.0] {
            assert!(now(mm) > 0.66 && now(mm) > before, "channel {channel}, a fold of {mm} mm: {} (before {before})", now(mm));
        }
        for mm in [0.8, 1.5, 3.0] {
            assert!((now(mm) - before).abs() < 0.01, "channel {channel}, a pore of {mm} mm: {} (before {before})", now(mm));
        }
        assert!((1..60).all(|i| now(i as f32 * 0.5) <= now(i as f32 * 0.5 + 0.5) + 1e-6), "channel {channel}: broader folds keep more");
    }
}
