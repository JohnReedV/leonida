//! Geometry referenced by a builder's structured root SRV.
use super::*;

/// Off by default while the complete R-1 path is being validated. Preparing only
/// the table is insufficient: its vertex, index and transform addresses are indirect.
pub(crate) fn on() -> bool {
    crate::asked_for!("LEONIDA_BVH_INPUTS")
}

impl Memory {
    fn geometry_range(&mut self, address: u64, len: u64) -> bool {
        if len == 0 || len > PACKED || address < 1 << 32 {
            return false;
        }
        let Some(end) = address.checked_add(len) else {
            return false;
        };
        if end > (u64::from(MEMORY_PAGES) - 1) * PAGE {
            return false;
        }
        self.ready(address, len);
        let pages = address / PAGE..=(end - 1) / PAGE;
        if !pages.clone().all(|page| self.copy_of(page).is_some()) {
            return false;
        }
        // The ordinary page scan runs once per frame. A later build can name
        // newly written inputs in a page already scanned for another structure.
        // Compare these exact bytes again; neighboring GPU results stay intact.
        for page in pages {
            let from = address.max(page * PAGE) - page * PAGE;
            let to = end.min((page + 1) * PAGE) - page * PAGE;
            self.take(page, from as usize, to as usize, false);
        }
        true
    }

    /// The builder's structured root SRV contains 48-byte triangle descriptions:
    /// transform, formats, counts, index address, then vertex address and stride.
    /// Only live upload bytes are interpreted; neighboring uploads and padding are not.
    pub(super) fn geometry(&mut self, address: u64) -> bool {
        let Some((start, len)) = crate::upload::allocation(address as usize) else {
            return false;
        };
        let len = start + len - address as usize;
        if !(48..=1 << 20).contains(&len) {
            return false;
        }
        let mut bytes = vec![0u8; len];
        crate::host::copy_mapped(bytes.as_mut_ptr(), address as *const u8, len, false);
        for record in bytes.chunks_exact(48) {
            let word = |n: usize| u32::from_le_bytes(record[n * 4..n * 4 + 4].try_into().unwrap());
            let pair = |n| u64::from(word(n)) | u64::from(word(n + 1)) << 32;
            let vertices = u64::from(word(5));
            if vertices == 0 {
                continue;
            }
            let width = match word(3) {
                6 => 12,
                10 | 11 | 13 | 16 => 8,
                24 | 28 | 31 | 34 | 35 | 37 => 4,
                49 | 51 => 2,
                _ => return false,
            };
            // The console uses the upper stride bits for index winding flags.
            let stride = pair(10) & 0x7fff;
            let vertex_bytes = (vertices - 1) * stride + width;
            let prefix = if word(3) == 16 { 32 } else { 0 };
            let Some(vertex_start) = pair(8).checked_sub(prefix) else {
                return false;
            };
            if !self.geometry_range(vertex_start, prefix + vertex_bytes) {
                return false;
            }
            let transform = pair(0);
            if transform != 0 && !self.geometry_range(transform, 48) {
                return false;
            }
            let indices = u64::from(word(4));
            if indices == 0 || pair(6) == 0 {
                continue;
            }
            let index_bytes = match word(2) {
                42 => indices * 4,
                57 => indices * 2,
                53 => {
                    // The console's packed index stream: header, block records,
                    // triangle records, and the referenced 16-bit indices.
                    let mut header = [0u8; 12];
                    crate::host::copy_mapped(
                        header.as_mut_ptr(),
                        pair(6) as *const u8,
                        header.len(),
                        false,
                    );
                    let count = |n: usize| {
                        u64::from(u32::from_le_bytes(
                            header[n * 4..n * 4 + 4].try_into().unwrap(),
                        ))
                    };
                    12 + (count(0) & 0x1ffff) * 16 + count(1) * 4 + count(2) * 2
                }
                _ => return false,
            };
            if !self.geometry_range(pair(6), index_bytes) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_build_reads_the_changed_transform_in_the_same_frame() {
        let Some(host) = host() else {
            eprintln!("geometry inputs: no host GPU");
            return;
        };
        let Some(mut memory) = Memory::new() else {
            eprintln!("geometry inputs: no address-memory buffers");
            return;
        };
        memory.frame = 1;
        let vertices = crate::upload::reserve(PAGE as usize).unwrap() as u64;
        let transform = crate::upload::reserve(PAGE as usize).unwrap() as u64 + 64;
        let mut table = crate::upload::Upload::new(48).unwrap();
        let address = table.start() as u64;
        let words = [
            transform as u32, (transform >> 32) as u32, 0, 6, 0, 3,
            0, 0, vertices as u32, (vertices >> 32) as u32, 12, 0,
        ];
        let first = [1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let second = [2.0f32, 0.0, 0.0, 3.0, 0.0, 4.0, 0.0, 5.0, 0.0, 0.0, 6.0, 7.0];
        // SAFETY: the table and transform fit in our live allocations.
        unsafe {
            std::ptr::copy_nonoverlapping(words.as_ptr(), address as *mut u32, words.len());
            std::ptr::copy_nonoverlapping(first.as_ptr(), transform as *mut f32, first.len());
        }
        assert!(memory.geometry(address));
        // A second build is recorded after the CPU has replaced the transform,
        // without a present or a new frame between the two preparations.
        // SAFETY: the transform allocation remains live and writable.
        unsafe {
            std::ptr::copy_nonoverlapping(second.as_ptr(), transform as *mut f32, second.len());
        }
        assert!(memory.geometry(address));
        let n = memory.copy_of(transform / PAGE).unwrap();
        // SAFETY: this private memory instance owns its directory entry.
        let offset = unsafe { memory.entry(transform / PAGE).add(1).read() } as u64
            + transform % PAGE;
        let copy = &memory.copies[n].buffer;
        let (readback, mapped) = host.shared_buffer(48).unwrap();
        let list = host.new_list().unwrap();
        memory.bring_up(&list);
        // SAFETY: both retained buffers contain the copied range and the list is open.
        unsafe {
            list.list.ResourceBarrier(&[crate::host::transition(
                copy, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            list.list.CopyBufferRegion(&readback, 0, copy, offset, 48);
            list.list.ResourceBarrier(&[crate::host::transition(
                copy, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON,
            )]);
        }
        list.close();
        host.execute_sync_internal(&list);
        // SAFETY: the synchronous submission completed all twelve readback values.
        let got = unsafe { std::slice::from_raw_parts(mapped.cast::<f32>(), second.len()) };
        assert_eq!(got, second);
    }

    #[test]
    fn geometry_inputs_are_uploaded_before_the_first_build() {
        let Some(host) = host() else {
            eprintln!("geometry inputs: no host GPU");
            return;
        };
        let Some(mut memory) = Memory::new() else {
            eprintln!("geometry inputs: no address-memory buffers");
            return;
        };
        memory.frame = 1;
        assert!(memory.another());
        let vertices = crate::upload::reserve(3 * PAGE as usize).unwrap() as u64;
        let indices = crate::upload::reserve(2 * PAGE as usize).unwrap() as u64;
        let transform = crate::upload::reserve(PAGE as usize).unwrap() as u64;
        let mut table = crate::upload::Upload::new(96).unwrap();
        let address = table.start() as u64;
        let ptr = |a: u64| [a as u32, (a >> 32) as u32];
        let mut words = Vec::new();
        // An ordinary triangle description, with non-page-aligned inputs.
        words.extend(ptr(transform + 16));
        words.extend([57, 6, 3, 6000]);
        words.extend(ptr(indices + 6));
        words.extend(ptr(vertices + 12));
        words.extend([12, 0]);
        // Compressed input: its quantization prefix precedes a page boundary,
        // and its vertices continue onto another page.
        words.extend([0, 0, 53, 16, 12, 9000]);
        words.extend(ptr(indices + 64));
        words.extend(ptr(vertices + PAGE));
        words.extend([8, 0]);
        let samples = [
            (transform + 16, 0x3f80_0000u32),
            (indices + 8, 0x0002_0001),
            (indices + PAGE + 4096, 0x0003_0002),
            (vertices + 12, 0x3fc0_0000),
            (vertices + PAGE - 32, 0x4000_0000),
            (vertices + 2 * PAGE + 4096, 0x4040_0000),
        ];
        // SAFETY: all authored writes lie within our committed allocations.
        unsafe {
            std::ptr::copy_nonoverlapping(words.as_ptr(), address as *mut u32, words.len());
            let packed = [0x8000_0002u32, 4, 40000];
            std::ptr::copy_nonoverlapping(packed.as_ptr(), (indices + 64) as *mut u32, 3);
            for &(at, value) in &samples {
                (at as *mut u32).write(value);
            }
        }
        assert!(memory.geometry(address));
        let (readback, mapped) = host.shared_buffer((samples.len() * 4) as u64).unwrap();
        let list = host.new_list().unwrap();
        memory.bring_up(&list);
        for (i, &(at, _)) in samples.iter().enumerate() {
            let n = memory
                .copy_of(at / PAGE)
                .expect("geometry input mapped before dispatch");
            // SAFETY: the memory mutex is not shared by this private test instance.
            let offset = unsafe { memory.entry(at / PAGE).add(1).read() } as u64 + at % PAGE;
            let copy = &memory.copies[n].buffer;
            // SAFETY: open list and in-range retained source and readback resources.
            unsafe {
                list.list.ResourceBarrier(&[crate::host::transition(
                    copy,
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.list
                    .CopyBufferRegion(&readback, (i * 4) as u64, copy, offset, 4);
                list.list.ResourceBarrier(&[crate::host::transition(
                    copy,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_COMMON,
                )]);
            }
        }
        list.close();
        host.execute_sync_internal(&list);
        // SAFETY: the synchronous submission has completed every readback write.
        let got = unsafe { std::slice::from_raw_parts(mapped.cast::<u32>(), samples.len()) };
        assert_eq!(got, samples.map(|(_, word)| word));
    }
}
