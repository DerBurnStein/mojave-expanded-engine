//! Surfaces laid by place (nvf-assets surface_place.rs): nif_material.wesl with
//! `NVF_SURFACE_PLACE` composes and validates in every setting it is drawn in and reads the mesh
//! view's bindings 65-68; the vertex stage hands it the way from the eye. Without the definition
//! both stages hold nothing of it: no binding, no read and the same values between them.

use crate::support;
use support::{Compiled, Compiler};

const NIF: &str = "nvf_assets/nif_material.wesl";
const MESH: &str = "bevy_pbr/render/mesh.wesl";
const PLACE: &str = "NVF_SURFACE_PLACE";
const DETAIL: &str = "NVF_SURFACE_DETAIL";
const READS: &str = "NVF_SURFACE_PLACE_READS";

/// A compiler of a run with these hooks, and definitions a shape has in it.
type Run = (fn() -> Compiler, &'static [&'static str]);

/// How often a composed shader names the texture of `binding` in a read, each with a given
/// footprint. The reads in a loop over the sides count once.
fn reads(compiled: &Compiled, binding: u32) -> usize {
    let picture = compiled.module.global_variables.iter().find(|(_, g)| g.binding.as_ref().is_some_and(|b| b.group == 0 && b.binding == binding)).map(|(handle, _)| handle);
    let entries = compiled.module.entry_points.iter().map(|e| &e.function);
    let functions = compiled.module.functions.iter().map(|(_, f)| f).chain(entries);
    functions
        .flat_map(|f| f.expressions.iter().map(move |(_, e)| (f, e)))
        .filter(|(f, e)| match e {
            naga::Expression::ImageSample { image, level: naga::SampleLevel::Gradient { .. }, .. } => matches!(f.expressions[*image], naga::Expression::GlobalVariable(g) if Some(g) == picture),
            _ => false,
        })
        .count()
}

/// The bindings of the shared pictures a composed shader declares.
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

/// The numbers of the values a stage takes (the fragment's) or gives (the vertex's).
fn locations(compiled: &Compiled, stage: naga::ShaderStage) -> Vec<u32> {
    let entry = &compiled.module.entry_points.iter().find(|e| e.stage == stage && (e.name == "vertex" || e.name == "fragment")).expect("the stage").function;
    let types: Vec<_> = match stage {
        naga::ShaderStage::Vertex => entry.result.iter().map(|r| r.ty).collect(),
        _ => entry.arguments.iter().map(|a| a.ty).collect(),
    };
    let mut out = Vec::new();
    for ty in types {
        if let naga::TypeInner::Struct { members, .. } = &compiled.module.types[ty].inner {
            out.extend(members.iter().filter_map(|m| match m.binding {
                Some(naga::Binding::Location { location, .. }) => Some(location),
                _ => None,
            }));
        }
    }
    out.sort_unstable();
    out
}

#[test]
fn a_shape_laid_by_place_reads_its_bindings_and_one_without_the_definition_has_none() {
    let runs: [Run; 6] = [
        (Compiler::with_ambient_occlusion_hook, &[]),
        (Compiler::with_ambient_occlusion_hook, &["MAY_DISCARD", "NIF_MAY_DISCARD", "VERTEX_COLORS"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR", "ENVIRONMENT_MAP", "NVF_PBR_REFLECT"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR", "NIF_SURFACE_BLEND"]),
        (Compiler::with_rt_shadows_hook, &["NVF_RT_SHADOWS"]),
    ];
    for (compiler, extra) in runs {
        let mut compiler = compiler();
        let mut with = |defs: &[&'static str]| {
            let all: Vec<&'static str> = extra.iter().copied().chain(defs.iter().copied()).collect();
            compiler.compile(NIF, &all)
        };
        let without = with(&[]);
        assert_eq!(bindings(&without), Vec::<u32>::new(), "{extra:?}");
        assert!(!without.wgsl.contains("place_colours"), "{extra:?}");
        assert!(!locations(&without, naga::ShaderStage::Fragment).contains(&8), "{extra:?}");

        let place = with(&[PLACE]);
        assert_eq!(bindings(&place), [65, 66, 67, 68], "{extra:?}");
        assert!(locations(&place, naga::ShaderStage::Fragment).contains(&8), "{extra:?}");
        assert!(place.wgsl.contains("place_colours"), "{extra:?}: the name the line above looks for");
        // One function reads each picture, for either patch.
        assert_eq!((reads(&place, 66), reads(&place, 67)), (1, 1), "{extra:?}");

        // The fine layer alone is what it was: one read, nothing of the place.
        let detail = with(&[DETAIL]);
        assert_eq!((bindings(&detail), reads(&detail, 63)), (vec![62, 63, 64], 1), "{extra:?}");
        assert!(!locations(&detail, naga::ShaderStage::Fragment).contains(&8), "{extra:?}");
        // Both: by the shape's coordinates or by place.
        let both = with(&[PLACE, DETAIL]);
        assert_eq!((bindings(&both), reads(&both, 63)), (vec![62, 63, 64, 65, 66, 67, 68], 2), "{extra:?}");

        // The view of the reads is only the debug run's.
        assert!(!both.wgsl.contains("place_reads_colour"), "{extra:?}");
        let view = with(&[PLACE, DETAIL, READS]);
        assert!(view.wgsl.contains("place_reads_colour"), "{extra:?}");
        assert_eq!((reads(&view, 66), reads(&view, 67), reads(&view, 63)), (1, 1, 2), "{extra:?}");
    }
}

/// The vertex stage gives the way from the eye only with the definition, and what it gives is
/// what the fragment stage takes.
#[test]
fn the_vertex_stage_hands_over_the_way_from_the_eye_only_with_the_definition() {
    let mut compiler = Compiler::with_ambient_occlusion_hook();
    for extra in [&[][..], &["VERTEX_COLORS"], &["VERTEX_TANGENTS"]] {
        let off = compiler.compile(MESH, extra);
        let before = locations(&off, naga::ShaderStage::Vertex);
        assert!(!before.contains(&8), "{extra:?}: {before:?}");
        let with: Vec<&'static str> = extra.iter().copied().chain([PLACE]).collect();
        let on = compiler.compile(MESH, &with);
        let mut wanted = before.clone();
        wanted.push(8);
        wanted.sort_unstable();
        assert_eq!(locations(&on, naga::ShaderStage::Vertex), wanted, "{extra:?}");
        let taken = locations(&compiler.compile(NIF, &with), naga::ShaderStage::Fragment);
        assert!(taken.iter().all(|l| wanted.contains(l)), "{extra:?}: takes {taken:?} of {wanted:?}");
    }
}

/// A shape without texture coordinates has nothing of it even with the definition, nor has the
/// fragment of the depth and shadow passes: holes are always the shape's own picture's.
#[test]
fn without_coordinates_or_colour_nothing_is_laid_by_place() {
    let mut compiler = Compiler::with_ambient_occlusion_hook();
    assert_eq!(bindings(&compiler.compile_with_uvs(NIF, &[PLACE], false)), Vec::<u32>::new());
    let prepass = compiler.compile("nvf_assets/nif_prepass.wesl", &["PREPASS_PIPELINE", "MAY_DISCARD", PLACE]);
    assert_eq!(bindings(&prepass), Vec::<u32>::new());
}
