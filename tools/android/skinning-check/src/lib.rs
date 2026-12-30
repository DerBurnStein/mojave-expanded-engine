//! CPU-only WESL/Naga and original math controls; no Bevy runtime, wgpu device or game.
#[cfg(test)]
#[path = "../fixtures/probe_data.rs"]
mod data;

#[cfg(test)]
mod normal_ir;

#[cfg(test)]
mod tests {
    use super::data;
    use super::normal_ir::{Buffers, DIVIDE_ZERO, NORMALIZE_ZERO, blend};
    use naga::{AddressSpace, ArraySize, ShaderStage, StorageAccess, TypeInner};
    const BASELINE: &str =
        include_str!("../fixtures/skinning_before.wesl");
    const PROPOSAL: &str =
        include_str!("../../../../engine/vendor/bevy_pbr/src/render/skinning.wesl");
    /// Its `matrix_from_eye` alone is taken: the rest needs the whole renderer's bindings.
    const MESH_FUNCTIONS: &str =
        include_str!("../../../../engine/vendor/bevy_pbr/src/render/mesh_functions.wesl");
    const EXPECTED: [[[f32; 3]; 5]; 2] = [
        [
            [-1., 2., 3.],
            [3., 2., 3.],
            [-7., 5., 5.],
            [-7., 3., 5.],
            [-3.5, 4.25, 4.5],
        ],
        [
            [2., 1., 4.5],
            [2., -3., 4.5],
            [3., 7., -3.5],
            [5., 7., -3.5],
            [4.25, 3.5, -1.5],
        ],
    ];
    fn compile(
        source: &str,
        uniform: bool,
    ) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
        compile_variant(source, uniform, Probe::Places)
    }
    fn compile_normals(source: &str, uniform: bool) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
        compile_variant(source, uniform, Probe::Normals)
    }
    /// What the probe's vertex stage calls: composing drops the functions nothing calls.
    #[derive(Clone, Copy, PartialEq)]
    enum Probe {
        Places,
        Normals,
        /// The place rests' functions (engine/vendor/README.md), which the baseline has not.
        FromEye,
    }
    fn compile_variant(source: &str, uniform: bool, probe: Probe) -> Result<(naga::Module, naga::valid::ModuleInfo), String> {
        let normals = probe == Probe::Normals;
        let normalized = source.replace("\r\n", "\n");
        let functions = MESH_FUNCTIONS.replace("\r\n", "\n");
        let from = functions.find("fn matrix_from_eye(").ok_or("matrix_from_eye")?;
        let to = from + functions[from..].find("\n}\n").ok_or("its end")? + 3;
        // The original five controls protect position skinning and its buffer ABI.
        // Keep that exact program separate from the newly live normal functions.
        let source = if normals { normalized.as_str() } else {
            normalized.split("@if(SKINNED)\nfn inverse_transpose_3x3m").next().ok_or("position prefix")?
        };
        let mut resolver = wesl::resolver::VirtualResolver::new();
        for (path, text) in [
            (
                "bevy_pbr::render::mesh_types",
                "struct SkinnedMesh { data: array<mat4x4<f32>,256>, }",
            ),
            (
                "bevy_pbr::render::mesh_bindings",
                "struct ProbeMesh { current_skin_index:u32, }\n@group(2) @binding(0) var<storage> mesh:array<ProbeMesh>;",
            ),
            ("bevy_pbr::render::mesh_functions", &functions[from..to]),
            ("bevy_pbr::render::skinning", source),
            (
                "bevy_pbr::probe",
                if normals { r#"
import bevy_pbr::render::skinning::{skin_model,skin_prev_model,skin_normals};
@vertex fn vertex(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let p=vec4(f32(index),1.0,2.0,1.0);
    let joints=vec4<u32>(0u,1u,0u,0u);
    let weights=vec4(0.25,0.75,0.0,0.0);
    let posed = skin_model(joints,weights,0u);
    let normal = skin_normals(posed, vec3(0.0,0.0,1.0));
    return 0.5*(posed*p+skin_prev_model(joints,weights,0u)*p)+vec4(normal*0.00001,0.0);
}"# } else if probe == Probe::FromEye { r#"
import bevy_pbr::render::skinning::{skin_from_eye,skin_prev_from_eye};
@vertex fn vertex(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let p=vec4(f32(index),1.0,2.0,1.0);
    let joints=vec4<u32>(0u,1u,0u,0u);
    let weights=vec4(0.25,0.75,0.0,0.0);
    let eye=vec3(3.0,4.0,5.0);
    return 0.5*(skin_from_eye(joints,weights,0u,eye)*p+skin_prev_from_eye(joints,weights,0u,eye)*p);
}"# } else { r#"
import bevy_pbr::render::skinning::{skin_model,skin_prev_model};
@vertex fn vertex(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let p=vec4(f32(index),1.0,2.0,1.0);
    let joints=vec4<u32>(0u,1u,0u,0u);
    let weights=vec4(0.25,0.75,0.0,0.0);
    return 0.5*(skin_model(joints,weights,0u)*p+skin_prev_model(joints,weights,0u)*p);
}"# },
            ),
        ] {
            resolver.add_module(
                path.parse().map_err(|e| format!("{e}"))?,
                text.to_owned().into(),
            );
        }
        let mut options = wesl::CompileOptions {
            imports: true,
            condcomp: true,
            visibility: false,
            ..Default::default()
        };
        options.features.flags.insert("SKINNED".into(), true.into());
        options
            .features
            .flags
            .insert("SKINS_USE_UNIFORM_BUFFERS".into(), uniform.into());
        let root = "bevy_pbr::probe".parse().map_err(|e| format!("{e}"))?;
        let wgsl = wesl::compile(&root, &options, &resolver)
            .map_err(|e| format!("{e}"))?
            .to_string();
        let module = naga::front::wgsl::parse_str(&wgsl).map_err(|e| e.emit_to_string(&wgsl))?;
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .map_err(|e| format!("{e}"))?;
        Ok((module, info))
    }
    #[derive(Debug, PartialEq, Eq)]
    struct Abi {
        offset: u32,
        stride: u32,
        matrix_size: u32,
        matrix_alignment: u32,
        minimum_binding: u32,
        space: AddressSpace,
        runtime_sized: bool,
    }
    fn abi(module: &naga::Module, binding: u32) -> Abi {
        let (_, global) = module
            .global_variables
            .iter()
            .find(|(_, variable)| {
                variable
                    .binding
                    .as_ref()
                    .is_some_and(|b| b.group == 2 && b.binding == binding)
            })
            .expect("exact current/previous bindings must remain live");
        let mut layout = naga::proc::Layouter::default();
        layout.update(module.to_ctx()).unwrap();
        let mut array = global.ty;
        let mut offset = 0;
        if let TypeInner::Struct { members, .. } = &module.types[array].inner {
            let last = members.last().expect("array wrapper member");
            offset = last.offset;
            array = last.ty;
        }
        let TypeInner::Array { base, stride, size } = &module.types[array].inner else {
            panic!("matrix array expected")
        };
        Abi {
            offset,
            stride: *stride,
            matrix_size: layout[*base].size,
            matrix_alignment: layout[*base].alignment * 1,
            minimum_binding: layout[global.ty].size,
            space: global.space,
            runtime_sized: *size == ArraySize::Dynamic,
        }
    }
    #[test]
    fn exact_wesl_baseline_and_proposal_validate_and_emit_spirv_for_both_buffer_modes() {
        let mut artifacts = std::collections::HashMap::new();
        for (name, source) in [("baseline", BASELINE), ("proposal", PROPOSAL)] {
            for uniform in [false, true] {
                let (module, info) = compile(source, uniform).unwrap();
                assert_eq!(module.entry_points.len(), 1);
                assert_eq!(module.entry_points[0].stage, ShaderStage::Vertex);
                let words = naga::back::spv::write_vec(
                    &module,
                    &info,
                    &Default::default(),
                    Some(&naga::back::spv::PipelineOptions {
                        shader_stage: ShaderStage::Vertex,
                        entry_point: module.entry_points[0].name.clone(),
                    }),
                )
                .expect("CPU SPIR-V generation must succeed, not driver qualification");
                assert_eq!(words[0], 0x0723_0203);
                assert!(words.len() > 5);
                artifacts.insert((name, uniform), words.clone());
                if let Some(folder) = std::env::var_os("NVF_SKIN_PROBE_ARTIFACT_DIR") {
                    let folder = std::path::PathBuf::from(folder);
                    std::fs::create_dir_all(&folder).unwrap_or_else(|error| {
                        panic!("cannot create owned artifact folder {folder:?}: {error}")
                    });
                    let mode = if uniform { "uniform" } else { "storage" };
                    let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
                    std::fs::write(folder.join(format!("{name}-{mode}.spv")), bytes).unwrap();
                }
            }
        }
        assert_eq!(artifacts[&("baseline", true)], artifacts[&("proposal", true)]);
        assert_ne!(artifacts[&("baseline", false)], artifacts[&("proposal", false)]);
    }
    #[test]
    fn exact_current_previous_binding_layouts_match_at_offset_zero_and_matrix_stride_64() {
        for uniform in [false, true] {
            let (baseline, _) = compile(BASELINE, uniform).unwrap();
            let (proposal, _) = compile(PROPOSAL, uniform).unwrap();
            for binding in [1, 6] {
                let a = abi(&baseline, binding);
                let b = abi(&proposal, binding);
                assert_eq!(a, b);
                assert_eq!(
                    (b.offset, b.stride, b.matrix_size, b.matrix_alignment),
                    (0, 64, 64, 16)
                );
                assert_eq!(b.runtime_sized, !uniform);
                assert_eq!(b.minimum_binding, if uniform { 256 * 64 } else { 64 });
                assert_eq!(
                    b.space,
                    if uniform {
                        AddressSpace::Uniform
                    } else {
                        AddressSpace::Storage {
                            access: StorageAccess::LOAD,
                        }
                    }
                );
            }
        }
    }
    #[test]
    fn abi_control_detects_a_real_struct_offset_change_and_validator_rejects_bad_member_access() {
        // Git checkouts can use CRLF. The mutation control must change syntax,
        // independently of the production source's line-ending convention.
        let proposal = PROPOSAL.replace("\r\n", "\n");
        let shifted = proposal.replacen(
            "struct StorageJointMatrices {\n    data:",
            "struct StorageJointMatrices {\n    padding: vec4<f32>,\n    data:",
            1,
        );
        assert_ne!(shifted, proposal);
        let (baseline, _) = compile(BASELINE, false).unwrap();
        let (shifted, _) = compile(&shifted, false).unwrap();
        for binding in [1, 6] {
            assert_ne!(abi(&baseline, binding), abi(&shifted, binding));
            assert_eq!(abi(&shifted, binding).offset, 16);
        }
        let invalid = PROPOSAL.replace("joint_matrices.data[", "joint_matrices.no_such_member[");
        assert_ne!(invalid, PROPOSAL);
        assert!(
            compile(&invalid, false).is_err(),
            "WESL/Naga validation must actually inspect the module"
        );
    }
    #[test]
    fn two_joint_two_pose_morph_geometry_matches_handwritten_positions_for_five_instances() {
        assert!(data::INDICES.iter().all(|&i| i < data::POINTS.len() as u32));
        assert_eq!(data::INDICES.len(), 12);
        for weight in data::WEIGHTS {
            assert!(weight.iter().all(|&w| w >= 0.0 && w <= 1.0));
            assert_eq!(weight.into_iter().sum::<f32>(), 1.0);
        }
        for (frame, expected) in EXPECTED.iter().enumerate() {
            let actual = data::cpu_positions(frame);
            for instance in 0..5 {
                for (actual, expected) in actual.iter().zip(expected) {
                    for axis in 0..3 {
                        let offset = if axis == 0 {
                            instance as f32 * 24.0
                        } else {
                            0.0
                        };
                        assert!((actual[axis] + offset - (expected[axis] + offset)).abs() < 0.0001);
                        assert!(actual[axis].is_finite());
                    }
                }
            }
        }
        assert_eq!(data::morph_weight(0), 0.0);
        assert_eq!(data::morph_weight(1), 0.5);
        assert_ne!(data::cpu_positions(0), data::cpu_positions(1));
    }
    #[test]
    fn current_previous_matrix_bytes_roundtrip_all_columns_at_noncontiguous_skin_offsets() {
        let offsets = [0usize, 4, 12, 20, 28];
        let pack = |frame| {
            let mut columns = vec![[0.0f32; 16]; 32];
            for (instance, offset) in offsets.iter().enumerate() {
                for (joint, mut matrix) in data::joint_columns(frame).into_iter().enumerate() {
                    matrix[12] += instance as f32 * 24.0;
                    columns[offset + joint] = matrix;
                }
            }
            columns
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let previous = pack(0);
        let current = pack(1);
        assert_ne!(previous, current);
        assert_eq!((previous.len(), current.len()), (32 * 64, 32 * 64));
        for (frame, bytes) in [(0, &previous), (1, &current)] {
            for (instance, offset) in offsets.iter().enumerate() {
                for (joint, matrix) in data::joint_columns(frame).iter().enumerate() {
                    for col in 0..4 {
                        for row in 0..4 {
                            let at = (offset + joint) * 64 + col * 16 + row * 4;
                            let actual = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                            let expected = matrix[col * 4 + row]
                                + if col == 3 && row == 0 {
                                    instance as f32 * 24.0
                                } else {
                                    0.0
                                };
                            assert_eq!(actual, expected);
                        }
                    }
                }
            }
        }
    }
    /// Two made-up joints far from the origin, each with what f32 dropped of its place in the
    /// bottom row (skin.rs), behind three others of the buffer.
    const FAR: [[f32; 3]; 2] = [[700_000.0625, -650_000.0, 9_000.5], [700_001.0, -650_002.0625, 9_004.0]];
    const RESTS: [[f32; 3]; 2] = [[0.0213, -0.0301, 0.0004], [-0.0127, 0.0255, -0.0003]];
    fn far_joints(rests: [[f32; 3]; 2]) -> Vec<[[f32; 4]; 4]> {
        let joint = |i: usize| {
            let ([x, y, z], [a, b, c]) = (FAR[i], rests[i]);
            [[0.0, 1.0, 0.0, a], [-1.0, 0.0, 0.0, b], [0.0, 0.0, 1.0, c], [x, y, z, 1.0]]
        };
        vec![[[f32::NAN; 4]; 4]; 3].into_iter().chain([joint(0), joint(1)]).collect()
    }
    const JOINTS: [u32; 4] = [0, 1, 0, 0];
    const WEIGHTS: [f32; 4] = [0.25, 0.75, 0.0, 0.0];
    /// Place rests: with one or without, the world matrix a vertex gets is bit for bit what the
    /// shader before made of the joints without one. That shader would draw a rest.
    #[test]
    fn a_joints_place_rest_never_reaches_the_world_matrix_which_the_old_shader_would_let_it() {
        let (before, _) = compile(BASELINE, false).unwrap();
        let (after, _) = compile(PROPOSAL, false).unwrap();
        for name in ["skin_model", "skin_prev_model"] {
            // The other buffer holds nothing to read: each function reads its own.
            let buffers = |joints| {
                let (current, previous) = if name == "skin_model" { (joints, Vec::new()) } else { (Vec::new(), joints) };
                Buffers { skin_index: 3, joints: current, previous_joints: previous }
            };
            let bits = |m: [[f32; 4]; 4]| m.map(|c| c.map(f32::to_bits));
            let (plain, rested) = (buffers(far_joints([[0.0; 3]; 2])), buffers(far_joints(RESTS)));
            let expected = blend(&before, name, &plain, JOINTS, WEIGHTS, None).unwrap();
            assert_eq!(expected.map(|c| c[3]), [0.0, 0.0, 0.0, 1.0]);
            for given in [&plain, &rested] {
                assert_eq!(bits(blend(&after, name, given, JOINTS, WEIGHTS, None).unwrap()), bits(expected), "{name}");
            }
            assert_ne!(blend(&before, name, &rested, JOINTS, WEIGHTS, None).unwrap().map(|c| c[3]), [0.0, 0.0, 0.0, 1.0]);
        }
    }
    /// Place rests: from the eye a vertex's place is exact to a thousandth where the world place
    /// steps by a sixteenth, in both buffer modes; in the uniform one joints have no rest, and
    /// it is the world place less the eye.
    #[test]
    fn from_the_eye_a_far_joint_keeps_what_its_world_place_dropped() {
        const EYE: [f32; 3] = [700_010.5, -650_003.0, 9_001.25];
        for uniform in [false, true] {
            let (module, _) = compile_variant(PROPOSAL, uniform, Probe::FromEye).unwrap();
            for name in ["skin_from_eye", "skin_prev_from_eye"] {
                let rests = if uniform { [[0.0; 3]; 2] } else { RESTS };
                // A uniform binding starts at the mesh's own joints.
                let joints: Vec<_> = far_joints(rests).into_iter().skip(if uniform { 3 } else { 0 }).collect();
                let (current, previous) = if name == "skin_from_eye" { (joints, Vec::new()) } else { (Vec::new(), joints) };
                let buffers = Buffers { skin_index: 3, joints: current, previous_joints: previous };
                let matrix = blend(&module, name, &buffers, JOINTS, WEIGHTS, Some(EYE)).unwrap();
                assert_eq!(matrix.map(|c| c[3]), [0.0, 0.0, 0.0, 1.0], "{name}");
                assert_eq!([matrix[0], matrix[1], matrix[2]].map(|c| [c[0], c[1], c[2]]), [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
                for axis in 0..3 {
                    let exact: f64 = (0..2)
                        .map(|i| f64::from(WEIGHTS[i]) * (f64::from(FAR[i][axis]) + f64::from(rests[i][axis]) - f64::from(EYE[axis])))
                        .sum();
                    assert!((f64::from(matrix[3][axis]) - exact).abs() < 0.001, "{name}, axis {axis}: {} for {exact}", matrix[3][axis]);
                }
            }
        }
    }
    fn affine(columns: [[f32;3];3]) -> [[f32;4];4] {
        [
            [columns[0][0],columns[0][1],columns[0][2],0.0],
            [columns[1][0],columns[1][1],columns[1][2],0.0],
            [columns[2][0],columns[2][1],columns[2][2],0.0],
            [7.0,8.0,9.0,1.0],
        ]
    }
    #[test]
    fn actual_wesl_ir_singular_and_zero_normals_are_defined_after_guard_only() {
        for uniform in [false,true] {
            let (before,_) = compile_normals(BASELINE,uniform).unwrap();
            let (after,_) = compile_normals(PROPOSAL,uniform).unwrap();
            for (matrix,normal,expected,expected_error) in [
                ([[0.0;4];4],[0.0,0.0,1.0],[0.0,0.0,1.0],DIVIDE_ZERO),
                (affine([[0.0,0.0,0.0],[0.0,2.0,0.0],[0.0,0.0,3.0]]),[1.0,0.0,0.0],[1.0,0.0,0.0],DIVIDE_ZERO),
                (affine([[0.0,0.0,0.0],[0.0,0.0,0.0],[0.0,0.0,2.0]]),[0.0,1.0,0.0],[0.0,1.0,0.0],DIVIDE_ZERO),
                (affine([[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]]),[0.0,0.0,0.0],[0.0,0.0,1.0],NORMALIZE_ZERO),
            ] {
                assert_eq!(super::normal_ir::normal(&before,matrix,normal).unwrap_err(),expected_error,
                    "old shader must hit this arithmetic hazard; unsupported IR never satisfies a negative");
                let actual=super::normal_ir::normal(&after,matrix,normal).unwrap();
                assert_eq!(actual,expected);
                assert!(actual.into_iter().all(f32::is_finite));
            }
        }
    }
    #[test]
    fn actual_wesl_ir_nondegenerate_rotation_nonuniform_mirror_and_tiny_scale_keep_normals() {
        let root13=13.0_f32.sqrt();
        for uniform in [false,true] {
            let (before,_) = compile_normals(BASELINE,uniform).unwrap();
            let (after,_) = compile_normals(PROPOSAL,uniform).unwrap();
            for (columns,normal,expected) in [
                ([[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]],[0.0,0.0,1.0],[0.0,0.0,1.0]),
                ([[0.0,1.0,0.0],[-1.0,0.0,0.0],[0.0,0.0,1.0]],[1.0,0.0,0.0],[0.0,1.0,0.0]),
                ([[2.0,0.0,0.0],[0.0,3.0,0.0],[0.0,0.0,4.0]],[1.0,1.0,0.0],[3.0/root13,2.0/root13,0.0]),
                ([[-2.0,0.0,0.0],[0.0,3.0,0.0],[0.0,0.0,4.0]],[1.0,0.0,0.0],[-1.0,0.0,0.0]),
                ([[0.0000000001,0.0,0.0],[0.0,2.0,0.0],[0.0,0.0,3.0]],[1.0,0.0,0.0],[1.0,0.0,0.0]),
            ] {
                let a=super::normal_ir::normal(&before,affine(columns),normal).unwrap();
                let b=super::normal_ir::normal(&after,affine(columns),normal).unwrap();
                assert_eq!(a.map(f32::to_bits),b.map(f32::to_bits),"ordinary shader arithmetic must remain exact in this CPU evaluator");
                for axis in 0..3 { assert!((b[axis]-expected[axis]).abs()<0.00001); }
            }
        }
    }
    #[test]
    fn actual_ir_negative_controls_detect_either_removed_guard_without_gpu() {
        let det_start=PROPOSAL.find("    if det == 0.0 {").unwrap();
        let det_end=det_start+PROPOSAL[det_start..].find("\n    }").unwrap()+6;
        let missing_det=format!("{}{}",&PROPOSAL[..det_start],&PROPOSAL[det_end..]);
        let zero_start=PROPOSAL.find("    if all(transformed == vec3(0.0)) {").unwrap();
        let zero_end=zero_start+PROPOSAL[zero_start..].find("\n    }").unwrap()+6;
        let missing_zero=format!("{}{}",&PROPOSAL[..zero_start],&PROPOSAL[zero_end..]);
        for uniform in [false,true] {
            let (missing_det,_) = compile_normals(&missing_det,uniform).unwrap();
            assert_eq!(super::normal_ir::normal(&missing_det,[[0.0;4];4],[0.0,0.0,1.0]).unwrap_err(),DIVIDE_ZERO);
            let (missing_zero,_) = compile_normals(&missing_zero,uniform).unwrap();
            assert_eq!(super::normal_ir::normal(&missing_zero,affine([[1.0,0.0,0.0],[0.0,1.0,0.0],[0.0,0.0,1.0]]),[0.0;3]).unwrap_err(),NORMALIZE_ZERO);
        }
    }

    #[test]
    fn exact_guarded_normal_shader_emits_spirv_in_storage_and_uniform_modes() {
        for uniform in [false,true] {
            let (module,info) = compile_normals(PROPOSAL,uniform).unwrap();
            let words=naga::back::spv::write_vec(&module,&info,&Default::default(),Some(&naga::back::spv::PipelineOptions {
                shader_stage: ShaderStage::Vertex,entry_point: module.entry_points[0].name.clone(),
            })).unwrap();
            assert_eq!(words[0],0x0723_0203);
            assert!(words.len()>5);
        }
    }
}
