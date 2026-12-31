// Light that goes into and through materials other than skin (NVF_SOFT_MATERIAL, under
// Physical lighting; nvf-assets soft_materials.rs picks the shapes and gives the numbers).
// Built on the skin's functions (sss.wesl): its wrap by a Gaussian on a sphere and its
// thickness from the sun's shadow map. Three kinds, told by the material:
// - NVF_SOFT_SHEET (cloth, paper, a wing): a share of the light that falls on the far side
//   leaves on this one, tinted by the picture. The side that is lit looks as before.
// - NVF_SOFT_LEAVES (a card or a crown with leaves painted on it): the same share, but the
//   leaves on it lie every way, so how much is lit from behind depends on the way between
//   the light and the viewer and not on the card's own direction.
// - NVF_SOFT_BODY (wax, marble, fruit, meat, bare hide, cactus): the light's way through the
//   material softens the turn from light to shade, each colour by its own length, and thin
//   parts let light through.
// What comes through and what the front sends back are together never more than what falls
// in, and a place in full shade gets nothing: the shadow is asked for on the far side.
//
// The numbers lie in fields of the standard material that nothing else reads on a surface
// without specular transmission (`SoftMaterial::apply`):
//   attenuation_distance   the kind
//   attenuation_color.rgb  sheet, leaves: the share a clean piece lets through;
//                          body: the diffusion length, mm
//   attenuation_color.a    sheet: the part of it that keeps to the light's direction
//   thickness              sheet, leaves: what a clean piece sends back; body: its radius, mm
//   ior                    sheet, leaves: how strongly pigment holds light back

import bevy_pbr::render::{
    mesh_view_bindings as view_bindings,
    mesh_view_types::{
        DIRECTIONAL_LIGHT_FLAGS_NVF_FAR_FADE_BIT,
        DIRECTIONAL_LIGHT_FLAGS_NVF_OUTDOOR_SUN_BIT,
        POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    },
    pbr_lighting::getDistanceAttenuation,
    pbr_types::StandardMaterial,
    shadow_sampling::sample_shadow_map_hardware,
    shadows::{
        fetch_directional_shadow,
        get_cascade_index,
        nvf_fetch_point_shadow_weighed,
        nvf_fetch_spot_shadow_weighed,
        world_to_directional_light_local,
    },
};
import bevy_render::maths::PI;
import nvforever::sss::{nvf_dir_skin_thickness_mm, nvf_skin_lobe, nvf_sss_light_radiance, nvf_sss_safe_normalize, nvf_sss_spot_attenuation};
@if(NVF_SUN_VISIBILITY) import nvforever::sun_visibility::nvf_sun_visibility;
@if(ENVIRONMENT_MAP && NVF_RTGI_VOLUME) import nvforever::rtgi_volume::nvf_rtgi_physical;
@if(ENVIRONMENT_MAP) import bevy_pbr::light_probe::environment_map::compute_radiances;
@if(ENVIRONMENT_MAP) import bevy_pbr::render::pbr_lighting::{LightingInput, LAYER_BASE};
@if(ENVIRONMENT_MAP) import bevy_pbr::render::clustered_forward::ClusterableObjectIndexRanges;

const NVF_SOFT_SHEET: f32 = 1.0;
const NVF_SOFT_LEAVES: f32 = 2.0;
const NVF_SOFT_BODY: f32 = 3.0;

// Millimetres in a game unit (sss.wesl `nvf_dir_skin_thickness_mm`).
const NVF_SOFT_MM: f32 = 14.3;
// How far a crown of leaves holds back the light that crosses all of it: half its leaf area
// index, as light in a canopy falls off by exp(-G x LAI) with G 0.5 for leaves that lie every
// way [documented: Monsi & Saeki 1953]; a desert shrub's index of 2 [design].
const NVF_SOFT_CROWN: f32 = 1.0;
// How far off a sheet, towards the light, its far side's shadow is asked for, game units: past
// a second layer of the same cloth and the map's own texels [design].
const NVF_SOFT_LIFT_MIN: f32 = 4.0;
const NVF_SOFT_LIFT_MAX: f32 = 12.0;
// The same for leaves, whose shadow is one look at the map [design].
const NVF_SOFT_LEAF_LIFT: f32 = 3.0;
// The size of a normal map's bumps, mm: light that travels farther than this under the surface
// evens them out [design].
const NVF_SOFT_BUMP_MM: f32 = 3.0;
// The widest scattering for its radius the wrap is taken for: beyond it a body is so small that
// it glows as a whole [design].
const NVF_SOFT_SIGMA_MAX: f32 = 0.6;
// Light weaker than this share of what falls in is not worth a look at a shadow map.
const NVF_SOFT_LEAST: f32 = 0.0005;

struct NvfSoft {
    kind: f32,
    // The picture's colour, as the front takes it.
    base: vec3<f32>,
    // The share of the light from behind that comes through (a body: through all of it).
    through: vec3<f32>,
    forward: f32,
    // A body's diffusion length (mm), that over its radius, and the radius (mm).
    length_mm: vec3<f32>,
    sigma: vec3<f32>,
    radius_mm: f32,
    // The shading normal, the surface's own, and the way to the viewer.
    n: vec3<f32>,
    ng: vec3<f32>,
    v: vec3<f32>,
    // A tree's crown: its middle and radius (tree.wesl); radius 0 elsewhere.
    crown: vec4<f32>,
}

// The share of light a sheet lets through where the picture has the colour `base`: `clean_t`
// where it is as light as the clean material (`clean_r`), less where pigment darkens it. Light
// that is let through passes the pigment more often than light sent back, hence the `power`
// (1.7 for dye in white cloth by Kubelka and Munk, 1 for a leaf, whose colour is its own).
// Never more than what the front does not send back.
fn nvf_soft_through(base: vec3<f32>, clean_t: vec3<f32>, clean_r: f32, power: f32) -> vec3<f32> {
    let clean = clamp(base / max(clean_r, 0.01), vec3(0.0), vec3(1.0));
    return min(clean_t * pow(clean, vec3(power)), max(vec3(1.0) - base, vec3(0.0)));
}

// A slab of a scattering material of the colour `base`, `depth_mm` thick, by the diffusion
// lengths `length_mm`: what comes through (Kubelka & Munk 1931, two fluxes: a thick piece sends
// back `base`), once more through half the pigment at its surface.
fn nvf_soft_slab(depth_mm: f32, length_mm: vec3<f32>, base: vec3<f32>) -> vec3<f32> {
    let x = exp(-vec3(depth_mm) / max(length_mm, vec3(0.01)));
    let r2 = base * base;
    let t = (vec3(1.0) - r2) * x / max(vec3(1.0) - r2 * x * x, vec3(1e-4));
    return min(t, max(vec3(1.0) - base, vec3(0.0))) * sqrt(max(base, vec3(0.0)));
}

// How the light that comes through a sheet spreads: evenly, and `forward` of it about the way
// it came. Over all ways out it sums to at most 1.
fn nvf_soft_lobe(v: vec3<f32>, l: vec3<f32>, forward: f32) -> f32 {
    let c = saturate(dot(v, -l));
    return mix(1.0, 3.0 * c * c * c * c, forward);
}

// The mean over leaves that lie every way: how much light from `l` falls on the far side of
// those the viewer at `v` sees, for each unit of light [documented: Ross 1981, the area
// scattering function of leaves of a spherical distribution]. 2/3 against the light, 0 with it.
fn nvf_soft_leaf_cloud(v: vec3<f32>, l: vec3<f32>) -> f32 {
    let c = clamp(dot(v, -l), -1.0, 1.0);
    return max((2.0 / (3.0 * PI)) * (sqrt(1.0 - c * c) + (PI - acos(c)) * c), 0.0);
}

fn nvf_soft_prepare(material: StandardMaterial, base: vec3<f32>, n: vec3<f32>, world_normal: vec3<f32>, v: vec3<f32>, crown: vec4<f32>) -> NvfSoft {
    var s: NvfSoft;
    s.kind = material.attenuation_distance;
    s.base = clamp(base, vec3(0.0), vec3(1.0));
    s.n = n;
    s.ng = nvf_sss_safe_normalize(world_normal, n);
    s.v = v;
    s.crown = crown;
    if s.kind == NVF_SOFT_BODY {
        s.length_mm = material.attenuation_color.rgb;
        s.radius_mm = max(material.thickness, 0.1);
        s.sigma = min(s.length_mm / s.radius_mm, vec3(NVF_SOFT_SIGMA_MAX));
        s.through = nvf_soft_slab(2.0 * s.radius_mm, s.length_mm, s.base);
    } else if s.kind == NVF_SOFT_SHEET || s.kind == NVF_SOFT_LEAVES {
        s.through = nvf_soft_through(s.base, material.attenuation_color.rgb, material.thickness, material.ior);
        s.forward = material.attenuation_color.a;
    }
    return s;
}

fn nvf_soft_most(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b));
}

// The skin's wrap (sss.wesl `nvf_skin_lobe`), brought to the light that falls on a ball: over
// all of it the wrap spreads the light and adds none, whatever its width.
fn nvf_soft_wrap(u: vec3<f32>, sigma: vec3<f32>) -> vec3<f32> {
    return nvf_skin_lobe(u, sigma) * exp(0.5 * sigma * sigma) / (vec3(1.0) + sigma * sigma);
}

// A body in the light of one lamp or the sun, from `l`: what its scattering adds to the front's
// diffuse light, for each unit of light. `lit` is the shadow the front took, `behind` the
// shadow of the side the light comes from, `depth_mm` the way through.
fn nvf_soft_body(s: ptr<function, NvfSoft>, l: vec3<f32>, lit: f32, behind: f32, depth_mm: f32) -> vec3<f32> {
    let ndl = dot((*s).n, l);
    let even = (*s).length_mm * (*s).length_mm / ((*s).length_mm * (*s).length_mm + vec3(NVF_SOFT_BUMP_MM * NVF_SOFT_BUMP_MM));
    let wrap = nvf_soft_wrap(mix(vec3(ndl), vec3(dot((*s).ng, l)), even), (*s).sigma);
    if ndl > 0.0 {
        return (*s).base * (wrap - vec3(ndl)) * lit;
    }
    return max((*s).base * wrap, nvf_soft_slab(depth_mm, (*s).length_mm, (*s).base) * -ndl) * behind;
}

// The way through a body by its radius alone, mm: the chord a ray to `l` cuts.
fn nvf_soft_chord_mm(s: ptr<function, NvfSoft>, l: vec3<f32>) -> f32 {
    return 2.0 * (*s).radius_mm * saturate(-dot((*s).n, l));
}

// Whether the scattering adds light on the side turned from `l` that is worth a shadow.
fn nvf_soft_dark_side(s: ptr<function, NvfSoft>, l: vec3<f32>) -> bool {
    return dot((*s).n, l) <= 0.0 && nvf_soft_most(nvf_soft_body(s, l, 1.0, 1.0, nvf_soft_chord_mm(s, l))) > NVF_SOFT_LEAST;
}

// The sun's shadow at `p` by one look at the map (the card's 2 x 2 comparison), for leaves:
// there are many, and each hides its own edge.
fn nvf_soft_sun_look(light_id: u32, p: vec3<f32>, view_z: f32) -> f32 {
    let light = &view_bindings::lights.directional_lights[light_id];
    let cascade = get_cascade_index(light_id, view_z);
    if cascade >= (*light).num_cascades {
        return 1.0;
    }
    let local = world_to_directional_light_local(light_id, cascade, vec4(p, 1.0));
    if local.w == 0.0 {
        return 1.0;
    }
    var shadow = sample_shadow_map_hardware(local.xy, local.z, i32((*light).depth_texture_base_index + cascade));
    // The last cascade's end, as fetch_directional_shadow's.
    if cascade + 1u == (*light).num_cascades && ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_NVF_FAR_FADE_BIT) != 0u {
        let far_bound = (*light).cascades[cascade].far_bound;
        let fade_start = (1.0 - (*light).cascades_overlap_proportion) * far_bound;
        shadow = mix(shadow, 1.0, saturate((-view_z - fade_start) / max(far_bound - fade_start, 1e-4)));
    }
    return shadow;
}

// What is left of the light from `l` that crossed a tree's crown to `p`.
fn nvf_soft_crown_left(crown: vec4<f32>, p: vec3<f32>, l: vec3<f32>) -> f32 {
    let from_middle = p - crown.xyz;
    let b = dot(from_middle, l);
    let disc = b * b - (dot(from_middle, from_middle) - crown.w * crown.w);
    if disc <= 0.0 {
        return 1.0;
    }
    let way = max(sqrt(disc) - b, 0.0);
    return exp(-NVF_SOFT_CROWN * way / (2.0 * crown.w));
}

// The sun and the moon. `lit` is the shadow the light loop worked out for the front, `receives`
// whether the shape takes this light's shadow map, `share` the loop's own factor on it.
fn nvf_soft_directional(s: ptr<function, NvfSoft>, light_id: u32, p: vec3<f32>, lit: f32, receives: bool, share: f32, view_z: f32, frag_coord_xy: vec2<f32>) -> vec3<f32> {
    let light = &view_bindings::lights.directional_lights[light_id];
    let l = (*light).direction_to_light.xyz;
    let ndl = dot((*s).n, l);
    var amount = vec3(0.0);
    var seen = 1.0;
    var at = p;
    if (*s).kind == NVF_SOFT_LEAVES {
        amount = (*s).through * nvf_soft_leaf_cloud((*s).v, l);
        if (*s).crown.w > 0.0 {
            // The loop took the shadow where the ray leaves the crown.
            return amount * nvf_soft_crown_left((*s).crown, p, l) * lit * (*light).color.rgb * (1.0 / PI);
        }
        if ndl > 0.0 || !receives {
            return amount * lit * (*light).color.rgb * (1.0 / PI);
        }
        if nvf_soft_most(amount) < NVF_SOFT_LEAST {
            return vec3(0.0);
        }
        at = p + l * NVF_SOFT_LEAF_LIFT;
        seen = nvf_soft_sun_look(light_id, at, view_z) * share;
    } else if (*s).kind == NVF_SOFT_SHEET {
        amount = (*s).through * (nvf_soft_lobe((*s).v, l, (*s).forward) * max(-ndl, 0.0));
        if nvf_soft_most(amount) < NVF_SOFT_LEAST {
            return vec3(0.0);
        }
        at = p + l * clamp(NVF_SOFT_LIFT_MIN / max(-ndl, 0.01), NVF_SOFT_LIFT_MIN, NVF_SOFT_LIFT_MAX);
        if receives {
            seen = fetch_directional_shadow(light_id, vec4(at, 1.0), -(*s).ng, view_z, frag_coord_xy) * share;
        }
    } else if (*s).kind == NVF_SOFT_BODY {
        if ndl > 0.0 {
            return nvf_soft_body(s, l, lit, 0.0, 0.0) * (*light).color.rgb * (1.0 / PI);
        }
        if !nvf_soft_dark_side(s, l) {
            return vec3(0.0);
        }
        var depth_mm = nvf_soft_chord_mm(s, l);
        if receives {
            let measured = nvf_dir_skin_thickness_mm(light_id, p, (*s).ng, view_z);
            if measured > 0.0 {
                // Something farther off than the body is thick is not the body.
                seen = (1.0 - smoothstep(2.0 * (*s).radius_mm, 6.0 * (*s).radius_mm, measured)) * share;
                depth_mm = max(depth_mm, measured);
            }
        }
        amount = nvf_soft_body(s, l, 0.0, 1.0, depth_mm);
    }
    if seen <= 0.0 {
        return vec3(0.0);
    }
    @if(NVF_SUN_VISIBILITY)
    if ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_NVF_OUTDOOR_SUN_BIT) != 0u {
        seen = nvf_sun_visibility(at, l, seen, view_z);
    }
    return amount * seen * (*light).color.rgb * (1.0 / PI);
}

// A lamp (`spot`: a spot light), in a world view (`is_display`). `ao` is the occlusion the
// front's light took: a body's added light takes it too, as it is partly light taken off there.
fn nvf_soft_lamp(s: ptr<function, NvfSoft>, light_id: u32, p: vec3<f32>, lit: f32, receives: bool, spot: bool, is_display: bool, ao: vec3<f32>, frag_coord_xy: vec2<f32>) -> vec3<f32> {
    let light = &view_bindings::clustered_lights.data[light_id];
    let to_light = (*light).position_radius.xyz - p;
    let d2 = dot(to_light, to_light);
    let l = to_light * inverseSqrt(max(d2, 0.0001));
    var strength = getDistanceAttenuation(d2, (*light).color_inverse_square_range.w);
    if spot {
        strength *= nvf_sss_spot_attenuation(light_id, l);
    }
    if strength <= 0.0 {
        return vec3(0.0);
    }
    let ndl = dot((*s).n, l);
    var amount = vec3(0.0);
    var lift = 0.0;
    var turned = l;
    if (*s).kind == NVF_SOFT_LEAVES {
        amount = (*s).through * nvf_soft_leaf_cloud((*s).v, l);
        lift = NVF_SOFT_LEAF_LIFT;
    } else if (*s).kind == NVF_SOFT_SHEET {
        amount = (*s).through * (nvf_soft_lobe((*s).v, l, (*s).forward) * max(-ndl, 0.0));
        lift = clamp(NVF_SOFT_LIFT_MIN / max(-ndl, 0.01), NVF_SOFT_LIFT_MIN, NVF_SOFT_LIFT_MAX);
        turned = -(*s).ng;
    } else if (*s).kind == NVF_SOFT_BODY {
        let chord = nvf_soft_chord_mm(s, l);
        amount = nvf_soft_body(s, l, 1.0, 1.0, chord) * ao;
        lift = chord / NVF_SOFT_MM + 1.5;
    }
    if nvf_soft_most(abs(amount)) < NVF_SOFT_LEAST {
        return vec3(0.0);
    }
    // The front's own shadow where the front is lit; else the far side's, not past the lamp.
    var seen = max(lit, 0.0);
    if ndl <= 0.0 && receives && ((*light).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
        let at = vec4(p + l * min(lift, 0.5 * sqrt(d2)), 1.0);
        if spot {
            seen = nvf_fetch_spot_shadow_weighed(light_id, at, turned, (*light).shadow_map_near_z, frag_coord_xy);
        } else {
            seen = nvf_fetch_point_shadow_weighed(light_id, at, turned, frag_coord_xy);
        }
    } else if ndl <= 0.0 {
        seen = 1.0;
    }
    let radiance = nvf_sss_light_radiance((*light).color_inverse_square_range.rgb, is_display, true) * strength * 1.10;
    return amount * max(seen, 0.0) * radiance;
}

// The sky's and the bounce light that comes through: `front` is the sky's diffuse light on the
// front, with the picture's colour in it, `occlusion` the front's occlusion and `sky` how much of
// the sky the front sees.
// - Among leaves it is about the same on both sides, so theirs is the front's.
// - Behind a sheet or a body it is looked up for the far side. How open that is nobody has
//   worked out: it is taken to be the more open the less this side is (a tent seen from within
//   and from without) [design]. The bounce light's volume knows the light there.
@if(ENVIRONMENT_MAP) fn nvf_soft_indirect(s: ptr<function, NvfSoft>, input: ptr<function, LightingInput>, ranges: ptr<function, ClusterableObjectIndexRanges>, front: vec3<f32>, occlusion: vec3<f32>, sky: f32) -> vec3<f32> {
    if nvf_soft_most((*s).through) < 0.004 {
        return vec3(0.0);
    }
    var light = front * (*s).through / max((*s).base, vec3(0.001));
    var open = occlusion;
    var side = (*s).n;
    var view = (*s).v;
    if (*s).kind != NVF_SOFT_LEAVES {
        side = -(*s).n;
        view = -(*s).v;
        var layer = (*input).layers[LAYER_BASE];
        layer.N = side;
        light = (*s).through * compute_radiances(layer, ranges, (*input).P, false).irradiance;
        open = vec3(1.0 - 0.5 * saturate(sky));
    }
    @if(NVF_RTGI_VOLUME)
    return nvf_rtgi_physical(light, (*s).through, open, view_bindings::view.exposure, (*input).P, side, view);
    @if(!NVF_RTGI_VOLUME)
    return light * open;
}
