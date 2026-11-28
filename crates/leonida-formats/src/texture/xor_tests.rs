//! Tests of the pipe and bank XOR modes' addressing, with layouts made here.

use super::*;

fn desc(w: u32, h: u32, mips: u32, bpe: u32, swizzle: Swizzle) -> Desc {
    Desc {
        dimension: Dimension::Tex2d,
        width: w,
        height: h,
        depth: 1,
        mips,
        element_bytes: bpe,
        block: 1,
        samples: 1,
        swizzle,
    }
}

fn dimension_of(p: &Pattern) -> Dimension {
    if p.thick {
        Dimension::Tex3d
    } else {
        Dimension::Tex2d
    }
}

/// The XOR modes in 2D and 3D, with odd sizes, mip tails, arrays, block
/// compression and every element size.
fn xor_cases() -> Vec<Desc> {
    vec![
        desc(300, 200, 9, 4, Swizzle::SW_64KB_R_X),
        desc(129, 257, 9, 1, Swizzle::SW_64KB_R_X),
        desc(96, 80, 7, 16, Swizzle::SW_64KB_S_X),
        desc(70, 300, 9, 8, Swizzle::SW_64KB_D_X),
        desc(260, 66, 9, 2, Swizzle::SW_64KB_Z_X),
        desc(65, 33, 7, 1, Swizzle::SW_64KB_Z_X),
        desc(90, 50, 7, 2, Swizzle::SW_64KB_S_T),
        desc(77, 99, 7, 16, Swizzle::SW_64KB_D_T),
        desc(61, 45, 6, 4, Swizzle::SW_4KB_S_X),
        desc(50, 70, 7, 8, Swizzle::SW_4KB_D_X),
        Desc {
            block: 4,
            ..desc(200, 120, 6, 16, Swizzle::SW_64KB_S_X)
        },
        Desc {
            depth: 5,
            ..desc(130, 70, 3, 4, Swizzle::SW_64KB_R_X)
        },
        Desc {
            depth: 3,
            ..desc(40, 24, 4, 2, Swizzle::SW_4KB_D_X)
        },
        Desc {
            dimension: Dimension::Tex3d,
            depth: 20,
            ..desc(40, 36, 6, 4, Swizzle::SW_64KB_S_X)
        },
        Desc {
            dimension: Dimension::Tex3d,
            depth: 9,
            ..desc(33, 20, 5, 8, Swizzle::SW_64KB_D_X)
        },
        Desc {
            dimension: Dimension::Tex3d,
            depth: 12,
            ..desc(30, 30, 5, 1, Swizzle::SW_4KB_S_X)
        },
        Desc {
            dimension: Dimension::Tex3d,
            depth: 7,
            ..desc(24, 40, 5, 16, Swizzle::SW_64KB_S_T)
        },
        Desc {
            dimension: Dimension::Tex3d,
            depth: 6,
            ..desc(70, 40, 4, 4, Swizzle::SW_64KB_Z_X)
        },
    ]
}

/// Each console, with and without a base swizzle.
const GPUS: [(Pipes, u32); 3] = [
    (Pipes::SERIES_X, 0),
    (Pipes::SERIES_S, 0x2d),
    (Pipes::SERIES_X, 0x1f3),
];

/// Without a pipe configuration (`LEONIDA_XOR_ADDRESS` unset) the XOR modes
/// keep their sizes and have no addressing, as before; the other modes are
/// the same layouts either way.
#[test]
fn without_pipes_the_xor_modes_have_no_addressing() {
    for d in xor_cases() {
        let l = Layout::new(&d).unwrap();
        assert!(!l.addressable(), "{d:?}");
        assert_eq!(l.offset(0, 0, 0, 0), Err(Error::Unsupported));
        let mut tiled = vec![0; l.size as usize];
        let m = l.mips[0];
        let pitch = (m.width * d.element_bytes) as usize;
        let linear = vec![0; pitch * (m.height * m.depth) as usize];
        let plane = pitch * m.height as usize;
        assert_eq!(l.tile(&mut tiled, 0, 0, &linear, pitch, plane), Err(Error::Unsupported));
        for (pipes, xor) in GPUS {
            let on = Layout::for_gpu(&d, Some(pipes), xor).unwrap();
            assert!(on.addressable(), "{d:?} {pipes:?}");
            assert_eq!((on.size, &on.mips, on.block), (l.size, &l.mips, l.block));
        }
    }
    for swizzle in [Swizzle::SW_4KB_S, Swizzle::SW_64KB_D, Swizzle::LINEAR] {
        let d = desc(100, 60, 7, 4, swizzle);
        let l = Layout::new(&d).unwrap();
        let s = Layout::for_gpu(&d, Some(Pipes::SERIES_S), 7).unwrap();
        assert_eq!((s.flips, s.xor, s.pipe_bank_xor), (None, 0, 0));
        assert!(std::ptr::eq(l.pattern, s.pattern));
        for (x, y) in [(0, 0), (99, 59), (37, 11)] {
            assert_eq!(l.offset(0, x, y, 0), s.offset(0, x, y, 0));
        }
    }
}

/// The generated patterns of the modes without XOR are the hand-made ones
/// in `MICRO`, which the addresses of the other tests were checked with: a
/// check of how the generator reads addrlib's tables.
#[test]
fn generated_patterns_match_the_hand_made_ones() {
    let mut checked = 0;
    for p in patterns::PATTERNS.iter().filter(|p| p.pipes.is_none()) {
        let kind = if p.thick {
            2
        } else {
            usize::from(p.swizzle.display())
        };
        let block_log2 = p.swizzle.block_log2().unwrap();
        let hand = pattern(kind, p.element_log2, block_log2);
        let flips = flips_of(p.bits);
        for axis in 0..3 {
            let mut want = [0; COORD_BITS];
            for (c, &to) in hand[axis].iter().enumerate() {
                want[c] = 1 << to;
            }
            assert_eq!(flips[axis], want, "{:?} {} axis {axis}", p.swizzle, p.element_log2);
        }
        checked += 1;
    }
    // Six thin modes and two thick ones, five element sizes each.
    assert_eq!(checked, 40);
}

/// addrlib's `ComputeOffsetFromSwizzlePattern`: each address bit is the
/// parity of the coordinate bits its pattern entry names.
fn pattern_offset(bits: &[u64], x: u32, y: u32, z: u32) -> u64 {
    let coords = u64::from(x) | (u64::from(y) << 16) | (u64::from(z) << 32);
    bits.iter()
        .enumerate()
        .map(|(i, &b)| u64::from((b & coords).count_ones() & 1) << i)
        .sum()
}

/// For every pipe configuration and element size, each pattern maps the
/// elements of its block onto the block, each once: with the coordinates
/// above the block at 0, and at other values (which the XOR modes mix in).
#[test]
fn every_pattern_is_a_permutation_of_its_block() {
    for p in patterns::PATTERNS {
        let d = Desc {
            dimension: dimension_of(p),
            ..desc(1, 1, 1, 1 << p.element_log2, p.swizzle)
        };
        let l = Layout::for_gpu(&d, Some(p.pipes.unwrap_or(Pipes::SERIES_X)), 0).unwrap();
        let [bw, bh, bd] = l.block;
        let elements = 1usize << (p.bits.len() as u32 - p.element_log2);
        assert_eq!((bw * bh * bd) as usize, elements);
        for (hx, hy, hz) in [(0, 0, 0), (5 * bw, 3 * bh, 7 * bd), (bw, 0, 2 * bd)] {
            let mut seen = vec![false; elements];
            for z in 0..bd {
                for y in 0..bh {
                    for x in 0..bw {
                        let at = pattern_offset(p.bits, x + hx, y + hy, z + hz);
                        assert_eq!(at & ((1 << p.element_log2) - 1), 0);
                        let at = (at >> p.element_log2) as usize;
                        assert!(!seen[at], "{d:?} {:?} ({x},{y},{z}) twice", p.pipes);
                        seen[at] = true;
                    }
                }
            }
        }
    }
}

/// `Layout::offset` gives the addresses of addrlib's
/// `ComputeSurfaceAddrFromCoordMacroTiled`, written out here from the
/// generated patterns alone: the slice (or thick slab), the mip, the block,
/// then the pattern of the coordinates (shifted into the tail for tail
/// mips) XOR the base swizzle's pipe and bank bits.
#[test]
fn xor_addresses_follow_addrlib() {
    let mut cases = xor_cases();
    cases.extend([
        desc(513, 40, 10, 1, Swizzle::SW_64KB_R_X),
        desc(200, 300, 9, 16, Swizzle::SW_64KB_R_X),
        Desc {
            depth: 9,
            ..desc(70, 70, 2, 4, Swizzle::SW_64KB_D_X)
        },
    ]);
    for d in cases {
        for (pipes, base) in [(Pipes::SERIES_X, 0x5a5), (Pipes::SERIES_S, 0x0d3)] {
            let l = Layout::for_gpu(&d, Some(pipes), base).unwrap();
            let e = d.element_bytes.trailing_zeros();
            let bits = patterns::PATTERNS
                .iter()
                .find(|p| {
                    p.swizzle == d.swizzle
                        && p.thick == l.thick
                        && p.element_log2 == e
                        && p.pipes == Some(pipes)
                })
                .unwrap()
                .bits;
            let log2 = l.alignment.trailing_zeros();
            let [bw, bh, bd] = l.block;
            // GetBankXorBits: banks above the pipes and two column bits.
            let p = pipes.pipes_log2;
            let banks = if log2 > 10 + p {
                (log2 - 10 - p).min(4)
            } else {
                0
            };
            let mask = ((1 << p) - 1) | (((1 << banks) - 1) << (p + 2));
            let xor = (u64::from(base & mask) << 8) & ((1 << log2) - 1);
            for (mip, m) in l.mips.iter().enumerate() {
                let depth = if d.dimension == Dimension::Tex3d {
                    m.depth
                } else {
                    d.depth
                };
                let (tx, ty) = m.tail.map_or((0, 0), |t| (t.x, t.y));
                for z in 0..depth {
                    let slice = if l.thick { z / bd } else { z };
                    for y in 0..m.height {
                        for x in 0..m.width {
                            let block = u64::from(y / bh * (m.pitch / bw) + x / bw);
                            let want = u64::from(slice) * l.slice_size
                                + m.offset
                                + (block << log2)
                                + (pattern_offset(bits, x + tx, y + ty, z) ^ xor);
                            let got = l.offset(mip as u32, x, y, z);
                            assert_eq!(got, Ok(want), "{d:?} {pipes:?} mip {mip} ({x},{y},{z})");
                        }
                    }
                }
            }
        }
    }
}

/// Hand-checked from addrlib's `GFX10_SW_64K_R_X_1xaa_RBPLUS_PATINFO` row
/// for 32 pipes, 8 packers, 4-byte elements (nibbles 39, 307, 674): address
/// bits 8-15 are y4^x7^y7, z2^x4^y4, z1^y5^x6, z0^x5^y6, x6^x8^y8, x3, y3,
/// y6^x7. Blocks are 128 x 128.
#[test]
fn hand_checked_xor_addresses() {
    let d = Desc {
        depth: 2,
        ..desc(512, 256, 1, 4, Swizzle::SW_64KB_R_X)
    };
    let l = Layout::for_gpu(&d, Some(Pipes::SERIES_X), 0).unwrap();
    assert_eq!(l.block, [128, 128, 1]);
    assert_eq!(l.offset(0, 1, 0, 0), Ok(1 << 2));
    assert_eq!(l.offset(0, 0, 16, 0), Ok((1 << 8) | (1 << 9)));
    // x7 is the next block, and flips bits 8 and 15 inside it.
    assert_eq!(l.offset(0, 128, 0, 0), Ok(65536 | (1 << 8) | (1 << 15)));
    // y = 128: the row of blocks below (4 blocks a row); y7 flips bit 8.
    assert_eq!(l.offset(0, 0, 128, 0), Ok((4 * 65536) | (1 << 8)));
    // The array slice flips bit 11 (z0).
    assert_eq!(l.offset(0, 0, 0, 1), Ok(l.slice_size | (1 << 11)));
    // A base swizzle of pipe 1 flips bit 8 of every element.
    let l2 = Layout::for_gpu(&d, Some(Pipes::SERIES_X), 1).unwrap();
    assert_eq!(l2.offset(0, 0, 16, 0), Ok(1 << 9));
    // 64 KiB blocks of 32 pipes have one bank bit: base swizzle bit 7 lands
    // on address bit 15; bits above it are ignored.
    let l3 = Layout::for_gpu(&d, Some(Pipes::SERIES_X), 0x180).unwrap();
    assert_eq!(l3.offset(0, 0, 0, 0), Ok(1 << 15));
}

/// What lets copies repeat one row's runs on every row: the lowest address
/// bit a row can flip (its y or slice bits, or the base swizzle from bit 8
/// up) is one no column flips. Columns never set it, so a run of
/// consecutive column offsets cannot cross it, and a row's XOR moves each
/// run whole.
#[test]
fn rows_flip_a_low_bit_of_their_own() {
    for p in patterns::PATTERNS.iter().filter(|p| p.pipes.is_some()) {
        let d = Desc {
            dimension: dimension_of(p),
            ..desc(1, 1, 1, 1 << p.element_log2, p.swizzle)
        };
        let l = Layout::for_gpu(&d, p.pipes, u32::MAX).unwrap();
        let flips = l.flips.unwrap();
        let rows = flips[1..].as_flattened().iter().fold(l.xor, |a, &f| a | f);
        let columns = flips[0].iter().fold(0, |a, &f| a | f);
        let lowest = rows & rows.wrapping_neg();
        assert_eq!(columns & lowest, 0, "{d:?} {:?}", p.pipes);
    }
}

/// The pipe configuration changes the XOR modes' addresses, not their
/// sizes; addrlib has no `4KB_R_X` pattern, so those keep a size only.
#[test]
fn series_x_and_series_s_differ_for_64kb_r_x() {
    let d = desc(256, 256, 1, 4, Swizzle::SW_64KB_R_X);
    let x = Layout::for_gpu(&d, Some(Pipes::SERIES_X), 0).unwrap();
    let s = Layout::for_gpu(&d, Some(Pipes::SERIES_S), 0).unwrap();
    assert_eq!((x.size, x.block), (s.size, s.block));
    let mut differ = 0;
    for y in 0..256 {
        for c in 0..256 {
            differ += usize::from(x.offset(0, c, y, 0) != s.offset(0, c, y, 0));
        }
    }
    assert!(differ > 256 * 256 / 2, "{differ}");
    let d = desc(64, 64, 1, 4, Swizzle::SW_4KB_R_X);
    let l = Layout::for_gpu(&d, Some(Pipes::SERIES_X), 0).unwrap();
    assert!(!l.addressable());
    assert_eq!(l.offset(0, 0, 0, 0), Err(Error::Unsupported));
}

/// Every element of every mip and slice lands on its own address, inside
/// the texture, and tiling then detiling gives the rows back.
#[test]
fn xor_addresses_are_a_bijection_and_copies_round_trip() {
    for d in xor_cases() {
        for (pipes, base) in GPUS {
            let l = Layout::for_gpu(&d, Some(pipes), base).unwrap();
            let mut seen = vec![false; l.size as usize];
            let mut tiled = vec![0u8; l.size as usize];
            let n = d.element_bytes as usize;
            let slices = if d.dimension == Dimension::Tex3d { 1 } else { d.depth };
            for slice in 0..slices {
                for mip in 0..d.mips {
                    let m = l.mips[mip as usize];
                    let active = m.width as usize * n;
                    let row = active + 13;
                    let plane = row * m.height as usize + 11;
                    let linear: Vec<u8> = (0..plane * m.depth as usize)
                        .map(|i| (i * 7 + mip as usize * 13 + slice as usize) as u8)
                        .collect();
                    l.tile(&mut tiled, mip, slice, &linear, row, plane).unwrap();
                    let mut back = vec![0xcc; linear.len()];
                    l.detile(&tiled, mip, slice, &mut back, row, plane).unwrap();
                    for z in 0..m.depth {
                        let start_z = z as usize * plane;
                        for y in 0..m.height {
                            let start = start_z + y as usize * row;
                            assert_eq!(back[start..][..active], linear[start..][..active]);
                            for x in 0..m.width {
                                let at = l.offset(mip, x, y, slice + z).unwrap() as usize;
                                let source = start + x as usize * n;
                                assert_eq!(tiled[at..at + n], linear[source..source + n]);
                                assert!(at + n <= seen.len(), "{d:?} mip {mip} outside");
                                assert!(!seen[at], "{d:?} {pipes:?} mip {mip} ({x},{y},{z}) twice");
                                seen[at] = true;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Copies with odd row pitches give the bytes of [`Layout::offset`], on
/// both consoles and with a base swizzle, both ways.
#[test]
fn xor_chunks_match_element_offsets_with_odd_row_pitches() {
    for swizzle in [
        Swizzle::SW_64KB_S_T,
        Swizzle::SW_64KB_D_T,
        Swizzle::SW_4KB_S_X,
        Swizzle::SW_4KB_D_X,
        Swizzle::SW_64KB_Z_X,
        Swizzle::SW_64KB_S_X,
        Swizzle::SW_64KB_D_X,
        Swizzle::SW_64KB_R_X,
    ] {
        for n in [1, 2, 4, 8, 16] {
            let gpus = [(Pipes::SERIES_X, 0), (Pipes::SERIES_S, 0), (Pipes::SERIES_S, 5)];
            for (pipes, base) in gpus {
                let d = Desc {
                    depth: 2,
                    ..desc(73, 39, 7, n, swizzle)
                };
                let l = Layout::for_gpu(&d, Some(pipes), base).unwrap();
                let n = n as usize;
                let tiled: Vec<_> = (0..l.size)
                    .map(|i| (i.wrapping_mul(0x9e37_79b9) >> 24) as u8)
                    .collect();
                let mut retiled = vec![0xbb; tiled.len()];
                let mut expected_tiled = retiled.clone();
                for slice in 0..l.slices {
                    for (mip, m) in l.mips.iter().enumerate() {
                        let mip = mip as u32;
                        let bytes = m.width as usize * n;
                        let pitch = bytes + 3;
                        let len = (m.height as usize - 1) * pitch + bytes;
                        let mut linear = vec![0xcc; len];
                        let mut expected = linear.clone();
                        for y in 0..m.height {
                            for x in 0..m.width {
                                let src = l.offset(mip, x, y, slice).unwrap() as usize;
                                let dst = y as usize * pitch + x as usize * n;
                                expected[dst..][..n].copy_from_slice(&tiled[src..][..n]);
                                expected_tiled[src..][..n].copy_from_slice(&tiled[src..][..n]);
                            }
                        }
                        l.detile(&tiled, mip, slice, &mut linear, pitch, len).unwrap();
                        let at = format!("{swizzle:?} {n} {pipes:?} mip {mip} slice {slice}");
                        assert_eq!(linear, expected, "{at}");
                        l.tile(&mut retiled, mip, slice, &expected, pitch, len).unwrap();
                    }
                }
                assert_eq!(retiled, expected_tiled, "{swizzle:?} {n} {pipes:?}");
            }
        }
    }
}

/// A texture made for a GPU addresses every plane of an XOR mode, the
/// stencil one included, and is the same size as without.
#[test]
fn textures_for_a_gpu_address_every_plane() {
    let desc = TextureDesc {
        dimension: Dimension::Tex2d,
        width: 1920,
        height: 1080,
        depth_or_array: 1,
        mips: 1,
        format: 45, // D24_UNORM_S8_UINT
        samples: 1,
        swizzle: Swizzle::SW_64KB_Z_X,
    };
    let off = Texture::new(&desc).unwrap();
    let on = Texture::for_gpu(&desc, Some(Pipes::SERIES_X), 0).unwrap();
    assert_eq!(on.planes.len(), 2);
    assert!(off.planes.iter().all(|p| !p.layout.addressable()));
    assert!(on.planes.iter().all(|p| p.layout.addressable()));
    assert_eq!((on.size, on.alignment), (off.size, off.alignment));
}
