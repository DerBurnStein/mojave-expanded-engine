//! Place rests (engine/vendor/README.md, `NVForever place rest`): the vertex stages take a mesh
//! near the view from the eye, so that it does not tremble far from the world's origin.
//! Composed through Bevy's shader cache and validated by Naga; no render device is created and
//! no vertex is run. What the skinning functions compute is evaluated in
//! `tools/android/skinning-check`, and what the CPU side gives them in nvforever
//! steady_view.rs.
//!
//! - The main pass and the prepass take the clip position from the eye in the same way, both only
//!   behind `draws_from_eye`: a depth of one that differs from the other's would lose the mesh.
//! - The prepass writes motion from both frames' eyes only where nothing else reads the places
//!   it hands on for that.
//! - A joint's rest stays out of the world matrix, and the uniform variant has none.

use crate::support;
use naga::{Block, Function, Handle, Module, ShaderStage, Statement};
use support::{Compiled, Compiler};

const MAIN: &str = "bevy_pbr/render/mesh.wesl";
const PREPASS: &str = "bevy_pbr/prepass/prepass.wesl";

/// The one function of that name, whatever module composing put before it.
fn function(module: &Module, name: &str) -> Option<Handle<Function>> {
    let found: Vec<_> = module.functions.iter().filter(|(_, f)| f.name.as_deref().is_some_and(|full| own_name(full) == name)).collect();
    assert!(found.len() <= 1, "{name}: {} functions", found.len());
    found.first().map(|(handle, _)| *handle)
}

/// A composed function's name without its module's.
fn own_name(full: &str) -> &str {
    ["previous_mesh_from_eye", "mesh_from_eye", "skin_prev_from_eye", "skin_from_eye", "position_from_eye_to_clip", "draws_from_eye", "without_rest", "skin_prev_model", "skin_model"]
        .into_iter()
        .find(|name| full.ends_with(name))
        .unwrap_or(full)
}

/// The names of the functions `block` calls, by whether the call is behind an `if`.
fn calls(module: &Module, block: &Block, behind_if: bool, out: &mut Vec<(String, bool)>) {
    for statement in block {
        match statement {
            Statement::Call { function, .. } => {
                let name = module.functions[*function].name.as_deref().unwrap_or_default();
                out.push((own_name(name).to_owned(), behind_if));
            }
            Statement::Block(b) => calls(module, b, behind_if, out),
            Statement::If { accept, reject, .. } => {
                calls(module, accept, true, out);
                calls(module, reject, true, out);
            }
            Statement::Loop { body, continuing, .. } => {
                calls(module, body, behind_if, out);
                calls(module, continuing, behind_if, out);
            }
            _ => {}
        }
    }
}

/// What the vertex stage calls of the place rests' functions, in order.
fn from_eye(compiled: &Compiled) -> Vec<(String, bool)> {
    let entry = compiled.module.entry_points.iter().find(|e| e.stage == ShaderStage::Vertex && e.name == "vertex").expect("the vertex stage");
    let mut out = Vec::new();
    calls(&compiled.module, &entry.function.body, false, &mut out);
    out.retain(|(name, _)| name.ends_with("from_eye") || name.ends_with("from_eye_to_clip"));
    out
}

fn expected(names: &[(&str, bool)]) -> Vec<(String, bool)> {
    names.iter().map(|(name, behind_if)| ((*name).to_owned(), *behind_if)).collect()
}

#[test]
fn both_passes_take_a_mesh_with_a_rest_from_the_eye() {
    let mut compiler = Compiler::new(&[]);
    for (extra, model) in [(&[][..], "mesh_from_eye"), (&["SKINNED"][..], "skin_from_eye"), (&["MORPH_TARGETS"][..], "mesh_from_eye")] {
        for shader in [MAIN, PREPASS] {
            let compiled = compiler.compile(shader, extra);
            let wanted = expected(&[("draws_from_eye", false), (model, true), ("position_from_eye_to_clip", true)]);
            assert_eq!(from_eye(&compiled), wanted, "{shader}, {extra:?}");
        }
    }
}

#[test]
fn motion_is_taken_from_both_eyes_only_where_nothing_else_reads_the_places() {
    let mut compiler = Compiler::new(&[]);
    for (extra, previous) in [(&[][..], "previous_mesh_from_eye"), (&["SKINNED", "HAS_PREVIOUS_SKIN"][..], "skin_prev_from_eye")] {
        let with = |more: &[&'static str]| [extra, &["MOTION_VECTOR_PREPASS"], more].concat();
        let motion = compiler.compile(PREPASS, &with(&[]));
        assert_eq!(from_eye(&motion).iter().filter(|(name, behind_if)| name == previous && *behind_if).count(), 1, "{extra:?}");
        // The normal prepass's fragment reads the world place, which must stay one.
        let normals = compiler.compile(PREPASS, &with(&["NORMAL_PREPASS", "NORMAL_PREPASS_OR_DEFERRED_PREPASS"]));
        assert!(!from_eye(&normals).iter().any(|(name, _)| name == previous), "{extra:?}");
    }
}

#[test]
fn a_joints_rest_stays_out_of_the_world_matrix() {
    let mut compiler = Compiler::new(&[]);
    for (extra, kept_out) in [(&["SKINNED"][..], 1), (&["SKINNED", "SKINS_USE_UNIFORM_BUFFERS"][..], 0)] {
        let compiled = compiler.compile(MAIN, extra);
        let module = &compiled.module;
        let skin_model = function(module, "skin_model").expect("the skinned vertex stage blends its joints");
        let mut called = Vec::new();
        calls(module, &module.functions[skin_model].body, false, &mut called);
        assert_eq!(called.iter().filter(|(name, _)| name == "without_rest").count(), kept_out, "{extra:?}: {called:?}");
    }
}
