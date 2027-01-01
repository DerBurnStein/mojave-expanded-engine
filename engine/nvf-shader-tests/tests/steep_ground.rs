//! Steep ground (nvf-assets terrain_steep.rs): both draws of the landscape compose and validate
//! with `TERRAIN_STEEP` whatever else is on, take the position's derivatives before any branch,
//! and hold nothing of it without the definition.

use crate::support;
use support::{Compiled, Compiler};

const TERRAIN: &str = "nvforever/terrain.wesl";
const NIF: &str = "nvf_assets/nif_material.wesl";
const STEEP: &str = "TERRAIN_STEEP";

/// The reads of a texture with a given footprint, in the whole shader; one in a loop counts once.
fn reads(compiled: &Compiled) -> usize {
    let entries = compiled.module.entry_points.iter().map(|e| &e.function);
    compiled
        .module
        .functions
        .iter()
        .map(|(_, f)| f)
        .chain(entries)
        .flat_map(|f| f.expressions.iter())
        .filter(|(_, e)| matches!(e, naga::Expression::ImageSample { level: naga::SampleLevel::Gradient { .. }, .. }))
        .count()
}

/// Screen derivatives taken inside a branch or a loop of the fragment stage.
fn derivatives_in_branches(compiled: &Compiled) -> usize {
    fn inside(b: &naga::Block, f: &naga::Function, deep: bool) -> usize {
        b.iter()
            .map(|statement| match statement {
                naga::Statement::Emit(range) if deep => range.clone().filter(|h| matches!(f.expressions[*h], naga::Expression::Derivative { .. })).count(),
                naga::Statement::Block(inner) => inside(inner, f, deep),
                naga::Statement::If { accept, reject, .. } => inside(accept, f, true) + inside(reject, f, true),
                naga::Statement::Switch { cases, .. } => cases.iter().map(|case| inside(&case.body, f, true)).sum(),
                naga::Statement::Loop { body, continuing, .. } => inside(body, f, true) + inside(continuing, f, true),
                _ => 0,
            })
            .sum()
    }
    let entry = &compiled.module.entry_points.iter().find(|e| e.stage == naga::ShaderStage::Fragment).expect("the fragment stage").function;
    inside(&entry.body, entry, false)
}

#[test]
fn the_folded_ground_composes_with_steep_ground_however_its_textures_are_mixed() {
    for physical in [false, true] {
        let mut compiler = if physical { Compiler::with_physical_pbr() } else { Compiler::with_ambient_occlusion_hook() };
        for others in 0..16u32 {
            let mut defs = vec!["DISTANCE_FOG", "TERRAIN_ANTI_TILING", "STANDARD_MATERIAL_NORMAL_MAP"];
            for (bit, def) in ["TERRAIN_HEIGHT_BLEND", "TERRAIN_PARALLAX", "NVF_GROUND_DETAIL", "NVF_SURFACE_WEATHER"].into_iter().enumerate() {
                if others & 1 << bit != 0 {
                    defs.push(def);
                }
            }
            if physical {
                defs.push("NVF_PHYSICAL_PBR");
            }
            let without = compiler.compile(TERRAIN, &defs);
            assert!(!["steep_shares", "steep_side", "steep_dx", "from_above"].iter().any(|s| without.wgsl.contains(s)), "{defs:?}");
            defs.push(STEEP);
            let with = compiler.compile(TERRAIN, &defs);
            assert!(with.wgsl.contains("steep_side") && with.wgsl.contains("steep_shares"), "{defs:?}");
            assert_eq!(reads(&with), reads(&without), "{defs:?}: the same readers of the same textures");
            assert_eq!(derivatives_in_branches(&with), derivatives_in_branches(&without), "{defs:?}");
        }
    }
}

#[test]
fn the_grounds_own_nif_materials_compose_with_steep_ground() {
    for physical in [false, true] {
        let mut compiler = if physical { Compiler::with_physical_pbr() } else { Compiler::with_ambient_occlusion_hook() };
        for others in 0..8u32 {
            let mut defs = vec!["DISTANCE_FOG", "TERRAIN_ANTI_TILING", "TERRAIN_SEPARATE", "TERRAIN_LAYER"];
            for (bit, def) in ["STANDARD_MATERIAL_NORMAL_MAP", "BLEND_ALPHA", "NVF_SURFACE_WEATHER"].into_iter().enumerate() {
                if others & 1 << bit != 0 {
                    defs.push(def);
                }
            }
            if physical {
                defs.push("NVF_PHYSICAL_PBR");
            }
            let without = compiler.compile(NIF, &defs);
            assert!(!without.wgsl.contains("steep_"), "{defs:?}");
            defs.push(STEEP);
            let with = compiler.compile(NIF, &defs);
            assert!(with.wgsl.contains("terrain_pbr_steep") && with.wgsl.contains("steep_shares"), "{defs:?}");
            assert_eq!(derivatives_in_branches(&with), derivatives_in_branches(&without), "{defs:?}");
        }
    }
}
