//! The torn contact edge between models and the landscape (`NVF_CONTACT_EDGE`, nvf-assets
//! nif_contact.rs): the mesh-terrain blend's main pass composes and validates with it in
//! every lighting the blend has, and without its definition no line of it is in a shader.

use crate::support::{Compiled, Compiler};
use std::sync::Arc;

/// The numbers nvf-assets `blend_shader_defs` gives the stored height layout, and the same for
/// a surface with four squares a side. Only their presence and plausible size matter here:
/// nvforever's mesh_blend_shader_tests.rs composes with the crate's own.
fn values(sub: u32) -> Vec<(&'static str, u32)> {
    let (tile, width) = (32 * sub * 6, 3 * 32 * sub * 6);
    vec![
        ("MESH_TERRAIN_GRID", 32), ("MESH_TERRAIN_SUB", sub), ("MESH_TERRAIN_HEIGHT_TILE_WIDTH", tile), ("MESH_TERRAIN_HEIGHT_TILE_HEIGHT", 32 * sub + 1),
        ("MESH_TERRAIN_CELL_SIZE", 4096), ("MESH_TERRAIN_SPACING", 128), ("MESH_TERRAIN_COS_FULL_E6", 819_152), ("MESH_TERRAIN_COS_NONE_E6", 965_926),
        ("MESH_TERRAIN_PENETRATION_E6", 2_000_000), ("MESH_TERRAIN_V2_COS_PARALLEL_E6", 996_195), ("MESH_TERRAIN_V2_COS_STEEP_E6", 258_819),
        ("MESH_TERRAIN_STEEP_COS_FULL_E6", 500_000), ("MESH_TERRAIN_STEEP_COS_NONE_E6", 173_648), ("MESH_TERRAIN_ROUGHNESS_E6", 950_000), ("MESH_TERRAIN_REFLECTANCE_E6", 200_000),
        ("MESH_TERRAIN_HEIGHT_WIDTH", width), ("MESH_TERRAIN_DETAIL_ROW", 3 * (32 * sub + 1)), ("MESH_TERRAIN_DETAIL_QUADRANT_WORDS", 32), ("MESH_TERRAIN_DETAIL_VERTEX_WORDS", 11),
        ("MESH_TERRAIN_DETAIL_QUADRANTS", 36), ("MESH_TERRAIN_QUAD_VERTICES", 289), ("MESH_TERRAIN_DETAIL_MAX_OVERLAYS", 12), ("MESH_TERRAIN_PALETTE_IMAGES", 384), ("MESH_TERRAIN_PALETTE_ENTRIES", 400),
        ("MESH_TERRAIN_DETAIL_NEAR", 2048), ("MESH_TERRAIN_DETAIL_FAR", 4096), ("MESH_TERRAIN_FLAG_TWO_COMPONENT", 64), ("MESH_TERRAIN_FLAG_FLIP_Y", 128),
    ]
}

const MATERIAL: &str = "nvf_assets/nif_material.wesl";
const BLEND: [&str; 2] = ["NIF_SURFACE_BLEND", "MESH_TERRAIN_BLEND"];

fn compile(compiler: &mut Compiler, extra: &[&'static str], sub: u32, uvs: bool) -> Arc<Compiled> {
    let mut defs: Vec<&'static str> = BLEND.to_vec();
    if sub > 1 { defs.push("MESH_TERRAIN_SUBDIVIDED"); }
    defs.extend(extra);
    compiler.compile_with_values(MATERIAL, &defs, uvs, &values(sub))
}
fn functions(c: &Compiled, needle: &str) -> usize {
    c.module.functions.iter().filter(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(needle))).count()
}

#[test]
fn the_torn_edge_composes_in_every_blend_pipeline() {
    for physical in [false, true] {
        let mut compiler = if physical { Compiler::with_physical_pbr_and_pairing() } else { Compiler::with_reflection_gate() };
        let light: &[&'static str] = if physical { &["NVF_PHYSICAL_PBR"] } else { &[] };
        for bindless in [false, true] { for sub in [1, 4] { for uvs in [false, true] { for more in [&[][..], &["MAY_DISCARD"][..], &["ENVIRONMENT_MAP", "NVF_PBR_REFLECT"][..]] {
            let mut defs: Vec<&'static str> = vec!["NVF_CONTACT_EDGE"];
            defs.extend(light);
            defs.extend(more);
            if bindless { defs.push("BINDLESS"); }
            let c = compile(&mut compiler, &defs, sub, uvs);
            for name in ["mesh_contact_edge", "mesh_contact_face", "contact_levels", "contact_share", "contact_reach"] {
                assert_eq!(functions(&c, name), 1, "{name}: {defs:?}");
            }
            assert_eq!(functions(&c, "mesh_terrain_weight"), 0, "the even band is not asked: {defs:?}");
            assert_eq!(functions(&c, "terrain_macro_apply"), usize::from(physical), "the ground's broad variation goes with Physical lighting: {defs:?}");
            assert_eq!(functions(&c, "contact_place"), usize::from(bindless), "only the layers are read along the face: {defs:?}");
        }}}}
    }
}

#[test]
fn without_its_definition_no_line_of_it_is_in_a_shader() {
    let mut compiler = Compiler::with_reflection_gate();
    for bindless in [false, true] {
        let defs: &[&'static str] = if bindless { &["BINDLESS"] } else { &[] };
        let even = compile(&mut compiler, defs, 1, true);
        assert!(functions(&even, "mesh_terrain_weight") == 1 && !even.wgsl.contains("contact_"), "bindless={bindless}");
        // The definition does nothing in a pipeline that is not the blend's main pass.
        let ordinary = compiler.compile(MATERIAL, defs);
        let mut with = defs.to_vec();
        with.push("NVF_CONTACT_EDGE");
        assert!(items(&ordinary.wgsl) == items(&compiler.compile(MATERIAL, &with).wgsl), "bindless={bindless}: the two shaders have other items");
    }
}

/// The top-level items of a composed shader in sorted order, each to the letter: the WESL
/// compiler links them in another order from one composition to the next
/// (camera_relative_derivatives.rs).
fn items(wgsl: &str) -> Vec<&str> {
    let mut out: Vec<&str> = wgsl.split("\n\n").map(str::trim).filter(|i| !i.is_empty()).collect();
    out.sort_unstable();
    out
}
