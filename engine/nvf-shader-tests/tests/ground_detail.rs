//! Surface detail on the ground (nvforever terrain.rs `ground_detail_def`): terrain.wesl with
//! `NVF_GROUND_DETAIL` composes and validates with every way the ground's textures are mixed,
//! reads the mesh view's bindings 62-64 once and takes the way from the eye, which the vertex
//! stage gives with the same definition; without it both stages hold nothing of it.

use crate::support;
use support::{Compiled, Compiler};

const TERRAIN: &str = "nvforever/terrain.wesl";
const MESH: &str = "bevy_pbr/render/mesh.wesl";
const GROUND: &str = "NVF_GROUND_DETAIL";

/// The view's bindings from 62 to 69 a composed shader declares: the fine pictures' (to 64)
/// and those of the surfaces laid by place.
fn bindings(compiled: &Compiled) -> Vec<u32> {
    let mut out: Vec<u32> = compiled
        .module
        .global_variables
        .iter()
        .filter_map(|(_, g)| g.binding.as_ref().filter(|b| b.group == 0 && (62..=69).contains(&b.binding)).map(|b| b.binding))
        .collect();
    out.sort_unstable();
    out
}

/// How often a composed shader names the fine pictures in a read, each with a given footprint.
/// The reads in the loop over the kinds count once.
fn reads(compiled: &Compiled) -> usize {
    let pictures = compiled.module.global_variables.iter().find(|(_, g)| g.binding.as_ref().is_some_and(|b| b.group == 0 && b.binding == 63)).map(|(handle, _)| handle);
    let entries = compiled.module.entry_points.iter().map(|e| &e.function);
    let functions = compiled.module.functions.iter().map(|(_, f)| f).chain(entries);
    functions
        .flat_map(|f| f.expressions.iter().map(move |(_, e)| (f, e)))
        .filter(|(f, e)| match e {
            naga::Expression::ImageSample { image, level: naga::SampleLevel::Gradient { .. }, .. } => matches!(f.expressions[*image], naga::Expression::GlobalVariable(g) if Some(g) == pictures),
            _ => false,
        })
        .count()
}

/// Whether the fragment stage takes, or the vertex stage gives, the way from the eye.
fn from_eye(compiled: &Compiled, stage: naga::ShaderStage) -> bool {
    let entry = &compiled.module.entry_points.iter().find(|e| e.stage == stage).expect("the stage").function;
    let types: Vec<_> = match stage {
        naga::ShaderStage::Vertex => entry.result.iter().map(|r| r.ty).collect(),
        _ => entry.arguments.iter().map(|a| a.ty).collect(),
    };
    types.into_iter().any(|ty| match &compiled.module.types[ty].inner {
        naga::TypeInner::Struct { members, .. } => members.iter().any(|m| matches!(m.binding, Some(naga::Binding::Location { location: 8, .. }))),
        _ => false,
    })
}

#[test]
fn the_ground_reads_the_fine_pictures_once_however_its_textures_are_mixed() {
    for physical in [false, true] {
        let mut compiler = if physical { Compiler::with_physical_pbr() } else { Compiler::with_ambient_occlusion_hook() };
        for mixing in 0..8u32 {
            let mut defs = vec!["DISTANCE_FOG"];
            for (bit, def) in ["TERRAIN_HEIGHT_BLEND", "TERRAIN_ANTI_TILING", "TERRAIN_PARALLAX"].into_iter().enumerate() {
                if mixing & 1 << bit != 0 {
                    defs.push(def);
                }
            }
            if physical {
                defs.push("NVF_PHYSICAL_PBR");
            }
            let without = compiler.compile(TERRAIN, &defs);
            assert_eq!((bindings(&without), reads(&without)), (vec![], 0), "{defs:?}");
            assert!(!from_eye(&without, naga::ShaderStage::Fragment), "{defs:?}");
            assert!(!without.wgsl.contains("detail_ground"), "{defs:?}");
            defs.push(GROUND);
            let with = compiler.compile(TERRAIN, &defs);
            assert_eq!((bindings(&with), reads(&with)), (vec![62, 63, 64], 1), "{defs:?}");
            assert!(from_eye(&with, naga::ShaderStage::Fragment), "{defs:?}");
            assert!(with.wgsl.contains("detail_ground"), "{defs:?}: the name the line above looks for");
        }
    }
}

#[test]
fn the_vertex_stage_gives_the_ground_the_way_from_the_eye_only_with_the_definition() {
    let mut compiler = Compiler::with_ambient_occlusion_hook();
    assert!(!from_eye(&compiler.compile(MESH, &["VERTEX_TANGENTS"]), naga::ShaderStage::Vertex));
    assert!(from_eye(&compiler.compile(MESH, &["VERTEX_TANGENTS", GROUND]), naga::ShaderStage::Vertex));
}
