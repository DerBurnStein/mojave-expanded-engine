//! A woman's weak normal map drawn stronger (`NVF_SKIN_WOMEN`; nvf-assets nif_material.wesl
//! `skin_women_level`): where it is compiled in, validated by Naga, and which sizes of relief it
//! adds to, from the numbers in the WESL.

use crate::support;
use support::{Compiled, Compiler};

const MAPPED: [&str; 2] = ["STANDARD_MATERIAL_NORMAL_MAP", "VERTEX_TANGENTS"];

fn has_fn(compiled: &Compiled) -> bool {
    compiled.module.functions.iter().any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains("skin_women_level")))
}

/// On skin with its def and a normal map, in both lightings, alone and beside the folds, the fine
/// relief and the light through thin parts, on the first-person arms, bindless or not; nothing of
/// it without its def, without a normal map or on what is no skin.
#[test]
fn a_weak_map_is_drawn_stronger_where_it_is_asked_to() {
    for physical in [false, true] {
        let mut compiler = Compiler::with_sss(physical);
        let more: [&[&str]; 6] = [&[], &["NVF_SKIN_FOLDS"], &["NVF_SKIN_FOLDS", "NVF_SKIN_RELIEF", "NVF_SKIN_THROUGH", "VERTEX_UVS_B"], &["FIRST_PERSON_DEPTH", "SHADE_LIGHT"], &["BINDLESS"], &["VERTEX_UVS_B", "FACEGEN_TINT", "SKINNED"]];
        for more in more {
            for mapped in [false, true] {
                let mut defs = vec!["NVF_SKIN_SSS"];
                defs.extend(more);
                if physical {
                    defs.push("NVF_PHYSICAL_PBR");
                }
                if mapped {
                    defs.extend(MAPPED);
                }
                assert!(!has_fn(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), "{defs:?}: none without its def");
                defs.push("NVF_SKIN_WOMEN");
                assert_eq!(has_fn(&compiler.compile("nvf_assets/nif_material.wesl", &defs)), mapped, "physical {physical}, {defs:?}");
            }
        }
        let other = [&["NVF_SKIN_WOMEN"][..], &MAPPED[..]].concat();
        assert!(!has_fn(&compiler.compile("nvf_assets/nif_material.wesl", &other)), "a wall");
    }
}

fn wesl() -> String {
    let path = format!("{}/../nvf-assets/src/nif_material.wesl", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

fn number(name: &str) -> f32 {
    let text = wesl();
    let rest = text.split_once(&format!("const {name}: f32 = ")).unwrap_or_else(|| panic!("{name}")).1;
    rest.split(';').next().unwrap().trim().parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The WESL's `skin_women_level`, line by line.
fn level(size: f32, mm: f32, width: f32, drawn_texels: f32, bias: f32) -> f32 {
    let text = wesl();
    for line in [
        "let drawn = 0.5 * log2(max(max(dot(dx, dx), dot(dy, dy)) * size * size, 1e-12)) + bias;",
        "return max(max(log2(size * mm / width), drawn), 0.0);",
        "let women_width = select(400.0, 1300.0, -surface.terrain.z > 3.5);",
        "pbr_input.N = normalize(pbr_input.N + SKIN_WOMEN_GAIN * (women_fine_n - women_coarse_n));",
    ] {
        assert!(text.contains(line), "nif_material.wesl changed; change this mirror with it: {line}");
    }
    let drawn = 0.5 * (drawn_texels * drawn_texels).max(1e-12).log2() + bias;
    (size * mm / width).log2().max(drawn).max(0.0)
}

/// How much of a wave `mm` long is left at texels of `texel` mm (as in skin_folds.rs).
fn left(mm: f32, texel: f32) -> f32 {
    let x = std::f32::consts::PI * texel / mm;
    if texel >= mm { 0.0 } else { (x.sin() / x).powi(3) }
}

/// How many times stronger a wave of `mm` is drawn on a skin `width` mm across, with a map of
/// `size` and `drawn` texels to a pixel.
fn stronger(mm: f32, size: f32, width: f32, drawn: f32) -> f32 {
    let texel = |level: f32| level.exp2() * width / size;
    let at = |mm: f32| texel(level(size, mm, width, drawn, 0.0));
    1.0 + number("SKIN_WOMEN_GAIN") * (left(mm, at(number("SKIN_WOMEN_FINE"))) - left(mm, at(number("SKIN_WOMEN_COARSE"))))
}

/// Wrinkles and folds of some millimetres grow, up to about 1.6 times; the shape of the face
/// stays, and so does what is finer than the band, where a compressed map has its blocks.
#[test]
fn only_the_weak_sizes_grow() {
    for size in [512.0, 1024.0, 2048.0] {
        for mm in [4.0, 6.0, 8.0] {
            let by = stronger(mm, size, 400.0, 0.5);
            assert!((1.45..1.8).contains(&by), "a map of {size}, {mm} mm: {by}");
        }
        for mm in [40.0, 80.0] {
            let by = stronger(mm, size, 400.0, 0.5);
            assert!((1.0..1.12).contains(&by), "a map of {size}, {mm} mm: {by}");
        }
    }
    assert_eq!(stronger(0.7, 1024.0, 400.0, 0.5), 1.0, "finer than the band");
    // Nothing is ever turned round or made more than the gain.
    for i in 1..400 {
        for width in [400.0, 1300.0] {
            let by = stronger(i as f32 * 0.25, 1024.0, width, 0.5);
            assert!((1.0..=1.0 + number("SKIN_WOMEN_GAIN")).contains(&by), "{} mm: {by}", i as f32 * 0.25);
        }
    }
}

/// It goes away as the face gets smaller, without a step, and is gone when a pixel is as wide as
/// the band's coarse end.
#[test]
fn it_fades_with_the_distance() {
    let at: Vec<f32> = (0..60).map(|i| stronger(5.0, 1024.0, 400.0, 0.5 * 1.1f32.powi(i))).collect();
    assert!(at.windows(2).all(|w| w[1] <= w[0] + 1e-5 && w[0] - w[1] < 0.12), "{at:?}");
    assert!(at[0] > 1.5 && at[59] == 1.0, "{at:?}");
}
