//! Authored programs exercising the real address directory on the GPU.
use super::host::{Dispatch, Host, Root, View};
use super::*;
use crate::native::{ComputeIo, ResourceType, RootParam, StageIo, UsedResource};

#[derive(Clone, Copy, Debug)]
enum Load {
    Buffer,
    GlobalRoot,
    Global,
    Scalar,
}

fn root_load(kind: Load, count: u32, offset: u32) -> HostShader {
    let mut words = vec![
        0x8701_FF01u32,
        0xff, // s_and_b32 s1, s1, 0xff
        0xF408_0100,
        0xFA00_0000, // s_load_dwordx4 s[4:7], s[0:1], 0
        0xF404_0200,
        0xFA00_0010, // s_load_dwordx2 s[8:9], s[0:1], 16
        0xF404_0300,
        0xFA00_0018, // s_load_dwordx2 s[12:13], s[0:1], 24
        0xBE8A_03C1, // s_mov_b32 s10, -1
        0xBE8B_03FF,
        0x1101_4fac, // s_mov_b32 s11, raw descriptor flags
        0xBE8E_03C1, // s_mov_b32 s14, -1
        0xBE8F_03FF,
        0x1101_4fac, // s_mov_b32 s15, raw descriptor flags
        0x7E02_0204, // v_mov_b32 v1, s4
        0x7E04_0205, // v_mov_b32 v2, s5
    ];
    let opcode = [0, 0x30, 0x34, 0x3c, 0x38][count as usize] << 16;
    match kind {
        Load::Buffer => words.extend([0xE000_1000 | opcode, 0x8002_0401]),
        Load::GlobalRoot => words.extend([0x7E02_02FF, offset, 0xDC00_8000 | opcode, 0x0408_0001]),
        Load::Global => words.extend([0xDC00_8000 | opcode, 0x047D_0001]),
        Load::Scalar => {
            let base = 2;
            let offset = 0;
            let opcode = count.trailing_zeros() << 18;
            words.extend([0xF400_0400 | opcode | base, (125 << 25) | offset]);
            for k in 0..count {
                words.push(0x7E00_0200 | ((4 + k) << 17) | (16 + k));
            }
        }
    }
    words.extend([0xE040_0000 | opcode, 0x8003_0400, 0xBF81_0000]);
    let param = |root, user_data, sgprs, slot| RootParam {
        root,
        user_data,
        sgprs,
        slot,
        table_offset_dwords: 0,
        base_register: 0,
    };
    let used = |kind, user_data, slot| UsedResource {
        kind,
        root: RootType::Descriptor,
        user_data,
        slot,
        table_offset_dwords: 0,
        lower_bound: 0,
        stride: 1,
        dwords: 4,
    };
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
        layout: vec![
            param(RootType::Constants, 16, 4, 0),
            param(RootType::Descriptor, 20, 2, 1),
            param(RootType::Descriptor, 22, 2, 2),
        ],
        used: vec![
            used(ResourceType::Srv, 20, 1),
            used(ResourceType::Uav, 22, 2),
        ],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 2 << 1,
            threads: [1, 1, 1],
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = crate::spill::build(&native).unwrap();
    let st = crate::structure::structure(&p).unwrap();
    let io = crate::io::raise(&p, &native).unwrap();
    let res = crate::resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let bytes = crate::dxbc::build(&[]);
    let container = Container::parse(&bytes).unwrap();
    let was = shader::TEST_VIEW_ADDRS.replace(Some(true));
    let result = emit(&container, &native, &p, &st, &io, &res);
    shader::TEST_VIEW_ADDRS.set(was);
    let shader = result.unwrap();
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        v.validate(&mut shader.dxil.clone()).unwrap();
    }
    shader
}

#[test]
fn a_root_load_crosses_separately_mapped_pages() {
    check_kind(Load::Buffer);
}
#[test]
fn a_global_root_load_crosses_separately_mapped_pages() {
    check_kind(Load::GlobalRoot);
}
#[test]
fn a_global_load_crosses_separately_mapped_pages() {
    check_kind(Load::Global);
}
#[test]
fn a_scalar_load_crosses_separately_mapped_pages() {
    check_kind(Load::Scalar);
}

fn check_kind(kind: Load) {
    for (count, offset) in [(2, 65532), (3, 65528), (4, 65524), (4, 65520), (4, 65536)] {
        if count == 3 && matches!(kind, Load::Scalar) {
            continue;
        }
        check_load(kind, count, offset);
    }
}

fn check_load(kind: Load, count: u32, offset: u32) {
    let shader = root_load(kind, count, offset);
    let _one = valu_tests::ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Ok(host) = Host::new(false) else { return };
    let (root, pso) = host.compute_pipeline(&shader).unwrap();
    const BASE: u64 = 0x1_ffff_0000;
    const OUTPUT: u64 = BASE + 0x40000;
    let mut directory = vec![0; ((OUTPUT >> 16) as usize + 1) * 2];
    // Each adjacent title page lives in a different GPU buffer, with unrelated
    // padding after it. A read must not continue into that padding.
    directory[(BASE >> 16) as usize * 2] = 1;
    directory[((BASE >> 16) as usize + 1) * 2] = 2;
    directory[(OUTPUT >> 16) as usize * 2] = 3;
    let mut first = vec![0xdead_beef; 32768];
    let mut second = vec![0x1234_5678; 32768];
    directory[(BASE >> 16) as usize * 2 + 1] = 128;
    directory[((BASE >> 16) as usize + 1) * 2 + 1] = 256;
    let expected = [11, 17, 23, 29, 31, 37, 41, 43];
    first[16412..16416].copy_from_slice(&expected[..4]);
    second[64..68].copy_from_slice(&expected[4..]);
    const ROOT_HIGH: u32 = shader::USER_ROOT_ADDRESS + 1;
    let mut constants = vec![0; shader.user_data_dwords() as usize];
    for u in &shader.user_data {
        constants[u.index as usize] = match (u.root, u.slot) {
            (RootType::Constants, _) if matches!(kind, Load::Global | Load::Scalar) => {
                if u.dword == 0 {
                    (BASE + u64::from(offset)) as u32
                } else {
                    ((BASE + u64::from(offset)) >> 32) as u32
                }
            }
            (RootType::Constants, _) => offset,
            (RootType::Other(shader::USER_MEMORY_BASE), _) => 0,
            (RootType::Other(shader::USER_ROOT_ADDRESS), 1) => BASE as u32,
            (RootType::Other(ROOT_HIGH), 1) => (BASE >> 32) as u32,
            (RootType::Other(shader::USER_ROOT_ADDRESS), 2) => OUTPUT as u32,
            (RootType::Other(ROOT_HIGH), 2) => (OUTPUT >> 32) as u32,
            _ => 0,
        };
    }
    let mut roots = vec![(0, Root::Constants(constants))];
    let mut views = shader
        .root_srvs
        .iter()
        .map(|&s| (s, true))
        .chain(shader.root_uavs.iter().map(|&s| (s, false)))
        .collect::<Vec<_>>();
    views.sort_unstable();
    for (i, &(slot, srv)) in views.iter().enumerate() {
        roots.push((
            i as u32 + 1,
            if srv && slot == SLOT_MEMORY {
                Root::View {
                    srv: true,
                    data: directory.clone(),
                }
            } else {
                assert_eq!(slot, SLOT_FAULTS);
                Root::Uav(4)
            },
        ));
    }
    let got = host
        .dispatch(
            &root,
            &pso,
            &Dispatch {
                roots,
                views: &[
                    View::RawUav(4),
                    View::RawBufferUav(&first),
                    View::RawBufferUav(&second),
                    View::RawUav(16),
                    View::RawUav(shader::MEMORY_FAULTS),
                ],
                samplers: &[],
                groups: [1, 1, 1],
            },
        )
        .unwrap();
    let first = (offset as usize - 65520) / 4;
    assert_eq!(
        &got[3][..count as usize],
        &expected[first..first + count as usize],
        "{kind:?}, {count}, offset {offset}"
    );
}
