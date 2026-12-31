//! The landmarks' shader (nvforever landmark.wesl, a far city drawn nearer and smaller):
//! composed through Bevy's shader cache and validated by Naga for either lighting, for its
//! solid shapes (`AlphaMode::Blend`) and its lights (`AlphaMode::Add`), in views with and
//! without a fog. No render device is created; only a run of the game proves the pipeline.

use crate::support::Compiler;

/// Where the mesh pipeline binds the tone mapping's table (vendored bevy_pbr mesh_view_bindings.rs).
const LUT_BINDINGS: [(&str, u32); 2] = [("TONEMAPPING_LUT_TEXTURE_BINDING_INDEX", 18), ("TONEMAPPING_LUT_SAMPLER_BINDING_INDEX", 19)];

#[test]
fn the_landmark_shader_compiles_in_every_view() {
    for physical in [false, true] {
        let mut compiler = Compiler::for_run(physical, false, false, false);
        // A view that maps its tones in the shader imports Bevy's tone mapping, which the
        // compiler does not register by itself.
        let engine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for file in ["tonemapping/lut_bindings.wesl", "tonemapping.wesl"] {
            let source = std::fs::read_to_string(engine.join("vendor/bevy_core_pipeline/src").join(file)).expect("Bevy's tone mapping");
            compiler.register(&format!("bevy_core_pipeline/{file}"), source);
        }
        for blend in [&[][..], &["PREMULTIPLY_ALPHA", "BLEND_PREMULTIPLIED_ALPHA"]] {
            for view in [&[][..], &["DISTANCE_FOG"], &["DISTANCE_FOG", "TONEMAP_IN_SHADER", "TONEMAP_METHOD_TONY_MC_MAPFACE"]] {
                let defs = [blend, view].concat();
                let compiled = compiler.compile_with_values("nvforever/landmark.wesl", &defs, true, &LUT_BINDINGS);
                assert!(compiled.module.entry_points.iter().any(|e| e.stage == naga::ShaderStage::Fragment), "{defs:?}: a fragment entry point");
                let (_, var) = compiled
                    .module
                    .global_variables
                    .iter()
                    .find(|(_, g)| g.binding.as_ref().is_some_and(|b| b.group == 3 && b.binding == 100))
                    .expect("the landmark's uniform at group 3, binding 100");
                let naga::TypeInner::Struct { members, span } = &compiled.module.types[var.ty].inner else {
                    panic!("the landmark's uniform is a struct");
                };
                // landmarks.rs `LandmarkParams`, in the Rust struct's order.
                let names: Vec<&str> = members.iter().filter_map(|m| m.name.as_deref()).collect();
                assert_eq!(names, ["anchor", "reach", "haze", "surface", "glow", "added", "falloff"], "{defs:?}");
                assert_eq!(*span, 7 * 16, "{defs:?}");
            }
        }
    }
}
