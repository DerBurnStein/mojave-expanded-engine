//! Surface detail (nvf-assets surface_detail.rs): nif_material.wesl with `NVF_SURFACE_DETAIL`
//! composes and validates in every setting it is drawn in, and reads the mesh view's bindings
//! 62-64; without the definition it holds nothing of the layer.

use crate::support;
use support::{Compiled, Compiler};

const NIF: &str = "nvf_assets/nif_material.wesl";
const DETAIL: &str = "NVF_SURFACE_DETAIL";

/// A compiler of a run with these hooks, and definitions a shape has in it.
type Run = (fn() -> Compiler, &'static [&'static str]);

/// How often a composed shader samples the shared pictures (binding 63), each with a given
/// footprint.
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

/// The layer's bindings a composed shader declares.
fn bindings(compiled: &Compiled) -> Vec<u32> {
    let mut out: Vec<u32> = compiled
        .module
        .global_variables
        .iter()
        .filter_map(|(_, g)| g.binding.as_ref().filter(|b| b.group == 0 && (62..=64).contains(&b.binding)).map(|b| b.binding))
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn a_shape_with_the_layer_reads_its_bindings_and_one_without_has_none() {
    // (compiler, defs): the display-value light, Physical lighting, the ray-traced shadows' hook.
    let runs: [Run; 6] = [
        (Compiler::with_ambient_occlusion_hook, &[]),
        (Compiler::with_ambient_occlusion_hook, &["MAY_DISCARD", "NIF_MAY_DISCARD"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR", "ENVIRONMENT_MAP", "NVF_PBR_REFLECT"]),
        (Compiler::with_physical_pbr, &["NVF_PHYSICAL_PBR", "NIF_SURFACE_BLEND"]),
        (Compiler::with_rt_shadows_hook, &["NVF_RT_SHADOWS"]),
    ];
    for (compiler, extra) in runs {
        let mut compiler = compiler();
        let without = compiler.compile(NIF, extra);
        assert_eq!(bindings(&without), Vec::<u32>::new(), "{extra:?}");
        assert_eq!(reads(&without), 0, "{extra:?}");
        assert!(!without.wgsl.contains("detail_pictures"), "{extra:?}");
        let with: Vec<&'static str> = extra.iter().copied().chain([DETAIL]).collect();
        let with = compiler.compile(NIF, &with);
        assert_eq!(bindings(&with), [62, 63, 64], "{extra:?}");
        assert!(with.wgsl.contains("detail_pictures"), "{extra:?}: the name the line above looks for");
        assert_eq!(reads(&with), 1, "{extra:?}: one read");
    }
}

/// The layer lies on a shape's own pictures: one without texture coordinates has nothing of it
/// even with the definition, nor has the fragment of the depth and shadow passes.
#[test]
fn without_coordinates_or_colour_there_is_no_layer() {
    let mut compiler = Compiler::with_ambient_occlusion_hook();
    assert_eq!(bindings(&compiler.compile_with_uvs(NIF, &[DETAIL], false)), Vec::<u32>::new());
    let prepass = compiler.compile("nvf_assets/nif_prepass.wesl", &["PREPASS_PIPELINE", "MAY_DISCARD", DETAIL]);
    assert_eq!(bindings(&prepass), Vec::<u32>::new());
}
