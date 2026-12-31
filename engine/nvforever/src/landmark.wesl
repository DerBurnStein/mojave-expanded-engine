// The pieces of a landmark (landmarks.rs): a far city drawn nearer and smaller, with its own
// haze. Bevy's standard fragment, with these changes:
//
// - the fog is that of a place on the same view ray no farther than the landmark's haze
//   distance, through the same step as every surface's, so it follows the hour and the weather;
// - a piece the fog covers wholly fades out, as the sky behind has another colour than the fog;
// - so does the group near the camera's end of its reach, where the same city's distant
//   objects stand behind it, and its foot where no distant ground is drawn below it;
// - the glow, the falloff and the vertex colours of effect shapes are the models' own
//   (nvf_assets nif_material.wesl), and what is added to the picture is added in display
//   values over the haze it stands in, in place of the frame behind.

import bevy_pbr::{
    render::forward_io::{VertexOutput, FragmentOutput},
    render::mesh_view_bindings::view,
    render::pbr_fragment::pbr_input_from_standard_material,
    render::pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    render::pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
};
@if(DISTANCE_FOG) import bevy_pbr::render::mesh_view_bindings::fog;
@if(DISTANCE_FOG) import bevy_pbr::render::mesh_view_types::FOG_MODE_ATMOSPHERIC;

// landmarks.rs `LandmarkParams`.
struct LandmarkParams {
    // xyz the ground at the middle of the group in world space, w the group's radius.
    anchor: vec4<f32>,
    // Distances of the camera from the anchor: x the group is gone, y it is whole (both 0: it
    // never goes), z in its true place up to here, w the share of the way beyond still felt.
    reach: vec4<f32>,
    // x no fog thicker than at this distance, y the height over which the group rises out of
    // the haze, z no piece is drawn farther away than this.
    haze: vec4<f32>,
    // x a fragment with less alpha is a hole, y 1 for an opaque shape (its alpha means
    // nothing), z the vertex colours (nif_material.rs `NifSurface::emissive_rule` z).
    surface: vec4<f32>,
    // rgb an unlit shape's emitted light; w 1 where the image space's Emissive Mult is left out.
    glow: vec4<f32>,
    // x 1 for a shape that is added to the picture, y 1 when it is added whatever its alpha.
    added: vec4<f32>,
    // The view-angle falloff (nif_material.wesl `falloff_opacity`).
    falloff: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> landmark: LandmarkParams;

// The group fades out from this share of itself seen through the fog to none [design].
const LAST_SEEN: f32 = 0.1;

fn display(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3(0.0)), vec3(1.0 / 2.2));
}

fn vertex_light(c: vec3<f32>) -> vec3<f32> {
    if landmark.surface.z > 1.5 {
        return pow(max(c, vec3(0.0)), vec3(2.2));
    }
    if landmark.surface.z > 0.5 {
        return select(pow((max(c, vec3(0.0)) + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
    }
    return c;
}

fn emissive_scale() -> f32 {
    @if(DISTANCE_FOG) return select(1.0, fog.bi.y, landmark.glow.w < 0.5 && fog.mode == FOG_MODE_ATMOSPHERIC && fog.bi.y > 0.0);
    @if(!DISTANCE_FOG) return 1.0;
}

// The share of the group that is there for the camera, for a fragment at height `y`
// (fnv_world landmark.rs `Landmark::drawn` is the same reckoning).
fn presence(y: f32) -> f32 {
    let way = landmark.anchor.xyz - view.world_position.xyz;
    let distance = length(way);
    var share = 1.0;
    if landmark.reach.y > landmark.reach.x {
        share = smoothstep(landmark.reach.x, landmark.reach.y, distance);
    }
    let far = landmark.reach.z;
    if distance > far && landmark.haze.y > 0.0 {
        let apparent = far + (distance - far) * landmark.reach.w;
        let spread = landmark.anchor.w / apparent;
        let drawn_at = min((distance - landmark.anchor.w) / (1.0 - spread), landmark.haze.z / (1.0 + spread));
        let ground = view.world_position.y + way.y * drawn_at / distance;
        let height = (y - ground) * apparent / drawn_at;
        // Not at once: at `far` the ground below is still drawn.
        share *= mix(1.0, smoothstep(0.0, landmark.haze.y, height), smoothstep(far, 1.3 * far, distance));
    }
    return share;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var shape = in;
    @if(VERTEX_COLORS) shape.color = vec4(vertex_light(in.color.rgb), in.color.a);
    var pbr_input = pbr_input_from_standard_material(shape, is_front);
    let cos_angle = abs(dot(normalize(pbr_input.world_normal), pbr_input.V));
    let f = landmark.falloff;
    let falloff = mix(f.w, f.z, saturate((cos_angle - f.y) / (f.x - f.y)));
    var alpha = pbr_input.material.base_color.a * falloff;
    if landmark.surface.y > 0.5 {
        alpha = 1.0;
    }
    if alpha < landmark.surface.x {
        discard;
    }
    pbr_input.material.base_color.a = 1.0;

    // The emitted light is coloured by the surface, as a NIF's is.
    let base = pbr_input.material.base_color.rgb;
    var color: vec4<f32>;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        let glow = landmark.glow.rgb;
        color = vec4(select(base, base * glow * emissive_scale(), any(glow > vec3(0.0))), 1.0);
    } else {
        pbr_input.material.emissive = vec4(pbr_input.material.emissive.rgb * emissive_scale() * base, pbr_input.material.emissive.a);
        color = apply_pbr_lighting(pbr_input);
    }

    // The haze: the fog's step is given a nearer place on the same ray.
    let way = in.world_position.xyz - view.world_position.xyz;
    let nearer = min(1.0, landmark.haze.x / max(length(way), 1.0));
    pbr_input.world_position = vec4(view.world_position.xyz + way * nearer, 1.0);
    let hazy = main_pass_post_lighting_processing(pbr_input, vec4(color.rgb, 1.0)).rgb;
    let white = main_pass_post_lighting_processing(pbr_input, vec4(1.0)).rgb;
    let black = main_pass_post_lighting_processing(pbr_input, vec4(0.0, 0.0, 0.0, 1.0)).rgb;
    let clear = max(max(white.r - black.r, white.g - black.g), white.b - black.b);
    let share = presence(in.world_position.y) * smoothstep(0.0, LAST_SEEN, clear);

    var out: FragmentOutput;
    if landmark.added.x > 0.5 {
        // The light left after the haze, as the display-value sum over the haze's own colour
        // (nif_material.wesl `add_display`, which has the frame behind for it).
        let behind = max(black, vec3(0.0));
        let left = max(hazy - black, vec3(0.0));
        let weight = share * select(saturate(alpha), falloff, landmark.added.y > 0.5);
        let sum = min(display(behind) + display(left) * weight, max(display(behind), vec3(2.0)));
        out.color = vec4(max(pow(sum, vec3(2.2)) - behind, vec3(0.0)), 0.0);
    } else {
        out.color = vec4(hazy, saturate(alpha) * share);
    }
    return out;
}
