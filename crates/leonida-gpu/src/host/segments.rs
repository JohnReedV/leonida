//! The adapter's memory segments as the graphics kernel counts them
//! (`D3DKMTQueryStatistics`): the size and use of the system-memory
//! (aperture) segments, which DXGI's budgets leave out.
//!
//! On an RX 6700 XT in a 32 GB PC one of them is 2 GB, and it holds the
//! driver's command buffers (1 MB and more for each command list), upload
//! heaps and CPU-cached custom heaps. Sending submissions ahead, the host
//! made lists faster than flights gave them back during the first world
//! load; the segment ran full, the video memory manager could not make a
//! new command list resident, and the device was removed (klbf-lab's
//! `FINDINGS-6700XT.md`). [`tight`] says when to let the flights land
//! first. Off unless `LEONIDA_SEGMENT_TIGHT` is set (the opt-in amd
//! profile sets 80): without it nothing here is asked or logged.
//!
//! Ported from PastiiJay/klbf-lab e1414ec, 680c779 and f4c71c1 (kyoto)
//! and 4c3d1bd (HandshakeHackin).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT,
    D3DKMT_QUERYSTATISTICS_RESULT, D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE,
    D3DKMTQueryStatistics,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter3;

/// A segment: its id, whether it is an aperture (system memory the card
/// maps), its limit and the bytes resident in it (all processes').
#[derive(Clone, Copy, Debug)]
struct Segment {
    id: u32,
    aperture: bool,
    limit: u64,
    resident: u64,
}

fn query(
    luid: LUID,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    segment: u32,
) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut q = D3DKMT_QUERYSTATISTICS { Type: kind, AdapterLuid: luid, ..Default::default() };
    q.Anonymous.QuerySegment = D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: segment };
    // SAFETY: a plain query that fills `q.QueryResult`; the pointer comes
    // from a unique borrow, as the kernel writes through it.
    let status = unsafe { D3DKMTQueryStatistics(std::ptr::addr_of_mut!(q).cast_const()) };
    status.is_ok().then_some(q.QueryResult)
}

fn luid(adapter: &IDXGIAdapter3) -> Option<LUID> {
    // SAFETY: a plain query.
    unsafe { adapter.GetDesc1() }.ok().map(|d| d.AdapterLuid)
}

/// The adapter's segments.
fn segments(adapter: &IDXGIAdapter3) -> Vec<Segment> {
    let Some(luid) = luid(adapter) else {
        return Vec::new();
    };
    let Some(info) = query(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0) else {
        return Vec::new();
    };
    // SAFETY: the member an adapter query fills.
    let count = unsafe { info.AdapterInformation.NbSegments };
    (0..count)
        .filter_map(|id| {
            let result = query(luid, D3DKMT_QUERYSTATISTICS_SEGMENT, id)?;
            // SAFETY: the member a segment query fills.
            let s = unsafe { result.SegmentInformation };
            Some(Segment {
                id,
                aperture: s.Aperture != 0,
                limit: s.CommitLimit,
                resident: s.BytesResident,
            })
        })
        .collect()
}

/// Says the segments once, at the start, if the back-off is on.
pub(super) fn log(adapter: &IDXGIAdapter3) {
    if *TIGHT_PERCENT == 0 {
        return;
    }
    for s in segments(adapter) {
        tracing::info!(
            id = s.id,
            aperture = s.aperture,
            limit_mb = s.limit >> 20,
            resident_mb = s.resident >> 20,
            "the card's memory segment as the graphics kernel counts it"
        );
    }
}

/// `LEONIDA_SEGMENT_TIGHT` read: a percent, 0 (never) if unset or not a
/// number, at most 100.
fn percent_of(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0).min(100)
}

/// The share of an aperture segment's limit from which it counts as full
/// (`LEONIDA_SEGMENT_TIGHT`, in percent; 0, never, by default). It counts
/// as no longer full only below 10 points less: near the limit the video
/// memory manager pages, and the card waited a second a frame.
static TIGHT_PERCENT: LazyLock<u64> =
    LazyLock::new(|| percent_of(std::env::var("LEONIDA_SEGMENT_TIGHT").ok().as_deref()));

/// How often the segments are looked at, at most.
const LOOK_MS: u64 = 100;

fn fullest_aperture(segments: Vec<Segment>) -> Option<Segment> {
    segments.into_iter().filter(|s| s.aperture && s.limit > 0).max_by(|a, b| {
        let a_share = u128::from(a.resident) * u128::from(b.limit);
        a_share.cmp(&(u128::from(b.resident) * u128::from(a.limit)))
    })
}

fn above(s: &Segment, percent: u64) -> bool {
    u128::from(s.resident) * 100 > u128::from(s.limit) * u128::from(percent)
}

/// Whether an aperture segment holds more than [`TIGHT_PERCENT`] of its
/// limit, as of the last look (one every [`LOOK_MS`], by whichever thread
/// asks first). Said in the log when it starts and stops. Always false
/// without `LEONIDA_SEGMENT_TIGHT`, and nothing is asked then.
pub(super) fn tight(adapter: &IDXGIAdapter3) -> bool {
    static TIGHT: AtomicBool = AtomicBool::new(false);
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    static LOOKING: Mutex<()> = Mutex::new(());
    let percent = *TIGHT_PERCENT;
    if percent == 0 {
        return false;
    }
    let now = super::now_ms();
    if now >= LOOKED.load(Ordering::Relaxed) + LOOK_MS
        && let Ok(_looking) = LOOKING.try_lock()
    {
        LOOKED.store(now, Ordering::Relaxed);
        let fullest = fullest_aperture(segments(adapter));
        let was = TIGHT.load(Ordering::Relaxed);
        let percent = if was { percent.saturating_sub(10) } else { percent };
        let tight = fullest.is_some_and(|s| above(&s, percent));
        if TIGHT.swap(tight, Ordering::Relaxed) != tight
            && let Some(s) = fullest
        {
            tracing::info!(
                tight,
                segment = s.id,
                resident_mb = s.resident >> 20,
                limit_mb = s.limit >> 20,
                "an aperture segment of the card's memory {} {percent}% of its limit \
                 (LEONIDA_SEGMENT_TIGHT): flights sent ahead {}",
                if tight { "passed" } else { "fell below" },
                if tight {
                    "land as they are sent and idle host lists go"
                } else {
                    "go on as before"
                }
            );
        }
    }
    TIGHT.load(Ordering::Relaxed)
}

/// The most preludes [`super::PRELUDES`] keeps while an aperture segment
/// is near its limit.
const PRELUDES_WHEN_TIGHT: usize = 16;

/// Lets idle preludes past [`PRELUDES_WHEN_TIGHT`] go, and their
/// allocators' command memory with them. They have run.
pub(super) fn trim_preludes() {
    let gone: Vec<_> = {
        let mut kept = super::PRELUDES.lock().unwrap_or_else(|e| e.into_inner());
        let keep = kept.len().min(PRELUDES_WHEN_TIGHT);
        kept.split_off(keep)
    };
    super::PRELUDES_ALIVE.fetch_sub(gone.len() as u64, Ordering::Relaxed);
    // (Outside the lock: freeing lists takes the graphics kernel's time.)
    drop(gone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullest_aperture_preserves_threshold_crossings_in_either_order() {
        let segment = |id, limit, resident| Segment { id, aperture: true, limit, resident };
        for percent in [70, 80] {
            let over = segment(1, 100_000, percent * 1_000 + 1);
            let edge = segment(2, 200_000, percent * 2_000);
            for pair in [[over, edge], [edge, over]] {
                assert_eq!(fullest_aperture(pair.to_vec()).unwrap().id, over.id);
            }
        }
    }

    #[test]
    fn fullest_aperture_ignores_local_and_unreported_limits() {
        let local = Segment { id: 1, aperture: false, limit: 1, resident: 1 };
        let unknown = Segment { id: 2, aperture: true, limit: 0, resident: 1 };
        assert!(fullest_aperture(vec![local, unknown]).is_none());
    }

    #[test]
    fn the_back_off_is_off_unless_a_percent_is_given() {
        assert_eq!(percent_of(None), 0);
        assert_eq!(percent_of(Some("")), 0);
        assert_eq!(percent_of(Some("on")), 0);
        assert_eq!(percent_of(Some(" 80 ")), 80);
        assert_eq!(percent_of(Some("250")), 100);
    }

    #[test]
    fn a_segment_counts_as_full_only_past_its_percent() {
        let s = Segment { id: 0, aperture: true, limit: 2 << 30, resident: (2 << 30) / 100 * 80 };
        assert!(!above(&s, 80));
        assert!(above(&s, 70));
        let huge = Segment { id: 0, aperture: true, limit: u64::MAX, resident: u64::MAX };
        assert!(above(&huge, 80));
    }
}
