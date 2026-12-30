//! The shader of materials that let light in or through, other than skin
//! (`NVF_SOFT_MATERIALS=1`, off by default; nvf-assets `soft_materials.rs` picks the shapes)
//! [design, docs/design/graphics-enhanced.md §3.26 "Soft materials"].

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use bevy::shader::Shader;

/// `soft_materials.wesl`, imported by `pbr_functions` as `nvforever::soft_materials` under
/// `NVF_SOFT_MATERIAL`, a def no pipeline has in a run without them.
const SHADER: Handle<Shader> = uuid_handle!("7d0f3c52-9b1e-4a66-8f27-c35e61d08ab4");

pub struct SoftMaterialsPlugin;

impl Plugin for SoftMaterialsPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "soft_materials.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/soft_materials.wesl"));
    }
}
