# S-4: a blocking fence wait waits until the value is reached

A fence's `SetEventOnCompletion` with a null event is a blocking wait in D3D12: it returns once
the fence reaches the value. Main gave up after 250 ms and returned `E_NOTIMPL`, which the title
can read as a lost device. With the switch below on, the wait blocks until the value is reached,
in 10 ms slices.

Past 2 s it logs once and releases what the queues hold, the way a present does. With the async
submission line on (it is in `base` through `LEONIDA_ASYNC_SUBMIT=1`, and in `nvidia-swap`
through `LEONIDA_THIN=1`), that release used to only wake the line, which went past an unmet wait
only when a present stood in it. The line now also takes a force: entries put in before the force
go past their unmet waits, entries put in after it still stand at theirs. The force follows
`LEONIDA_WAIT_FORCE`, on unless set to 0, the same as a present's.

Ported from trustno1-coder/VIctory-NVIDIA ce149902 (PR #905), fitted to `fence.rs`, `queue.rs`
and `queue/behind.rs`. The force in the line is ours.

Switch: `LEONIDA_FENCE_BLOCK=1`, off by default; only `1` turns it on. Off, the wait is main's:
250 ms, then `E_NOTIMPL`, and the line never takes a force. It is off because of the two things to
watch below, measured on one card only. Turn it on where a run logs `blocking fence wait timed
out`, and measure before it goes into a profile.

## Measured

RTX 3080 12 GB, driver 621.24, Ryzen 7 7800X3D, 32 GB, Windows 11. Unattended runs of
`scripts\measure-run.ps1` with `nvidia-swap` and a local profile that leaves out two passes,
before = main at 30ab54a0, after = this item. Same save for both.

| Scene | main ms a frame | this item ms a frame |
|---|---|---|
| Opening cutscene, warm library | 71.6, 86.5, 91.8 | 91.4, 98.4, 89.2 |
| Play from 360 s, pipeline library moved aside | 98.0 | 81.8 |
| Automatic profiles only (`base`) | 232.5 | 231.9 |

Runs were interleaved and the later main runs were slower. Taking only runs with no pipelines
left to build, the cutscene means are 93.8 (this item) and 89.2 ms (main): inside the about 5 ms
spread one run has, and main alone spread 20 ms. The cold play figure is one run each, so it
proves nothing. No speed change shown either way.

Stability: no crash report and no device loss in any run, before or after. The opening reached
play in the cold and automatic runs on both builds. The picture matched main in the shots that
could be compared.

The failure this fixes never happened on this PC: main logged no timed out blocking fence wait in
11 runs, and this item logged no wait past 2 s in its 6. The title does make null-event waits
that are not yet met, a few per run, and on main they all finished inside 250 ms. So this closes
a crash or device-loss path that was not seen here.

Two things to watch, both guesses: the longest single frame was higher in 4 of the 5 runs that
could be paired (one frame each, p95 and p99 match), and the wait now settles the queues on every
10 ms slice under `nvidia-swap`, where the old code did it once. A reviewer may prefer settling
once, or every 100 ms.

## Not measured

Other NVIDIA cards, AMD and Intel. Whether the title ever blocks past 2 s, and so whether the
force ever runs in game.
