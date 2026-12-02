//! Compute programs that keep more shared memory than their header gives
//! (`LEONIDA_LDS_BOUNDS_EXEMPT`), and the program being translated, which names them.

use super::lower::HOST_LDS_DWORDS;

/// Whether the compute program being translated ([`with_program`]) keeps more shared memory than
/// its header gives (`LEONIDA_LDS_BOUNDS_EXEMPT=<16 hex digits>[,...]`: shader hashes as the log
/// prints them; `all`: every program, only for finding them, as it costs every group most of the
/// host's memory; unset, empty or `0`: none). Some programs use shared memory past their header's
/// size and still work on the console, so it must give them more room than that (how is not
/// known); held to the header's size their results are zeros, and faces were drawn with only the
/// eyes and teeth (docs/notes/2026-11-30-lds-bounds-exempt.md). A program named here gets the
/// host's group memory but for [`OWN_LDS_DWORDS`] ([`title_lds`]) and the LDS bounds at that
/// size: unlike turning them off, its accesses never reach the dwords the translation keeps behind
/// the program's own, nor pass the end of the host's array. None by default: the programs are
/// known only by their hashes, which this repository does not carry.
pub(super) fn lds_bounds_exempt() -> bool {
    #[cfg(test)]
    if let Some(list) = TEST_LDS_EXEMPT.with_borrow(Clone::clone) {
        return PROGRAM.with_borrow(|p| exempt(&list, p));
    }
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let list = LIST.get_or_init(|| {
        let value = std::env::var("LEONIDA_LDS_BOUNDS_EXEMPT").unwrap_or_default();
        let (list, ignored) = exempt_list(&value);
        if ignored > 0 {
            // (not the entries themselves: they may hold a name from the title)
            eprintln!(
                "LEONIDA_LDS_BOUNDS_EXEMPT: {ignored} entries left out (each is a shader hash of \
                 16 hex digits as the log prints it, `all` or `0`)"
            );
        }
        list
    });
    !list.is_empty() && PROGRAM.with_borrow(|p| exempt(list, p))
}

/// The programs a `LEONIDA_LDS_BOUNDS_EXEMPT` value names, in lower case, and how many entries
/// were left out. An entry is a whole shader hash (16 hex digits), `all`, or `0` (none); anything
/// else is left out, so a short value cannot name every program whose hash starts with it.
fn exempt_list(value: &str) -> (Vec<String>, usize) {
    let (list, ignored): (Vec<String>, Vec<String>) = value
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty() && h != "0")
        .partition(|h| h == "all" || h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    (list, ignored.len())
}

/// Whether `program` (16 hex digits; empty: none) is in an [`exempt_list`], hash for hash.
fn exempt(list: &[String], program: &str) -> bool {
    list.iter()
        .any(|h| h == "all" || !program.is_empty() && program.eq_ignore_ascii_case(h))
}

/// Group memory the translation may add behind a program's own (wave exchanges, counters and
/// meetings: at most 177 dwords, for a group of 1,024), left free when [`title_lds`] widens it.
pub(super) const OWN_LDS_DWORDS: u32 = 256;

// (a pair of exchange dwords per console wave, one counter, and per console wave a meeting
// counter and two buffers of four dwords, for the 16 console waves of a group of 1,024)
const _: () = assert!(2 * 16 + 1 + 9 * 16 <= OWN_LDS_DWORDS);

/// A compute program's own LDS dwords: its header's `header`, or for a program
/// [`lds_bounds_exempt`] names, the host's but for [`OWN_LDS_DWORDS`] (never fewer than its
/// header's). A program without LDS gets none: its accesses are refused as before.
pub(super) fn title_lds(header: u32, exempt: bool) -> u32 {
    if exempt && header > 0 {
        header.max(HOST_LDS_DWORDS - OWN_LDS_DWORDS)
    } else {
        header
    }
}

thread_local! {
    /// The shader hash of the container being translated on this thread ([`with_program`]).
    static PROGRAM: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

#[cfg(test)]
thread_local! {
    /// A test's `LEONIDA_LDS_BOUNDS_EXEMPT` list, for its thread only.
    pub(super) static TEST_LDS_EXEMPT: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` (a translation) with `hash` (the shader hash as the log prints it: the first 16 hex
/// digits of the container's BLAKE3) as the program being translated, for the settings that name
/// programs ([`lds_bounds_exempt`]). What was on the thread before (the outer program of a nested
/// call, or none) is put back when `f` returns or unwinds, so a translation that panics leaves no
/// stale hash on a worker thread that is used again.
///
/// After VIctory-NVIDIA 73cb080d (#2368), as are [`exempt_list`] and [`exempt`].
pub fn with_program<T>(hash: &str, f: impl FnOnce() -> T) -> T {
    /// The thread's program from before [`with_program`], put back on drop.
    struct Restore(String);
    impl Drop for Restore {
        fn drop(&mut self) {
            PROGRAM.with_borrow_mut(|p| p.clone_from(&self.0));
        }
    }
    let _restore = Restore(PROGRAM.with_borrow_mut(|p| {
        let outer = p.clone();
        hash.clone_into(p);
        outer
    }));
    f()
}

#[cfg(test)]
mod tests {
    use super::{
        HOST_LDS_DWORDS, OWN_LDS_DWORDS, PROGRAM, exempt, exempt_list, title_lds, with_program,
    };

    // Made-up shader hashes: the tests name no program of a title.
    const LISTED: &str = "0123456789abcdef";

    fn current_program() -> String {
        PROGRAM.with_borrow(String::clone)
    }

    #[test]
    fn an_lds_bounds_exempt_entry_names_a_whole_shader_hash() {
        let (list, ignored) = exempt_list(" 0123456789ABCDEF ,0123,0123456789abcdeg");
        assert_eq!(list, [LISTED]);
        assert_eq!(ignored, 2);
        assert!(exempt(&list, LISTED));
        assert!(exempt(&list, &LISTED.to_uppercase()));
        assert!(!exempt(&list, "0123456789abcdee"));
        assert!(!exempt(&list, ""));
        // A prefix names no program, not even the ones whose hash starts with it.
        for prefix in ["0123", "0", "0123456789abcde"] {
            let (list, _) = exempt_list(prefix);
            assert!(!exempt(&list, LISTED), "{prefix}");
        }
    }

    #[test]
    fn lds_bounds_exempt_names_none_by_default_and_all_with_all() {
        for value in ["", "0", " , 0 "] {
            let (list, ignored) = exempt_list(value);
            assert!(list.is_empty() && ignored == 0, "{value:?}");
            assert!(!exempt(&list, LISTED), "{value:?}");
        }
        let (all, ignored) = exempt_list("ALL");
        assert_eq!(ignored, 0);
        assert!(exempt(&all, LISTED) && exempt(&all, "fedcba9876543210"));
    }

    #[test]
    fn a_listed_program_keeps_the_host_group_memory_but_the_translation_s() {
        assert_eq!(title_lds(128, false), 128);
        assert_eq!(title_lds(128, true), HOST_LDS_DWORDS - OWN_LDS_DWORDS);
        // never less than its header gives, and no LDS where it has none
        assert_eq!(title_lds(HOST_LDS_DWORDS, true), HOST_LDS_DWORDS);
        assert_eq!(title_lds(0, true), 0);
    }

    #[test]
    fn a_nested_with_program_gives_the_outer_program_back() {
        with_program("1111111111111111", || {
            with_program("2222222222222222", || {
                assert_eq!(current_program(), "2222222222222222");
            });
            assert_eq!(current_program(), "1111111111111111");
        });
        assert_eq!(current_program(), "");
    }

    #[test]
    fn a_panicking_translation_leaves_the_program_it_found() {
        fn translation_fails() {
            panic!("a translation that panics");
        }
        let caught =
            std::panic::catch_unwind(|| with_program("3333333333333333", translation_fails));
        assert!(caught.is_err());
        assert_eq!(current_program(), "");
        with_program("1111111111111111", || {
            let caught =
                std::panic::catch_unwind(|| with_program("2222222222222222", translation_fails));
            assert!(caught.is_err());
            assert_eq!(current_program(), "1111111111111111");
        });
        assert_eq!(current_program(), "");
    }
}
