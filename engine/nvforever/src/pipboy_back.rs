//! [design] A dark sheet behind the arm's screen while the graphics program of the menus on it
//! is still being built. The screen's copy of its material ([`crate::pipboy_arm::menus_material`])
//! is drawn by a program of its own, which each new kind of place (a room after the open land)
//! needs anew; until it is there the shape is not drawn, and one sees through the device
//! [observed: 2.6 s and more in a room entered for the first time in a run].
//!
//! The sheet must not wait for a program itself. So it is the screen's shape in the vertex
//! layout of the device's case, with a black copy of the case's material: the program that
//! draws the case draws it. It is there only while [`crate::pipboy_ready`] says that nothing
//! but its program keeps the screen from being drawn.

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::mesh::{skinning::SkinnedMesh, VertexAttributeValues as Values};
use bevy::prelude::*;
use nvf_assets::nif_material::NifMaterial;
use nvf_play::pipboy::{PipBoy, PipBoyScreen};

/// On the arm's screen: what its sheet is made of.
#[derive(Component, Clone)]
pub(crate) struct ScreenBack {
    pub mesh: Handle<Mesh>,
    pub material: Handle<NifMaterial>,
}

/// The sheet, a child of the screen: hidden, masked and cleared away with it.
#[derive(Component)]
pub(crate) struct ScreenBackShape;

/// The shape `of` in the vertex layout of `like`: what `of` lacks is the first vertex's of `like`,
/// what `like` lacks is left out, and every corner reads one point of the case's pictures.
/// None where the two are not fastened alike (one skinned, one rigid).
pub(crate) fn in_layout_of(of: &Mesh, like: &Mesh) -> Option<Mesh> {
    let skinned = |m: &Mesh| m.contains_attribute(Mesh::ATTRIBUTE_JOINT_INDEX);
    if skinned(of) != skinned(like) || of.primitive_topology() != like.primitive_topology() {
        return None;
    }
    let count = of.count_vertices();
    let mut out = like.clone();
    for (attribute, first) in like.attributes() {
        let own = of.attribute(attribute.id).filter(|v| attribute.id != Mesh::ATTRIBUTE_UV_0.id && std::mem::discriminant(*v) == std::mem::discriminant(first));
        let values = match (own, first) {
            (Some(own), _) => own.clone(),
            (None, Values::Float32x2(v)) => Values::Float32x2(vec![*v.first()?; count]),
            (None, Values::Float32x3(v)) => Values::Float32x3(vec![*v.first()?; count]),
            (None, Values::Float32x4(v)) => Values::Float32x4(vec![*v.first()?; count]),
            (None, Values::Unorm8x4(v)) => Values::Unorm8x4(vec![*v.first()?; count]),
            _ => return None,
        };
        out.insert_attribute(*attribute, values);
    }
    out.insert_indices(of.indices()?.clone());
    if skinned(of) {
        let _ = out.generate_skinned_mesh_bounds();
    }
    Some(out)
}

/// A copy of the case's material that shows nothing but black. Only values change, none that the
/// choice of a program depends on.
pub(crate) fn black_copy(case: &NifMaterial) -> NifMaterial {
    let mut m = case.clone();
    m.base.base_color = Color::BLACK;
    m.base.emissive = LinearRgba::BLACK;
    m.base.reflectance = 0.0;
    m.base.metallic = 0.0;
    m.base.perceptual_roughness = 1.0;
    m.extension.env.x = 0.0;
    m
}

/// Puts the sheet behind the screen while the menus' program is missing, and takes it away.
pub(crate) fn back_screen(
    mut commands: Commands,
    pip: Res<PipBoy>,
    screen: Option<Res<PipBoyScreen>>,
    ready: Res<crate::pipboy_ready::PipBoyReady>,
    screens: Query<(Entity, &ScreenBack, Option<&SkinnedMesh>)>,
    sheets: Query<Entity, With<ScreenBackShape>>,
) {
    let up = pip.on_arm() && pip.warming.is_none() && screen.is_some_and(|s| s.on_model);
    let wanted = up && ready.status().screen_waits;
    if !wanted {
        for e in &sheets {
            commands.entity(e).despawn();
        }
    } else if sheets.is_empty() {
        for (e, back, skin) in &screens {
            let mut sheet = commands.spawn((
                ScreenBackShape, Mesh3d(back.mesh.clone()), MeshMaterial3d(back.material.clone()), Transform::IDENTITY,
                RenderLayers::layer(crate::sky::ARMS_LAYER), NoFrustumCulling, bevy::light::NotShadowCaster, ChildOf(e),
            ));
            if let Some(skin) = skin {
                sheet.insert(skin.clone());
            }
        }
        info!("pipboy: the screen stays dark until its graphics program is built");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};

    fn shape(corners: usize, case: bool) -> Mesh {
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, (0..corners).map(|i| [i as f32, 1.0, 2.0]).collect::<Vec<_>>());
        m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; corners]);
        m.insert_attribute(Mesh::ATTRIBUTE_UV_0, (0..corners).map(|i| [i as f32, 0.5]).collect::<Vec<_>>());
        if case {
            m.insert_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0f32, 0.0, 0.0, 1.0]; corners]);
            m.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; corners]);
        }
        m.insert_indices(Indices::U32((0..corners as u32).collect()));
        m
    }

    /// The sheet has the case's vertex layout and the screen's place, is there only while the
    /// program is missing on a raised device, and is black.
    #[test]
    fn a_screen_without_its_program_is_dark_and_not_a_hole() {
        let (screen, case) = (shape(6, false), shape(9, true));
        let sheet = in_layout_of(&screen, &case).expect("both are rigid");
        let layout = |m: &Mesh| m.attributes().map(|(a, v)| (a.id, v.len(), std::mem::discriminant(v))).collect::<Vec<_>>();
        assert_eq!(layout(&sheet).iter().map(|l| (l.0, l.2)).collect::<Vec<_>>(), layout(&case).iter().map(|l| (l.0, l.2)).collect::<Vec<_>>());
        assert!(layout(&sheet).iter().all(|l| l.1 == 6), "as many corners as the screen");
        let places = |m: &Mesh| m.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|v| v.as_float3()).map(<[_]>::to_vec);
        assert_eq!(places(&sheet), places(&screen));
        let mut skinned = shape(6, false);
        skinned.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, Values::Uint16x4(vec![[0; 4]; 6]));
        assert!(in_layout_of(&skinned, &case).is_none(), "a skinned screen has no place among rigid shapes");

        let mut lit = nvf_assets::nif_material::nif_material(StandardMaterial { emissive: LinearRgba::WHITE, ..default() });
        lit.extension.env = Vec4::ONE;
        let black = black_copy(&lit);
        assert_eq!((black.base.base_color, black.base.emissive, black.base.reflectance, black.extension.env.x), (Color::BLACK, LinearRgba::BLACK, 0.0, 0.0));

        let mut app = App::new();
        let ready = crate::pipboy_ready::PipBoyReady::default();
        let camera = app.world_mut().spawn_empty().id();
        app.insert_resource(ready.clone()).insert_resource(PipBoyScreen { image: Handle::default(), camera, on_model: true, pointer: None, scale: 1.0 })
            .init_resource::<PipBoy>().add_systems(Update, back_screen);
        let screen = app.world_mut().spawn(ScreenBack { mesh: Handle::default(), material: Handle::default() }).id();
        let sheets = |app: &mut App| {
            app.update();
            app.world_mut().query_filtered::<&ChildOf, With<ScreenBackShape>>().iter(app.world()).map(ChildOf::parent).collect::<Vec<_>>()
        };
        ready.set_screen_waits(true);
        assert!(sheets(&mut app).is_empty(), "the device is down");
        {
            let mut pip = app.world_mut().resource_mut::<PipBoy>();
            (pip.phase, pip.frame) = (nvf_play::pipboy::Phase::Up, nvf_play::pipboy::Frame::Device);
        }
        assert_eq!(sheets(&mut app), [screen]);
        assert_eq!(sheets(&mut app), [screen], "one sheet, however long it takes");
        ready.set_screen_waits(false);
        assert!(sheets(&mut app).is_empty(), "the menus are drawn");
    }
}
