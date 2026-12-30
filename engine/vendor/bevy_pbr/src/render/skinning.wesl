import package::render::mesh_types::SkinnedMesh;
import package::render::mesh_bindings::mesh;
import package::render::mesh_functions::matrix_from_eye;

@if(SKINNED && SKINS_USE_UNIFORM_BUFFERS)
@group(2) @binding(1) var<uniform> joint_matrices: SkinnedMesh;
@if(SKINNED && !SKINS_USE_UNIFORM_BUFFERS)
struct StorageJointMatrices {
    data: array<mat4x4<f32>>,
}
@if(SKINNED && !SKINS_USE_UNIFORM_BUFFERS)
@group(2) @binding(1) var<storage> joint_matrices: StorageJointMatrices;

/// An array of matrices specifying the joint positions from the previous frame.
///
/// This is used for motion vector computation.
///
/// If this is the first frame, or we're otherwise prevented from using data from
/// the previous frame, this is simply the same as `joint_matrices` above.
@if(SKINNED && SKINS_USE_UNIFORM_BUFFERS)
@group(2) @binding(6) var<uniform> prev_joint_matrices: SkinnedMesh;
@if(SKINNED && !SKINS_USE_UNIFORM_BUFFERS)
@group(2) @binding(6) var<storage> prev_joint_matrices: StorageJointMatrices;

/// Where the mesh's joints start in the buffer.
@if(SKINNED)
fn first_joint(instance_index: u32) -> u32 {
@if(SKINS_USE_UNIFORM_BUFFERS)
    return 0u;
@if(!SKINS_USE_UNIFORM_BUFFERS)
    return mesh[instance_index].current_skin_index;
}

/// NVForever place rest (place_rest.rs): the joints' rests, in the bottom row, stay out of
/// the vertices. Without one the row is any affine matrix's and nothing changes. Only joints
/// in a storage buffer have rests (skin.rs), so the uniform variant stays Bevy's own
/// (tools/android/skinning-check).
@if(SKINNED)
fn without_rest(skin: mat4x4<f32>) -> mat4x4<f32> {
    return mat4x4<f32>(
        vec4(skin[0].xyz, 0.0),
        vec4(skin[1].xyz, 0.0),
        vec4(skin[2].xyz, 0.0),
        skin[3]
    );
}

/// NVForever place rest: a joint's matrix from `eye`, with its rest. Taken before the
/// joints are blended: blended first, the world places would round again.
@if(SKINNED)
fn joint_from_eye(joint: mat4x4<f32>, eye: vec3<f32>) -> mat4x4<f32> {
    return matrix_from_eye(without_rest(joint), vec3(joint[0].w, joint[1].w, joint[2].w), eye);
}

@if(SKINNED)
fn skin_model(
    indexes: vec4<u32>,
    weights: vec4<f32>,
    instance_index: u32,
) -> mat4x4<f32> {
@if(SKINS_USE_UNIFORM_BUFFERS)
    return weights.x * joint_matrices.data[indexes.x]
        + weights.y * joint_matrices.data[indexes.y]
        + weights.z * joint_matrices.data[indexes.z]
        + weights.w * joint_matrices.data[indexes.w];
@if(!SKINS_USE_UNIFORM_BUFFERS)
    var skin_index = mesh[instance_index].current_skin_index;
@if(!SKINS_USE_UNIFORM_BUFFERS)
    return without_rest(weights.x * joint_matrices.data[skin_index + indexes.x]
        + weights.y * joint_matrices.data[skin_index + indexes.y]
        + weights.z * joint_matrices.data[skin_index + indexes.z]
        + weights.w * joint_matrices.data[skin_index + indexes.w]);
}

/// Returns the skinned position of a vertex with the given weights from the
/// previous frame.
///
/// This is used for motion vector computation.
@if(SKINNED)
fn skin_prev_model(
    indexes: vec4<u32>,
    weights: vec4<f32>,
    instance_index: u32,
) -> mat4x4<f32> {
@if(SKINS_USE_UNIFORM_BUFFERS)
    return weights.x * prev_joint_matrices.data[indexes.x]
        + weights.y * prev_joint_matrices.data[indexes.y]
        + weights.z * prev_joint_matrices.data[indexes.z]
        + weights.w * prev_joint_matrices.data[indexes.w];
@if(!SKINS_USE_UNIFORM_BUFFERS)
    let skin_index = mesh[instance_index].current_skin_index;
@if(!SKINS_USE_UNIFORM_BUFFERS)
    return without_rest(weights.x * prev_joint_matrices.data[skin_index + indexes.x]
        + weights.y * prev_joint_matrices.data[skin_index + indexes.y]
        + weights.z * prev_joint_matrices.data[skin_index + indexes.z]
        + weights.w * prev_joint_matrices.data[skin_index + indexes.w]);
}

/// NVForever place rest: `skin_model` from this view's `eye`.
@if(SKINNED)
fn skin_from_eye(
    indexes: vec4<u32>,
    weights: vec4<f32>,
    instance_index: u32,
    eye: vec3<f32>,
) -> mat4x4<f32> {
    let first = first_joint(instance_index);
    return weights.x * joint_from_eye(joint_matrices.data[first + indexes.x], eye)
        + weights.y * joint_from_eye(joint_matrices.data[first + indexes.y], eye)
        + weights.z * joint_from_eye(joint_matrices.data[first + indexes.z], eye)
        + weights.w * joint_from_eye(joint_matrices.data[first + indexes.w], eye);
}

/// NVForever place rest: `skin_prev_model` from the previous frame's `eye`.
@if(SKINNED)
fn skin_prev_from_eye(
    indexes: vec4<u32>,
    weights: vec4<f32>,
    instance_index: u32,
    eye: vec3<f32>,
) -> mat4x4<f32> {
    let first = first_joint(instance_index);
    return weights.x * joint_from_eye(prev_joint_matrices.data[first + indexes.x], eye)
        + weights.y * joint_from_eye(prev_joint_matrices.data[first + indexes.y], eye)
        + weights.z * joint_from_eye(prev_joint_matrices.data[first + indexes.z], eye)
        + weights.w * joint_from_eye(prev_joint_matrices.data[first + indexes.w], eye);
}

@if(SKINNED)
fn inverse_transpose_3x3m(in: mat3x3<f32>) -> mat3x3<f32> {
    let x = cross(in[1], in[2]);
    let y = cross(in[2], in[0]);
    let z = cross(in[0], in[1]);
    let det = dot(in[2], z);
    // A zero-scale joint or a vertex with no effective skin weights has no
    // inverse. Keep its normal deterministic instead of dividing by zero.
    if det == 0.0 {
        return mat3x3<f32>(
            vec3(1.0, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
            vec3(0.0, 0.0, 1.0)
        );
    }
    return mat3x3<f32>(
        x / det,
        y / det,
        z / det
    );
}

@if(SKINNED)
fn skin_normals(
    world_from_local: mat4x4<f32>,
    normal: vec3<f32>,
) -> vec3<f32> {
    let transformed = inverse_transpose_3x3m(
        mat3x3<f32>(
            world_from_local[0].xyz,
            world_from_local[1].xyz,
            world_from_local[2].xyz
        )
    ) * normal;
    // Missing/zero normals are admitted by the mesh path; normalize(0) is
    // indeterminate. This also covers a collapsed weighted skin transform.
    if all(transformed == vec3(0.0)) {
        return vec3(0.0, 0.0, 1.0);
    }
    return normalize(transformed);
}
