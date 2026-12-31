//! Ask for the drawing programs of people before the people who need them come into view.
//!
//! A person's skin, hair, eyes and clothes have programs of their own, each made in 4 to 10 s on
//! a first start, and a thing whose program is not made is not drawn. The loading screen makes
//! those of the people who stand in the loaded cells. The ones who come later need the same ones
//! but for two things that nothing on the screen may have had: skin with holes (`MAY_DISCARD`: a
//! raider's arms were missing for 6 s [observed: worker 36's cold starts, 2026-12-31]) and the fade
//! of the draw distance (`VISIBILITY_RANGE_DITHER`: five more programs, 5 s after the screen came
//! down).
//!
//! With `NVF_PEOPLE_AHEAD=1` (read at the start, off by default) the first shape of each kind asks
//! for all of its kind: with holes and without them where it is skin, with the fade and without it,
//! and as it is drawn on the other side of a door. The requests go to the same specializers as
//! `door_prewarm.rs`'s and only the pipeline cache knows of them. A loading screen waits for them as
//! for its own, so a first start takes longer; with the programs of an earlier run nothing does.

use crate::door_prewarm::{keys_as, room_views, Job, Shape};
use bevy::{
    camera::visibility::VisibilityRange,
    light::NotShadowCaster,
    material::key::{ErasedMaterialPipelineKey, ErasedMeshPipelineKey},
    mesh::skinning::SkinnedMesh,
    pbr::{LightKeyCache, MeshPipelineKey as Key, PreparedMaterial, ViewKeyCache, ViewKeyPrepassCache},
    prelude::*,
    render::{erased_render_asset::ErasedRenderAssets, mesh::RenderMesh, render_asset::RenderAssets, view::RetainedViewEntity, Extract, ExtractSchedule, Render, RenderApp, RenderSystems},
};
use nvf_assets::{nif_material::NifSurface, NifMaterial};
use nvf_play::PlayerCamera;
use std::{any::TypeId, collections::HashSet};

/// The environment variable that switches it on.
pub const PEOPLE_AHEAD_ENV: &str = "NVF_PEOPLE_AHEAD";

/// Frames a shape's mesh and material may take to reach the renderer before it is let go: the next
/// one of its kind asks then [design].
const ATTEMPTS: u16 = 600;

/// Shapes looked at a frame: a town's people come in at once [design].
const A_FRAME: usize = 64;

pub struct PeoplePrewarmPlugin;

impl Plugin for PeoplePrewarmPlugin {
    fn build(&self, app: &mut App) {
        if !std::env::var(PEOPLE_AHEAD_ENV).is_ok_and(|v| v.trim() == "1") {
            return;
        }
        info!("people prewarm: the first person of a kind asks for all programs of that kind ({PEOPLE_AHEAD_ENV}=1)");
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .init_resource::<People>()
                .add_systems(ExtractSchedule, notice)
                .add_systems(Render, submit.in_set(RenderSystems::Queue).run_if(|people: Res<People>| !people.waiting.is_empty()));
        }
    }
}

#[derive(Resource, Default)]
struct People {
    camera: Option<Entity>,
    /// Shapes of people whose kind is not known yet, whether each is skin, and how often it was
    /// looked at.
    waiting: Vec<(Shape, bool, u16)>,
    /// The programs asked for, by what decides them, so that the second person asks for nothing.
    asked: HashSet<(bool, ErasedMaterialPipelineKey, bevy::mesh::MeshVertexBufferLayoutRef)>,
}

/// Whether a surface is a part of a person, and whether it is bare skin; `None` for the player's
/// own hands and body, which are drawn from the start.
fn part_of_a_person(surface: &NifSurface) -> Option<bool> {
    let skin = surface.skin || surface.facegen_offset.is_some();
    (!surface.first_person && (skin || surface.hair || surface.eye || surface.outfit_kind > 0.5)).then_some(skin)
}

type New<'w, 's> = Query<
    'w,
    's,
    (&'static Mesh3d, &'static MeshMaterial3d<NifMaterial>, Has<SkinnedMesh>, Option<&'static VisibilityRange>, Has<NotShadowCaster>),
    Added<MeshMaterial3d<NifMaterial>>,
>;

fn notice(new: Extract<New>, materials: Extract<Res<Assets<NifMaterial>>>, cameras: Extract<Query<Entity, With<PlayerCamera>>>, mut people: ResMut<People>) {
    people.camera = cameras.single().ok();
    for (mesh, material, skinned, range, no_shadow) in &new {
        let Some(skin) = materials.get(&material.0).and_then(|m| part_of_a_person(&m.extension)) else { continue };
        let dither = range.is_some_and(|r| !r.is_abrupt());
        people.waiting.push((Shape { mesh: mesh.id(), material: material.id(), skinned, dither, shadow: !no_shadow }, skin, 0));
    }
}

/// How a shape of a person may be drawn, itself first: skin with holes and without, both with the
/// fade of the draw distance and without it.
fn ways(alpha: AlphaMode, skin: bool, dither: bool) -> impl Iterator<Item = (AlphaMode, bool)> {
    let other = match alpha {
        AlphaMode::Opaque if skin => Some(AlphaMode::Mask(0.5)),
        AlphaMode::Mask(_) if skin => Some(AlphaMode::Opaque),
        _ => None,
    };
    [Some(alpha), other].into_iter().flatten().flat_map(move |a| [(a, dither), (a, !dither)])
}

/// The views to ask for: the player's as it is with every way, and that of the other side of a door,
/// where the outdoor haze is off or on, with the shape as it stands near by.
fn views(view: Key, haze: bool, bounce: bool) -> Vec<(Key, bool)> {
    let mut all = vec![(view, true)];
    if view.contains(Key::NVF_AERIAL_LUT) {
        all.extend(room_views(view - Key::NVF_AERIAL_LUT, bounce).map(|v| (v, false)));
    } else if haze {
        all.push(((view - Key::NVF_RTGI_VOLUME) | Key::NVF_AERIAL_LUT, false));
    }
    all
}

fn submit(world: &mut World, mut seen: Local<(bool, bool)>) {
    world.resource_scope(|world, mut people: Mut<People>| {
        let people = &mut *people;
        let Some(camera) = people.camera else { return };
        let view_id = RetainedViewEntity::new(camera.into(), None, 0);
        let Some(&view) = world.resource::<ViewKeyCache>().get(&view_id) else { return };
        // Which kinds of view this run has: outdoor haze, a room's bounce light.
        seen.0 |= view.contains(Key::NVF_AERIAL_LUT);
        seen.1 |= view.contains(Key::NVF_RTGI_VOLUME);
        let prepass = world.resource::<ViewKeyPrepassCache>().get(&view_id).copied();
        let sun = world.resource::<LightKeyCache>().values().any(|k| k.contains(Key::VIEW_PROJECTION_ORTHOGRAPHIC));
        let views = views(view, seen.0, seen.1);
        let mut jobs = Vec::new();
        {
            let meshes = world.resource::<RenderAssets<RenderMesh>>();
            let materials = world.resource::<ErasedRenderAssets<PreparedMaterial>>();
            let mut looked = 0;
            let asked = &mut people.asked;
            people.waiting.retain_mut(|(shape, skin, tries)| {
                if looked == A_FRAME {
                    return true;
                }
                looked += 1;
                let (Some(mesh), Some(mat)) = (meshes.get(shape.mesh), materials.get(shape.material)) else {
                    *tries += 1;
                    return *tries < ATTEMPTS;
                };
                let mesh_key = Key::from_bits_retain(mesh.key_bits.bits());
                for (alpha, dither) in ways(mat.properties.alpha_mode, *skin, shape.dither) {
                    for &(view, every_way) in &views {
                        if dither && !every_way {
                            continue;
                        }
                        let made = keys_as(Shape { dither, ..*shape }, mesh_key, &mat.properties, alpha, view, prepass, sun);
                        for (pass, key) in made.into_iter().enumerate() {
                            let Some(key) = key else { continue };
                            let key = ErasedMaterialPipelineKey {
                                type_id: TypeId::of::<NifMaterial>(),
                                mesh_key: ErasedMeshPipelineKey::new(key),
                                material_key: mat.properties.material_key.clone(),
                            };
                            if asked.insert((pass != 0, key.clone(), mesh.layout.clone())) {
                                jobs.push(Job { key, layout: mesh.layout.clone(), properties: mat.properties.clone(), depth: pass != 0 });
                            }
                        }
                    }
                }
                false
            });
        }
        if !jobs.is_empty() {
            let mut count = [0usize; 3];
            for job in jobs {
                let depth = job.depth;
                count[if job.ask(world).is_ok() { usize::from(depth) } else { 2 }] += 1;
            }
            info!("people prewarm: {} material, {} depth/shadow keys requested, {} not to be had, {} shapes waiting", count[0], count[1], count[2], people.waiting.len());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_asks_for_its_kind_with_holes_and_without() {
        let all: Vec<_> = ways(AlphaMode::Opaque, true, false).collect();
        assert_eq!(all, [(AlphaMode::Opaque, false), (AlphaMode::Opaque, true), (AlphaMode::Mask(0.5), false), (AlphaMode::Mask(0.5), true)]);
        let all: Vec<_> = ways(AlphaMode::Mask(0.3), true, true).collect();
        assert_eq!(all, [(AlphaMode::Mask(0.3), true), (AlphaMode::Mask(0.3), false), (AlphaMode::Opaque, true), (AlphaMode::Opaque, false)]);
        assert_eq!(ways(AlphaMode::Opaque, false, false).count(), 2, "clothes and hair keep their own");
        assert_eq!(ways(AlphaMode::Blend, true, false).count(), 2);
    }

    #[test]
    fn the_other_side_of_a_door_is_asked_for_too() {
        let outside = Key::DEPTH_PREPASS | Key::NVF_AERIAL_LUT;
        let room = Key::DEPTH_PREPASS;
        assert_eq!(views(outside, true, false), [(outside, true), (room, false)]);
        assert_eq!(views(outside, true, true), [(outside, true), (room, false), (room | Key::NVF_RTGI_VOLUME, false)]);
        assert_eq!(views(room | Key::NVF_RTGI_VOLUME, true, true), [(room | Key::NVF_RTGI_VOLUME, true), (outside, false)]);
        assert_eq!(views(room, false, false), [(room, true)], "a run that has not been outdoors: nothing known of the haze");
    }

    #[test]
    fn only_people_and_not_the_players_own_hands() {
        let surface = |f: fn(&mut NifSurface)| {
            let mut s = NifSurface::default();
            f(&mut s);
            part_of_a_person(&s)
        };
        assert_eq!(surface(|_| ()), None, "a wall");
        assert_eq!(surface(|s| s.skin = true), Some(true));
        assert_eq!(surface(|s| s.hair = true), Some(false));
        assert_eq!(surface(|s| s.eye = true), Some(false));
        assert_eq!(surface(|s| s.outfit_kind = 1.0), Some(false));
        assert_eq!(surface(|s| (s.skin, s.first_person) = (true, true)), None);
    }

    /// The raider's arms: the key that is asked for from a body without holes is the one of a body
    /// that has them.
    #[test]
    fn the_program_of_skin_with_holes_is_asked_for_by_skin_without() {
        let view = Key::DEPTH_PREPASS | Key::MOTION_VECTOR_PREPASS | Key::NVF_AERIAL_LUT;
        let shape = Shape { mesh: default(), material: default(), skinned: true, dither: false, shadow: true };
        let material = |alpha_mode| bevy::material::MaterialProperties {
            alpha_mode,
            mesh_pipeline_key_bits: ErasedMeshPipelineKey::new(Key::NONE),
            prepass_enabled: true,
            shadows_enabled: true,
            ..default()
        };
        let raider = material(AlphaMode::Mask(0.5));
        let wanted = keys_as(shape, Key::NONE, &raider, raider.alpha_mode, view, Some(Key::DEPTH_PREPASS), true);
        let townsman = material(AlphaMode::Opaque);
        let asked: Vec<_> = ways(townsman.alpha_mode, true, false)
            .map(|(alpha, dither)| keys_as(Shape { dither, ..shape }, Key::NONE, &townsman, alpha, view, Some(Key::DEPTH_PREPASS), true))
            .collect();
        assert!(asked.contains(&wanted) && asked[0] != wanted);
        assert!(wanted[0].unwrap().contains(Key::MAY_DISCARD | Key::NVF_AERIAL_LUT));
    }
}
