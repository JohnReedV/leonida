use super::*;
use crate::emit::bitcode::execute;
use crate::native::{ComputeIo, RootParam};

#[test]
fn inactive_lanes_do_not_issue_typed_buffer_reads() {
    for opcode in [0xE000_2000, 0xE030_2000] {
        let words: [u32; 12] = [
            0xBE85_0380, // s_mov_b32 s5, 0
            0xF408_0202,
            0xFA00_0000, // s_load_dwordx4 s[8:11], s[4:5], 0
            0x7E02_0287, // v_mov_b32 v1, 7
            0x7DA4_0080, // v_cmpx_eq_u32 exec_lo, 0, v0
            opcode,
            0x8002_0100, // buffer_load_format_x v1, v0, s[8:11], 0 idxen
            0xBEFE_03C1, // s_mov_b32 exec_lo, -1
            0xD834_0000,
            0x0000_0100, // ds_write_b32 v0, v1
            0xBF81_0000,
            0xBF81_0000,
        ];
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 4,
                slot: 0,
            }],
            used: vec![crate::native::UsedResource {
                kind: ResourceType::Srv,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 4,
                dwords: 4,
                user_data: 4,
                slot: 0,
            }],
            io: StageIo::Cs(ComputeIo {
                rsrc2: (5 << 1) | (1 << 15),
                threads: [4, 1, 1],
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        let p = crate::ir::build(&native.code, false, native.vgprs).unwrap();
        let st = crate::structure::structure(&p).unwrap();
        let io = crate::io::raise(&p, &native).unwrap();
        let res = crate::resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
        let parts = Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: vec![],
            outputs: vec![],
            prims: vec![],
            mesh_stride: 0,
        };
        let bad = HashMap::new();
        let mut lower = Lower::new(&parts, &bad);
        lower.buffer_load_guards = true;
        assert!(lower.body(false).is_ok());
        execute::check_buffer_load_guards(&lower.s.m);
        lower.s.m.optimise(crate::emit::bitcode::opt::ALL);
        execute::check_buffer_load_guards(&lower.s.m);
    }
}
