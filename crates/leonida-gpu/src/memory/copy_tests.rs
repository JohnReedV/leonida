use super::*;

/// An address-based shader result must survive an ordinary buffer copy in the
/// same command list, including a destination the GPU has not used before.
#[test]
fn address_written_results_reach_buffer_copy_destinations() {
    const CHILD: &str = "LEONIDA_TEST_ADDRESS_COPY";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "memory::copy_tests::address_written_results_reach_buffer_copy_destinations",
                "--exact",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("LEONIDA_BVH_COPIES", "1")
            .status()
            .expect("isolated address-copy regression");
        assert!(status.success(), "address-copy child failed: {status}");
        return;
    }
    let Some(host) = host() else {
        eprintln!("address copy: no host GPU");
        return;
    };
    *MEMORY.lock().unwrap() = Memory::new();
    if MEMORY.lock().unwrap().is_none() {
        eprintln!("address copy: no address-memory buffers");
        return;
    }
    for (registered, destination_exists) in [(true, true), (true, false), (false, false)] {
        let source = crate::upload::reserve(PAGE as usize).unwrap() + 128;
        let destination = crate::upload::reserve(PAGE as usize).unwrap() + 128;
        crate::shadow::register(source, source as u64, 128);
        if registered {
            crate::shadow::register(destination, destination as u64, 128);
        }
        // SAFETY: our committed pages, with room for the result and sentinel.
        unsafe {
            (source as *mut u64).write(256);
            (destination as *mut u64).write(17);
            (destination as *mut u64).add(1).write(99);
        }
        let list = host.new_list().unwrap();
        let ordinary = crate::shadow::find(source as u64, 8).unwrap();
        ordinary.refresh(&list, source as u64, 8);
        if destination_exists {
            crate::shadow::find(destination as u64, 8).unwrap();
        }
        let (window, offset) = {
            let mut held = MEMORY.lock().unwrap();
            let memory = held.as_mut().unwrap();
            memory.frame = 1;
            memory.small(&list, source as u64, 128);
            memory.bring_up(&list);
            let window = memory.copies[memory.copy_of(source as u64 / PAGE).unwrap()].clone();
            assert!(!Arc::ptr_eq(&window, &ordinary));
            let offset = source as u64 - window.span().0;
            (window, offset)
        };
        let (written, data) = host.upload_buffer(8).unwrap();
        // SAFETY: the upload holds one u64; both GPU ranges hold eight bytes.
        unsafe {
            data.cast::<u64>().write(36864);
            list.list.ResourceBarrier(&[crate::host::transition(
                &window.buffer,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            list.list.CopyBufferRegion(&window.buffer, offset, &written, 0, 8);
            list.list.ResourceBarrier(&[crate::host::transition(
                &window.buffer,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COMMON,
            )]);
        }
        list.keep(&written);
        if !list.place_copy(destination, source, 8) {
            list.defer_copy(destination as *mut u8, source as *const u8, 8);
        }
        list.close();
        host.execute_sync_internal(&list);
        // SAFETY: our allocations remain committed after the GPU has finished.
        unsafe {
            assert_eq!((source as *const u64).read(), 36864);
            assert_eq!((destination as *const u64).read(), 36864);
            assert_eq!((destination as *const u64).add(1).read(), 99);
        }
        crate::shadow::unregister(source, source as u64);
        if registered {
            crate::shadow::unregister(destination, destination as u64);
        }
    }
}
