# Aperture segment back-off (`LEONIDA_SEGMENT_TIGHT`)

Ported from PastiiJay/klbf-lab: e1414ec, 680c779 and f4c71c1 by kyoto, 4c3d1bd by
HandshakeHackin. Not measured on AMD by us: we have no AMD card.

## What it does

The graphics kernel splits a card's memory into segments. The system-memory
(aperture) ones are left out of DXGI's budgets. On an RX 6700 XT in a 32 GB PC,
klbf-lab found one of 2 GB holding the driver's command buffers (1 MB and more
per command list). While submissions were sent ahead, lists were made faster
than flights gave them back, the segment ran full and the device was removed
during the first world load.

With `LEONIDA_SEGMENT_TIGHT=<percent>` the host asks `D3DKMTQueryStatistics` at
most every 100 ms whether an aperture segment holds more than that share of its
limit. While it does (until it falls 10 points below), every flight lands as it
is sent, idle host lists past 64 and idle preludes past 16 are let go with their
command memory. Start and end are logged.

Off by default: unset, 0 or not a number means never, and then nothing is asked
or logged. The opt-in `amd` profile in `gpu-profiles.json` sets 80, the value
klbf-lab ended on (their earlier default was 85).

klbf-lab's figures (RX 6700 XT, their settings): with the back-off the world
load passed with no device removal in 180 s, 4.5-4.7 fps in the world; with
their prelude pool added, 5.5-7.4 fps and the back-off never fired.

## What was not ported, and why

- The prelude pool (f4c71c1, b6d692b): the base already has one
  (`PRELUDES`, `LEONIDA_PRELUDE_POOL`, taken at submission and given back at
  reset). Only its trim while tight was added.
- Landed lists reset at once with what they held retired behind the bury lag
  (867330f, `recycle_landed`, `take_held`): it changes every card's list
  recycling, and a base host list holds much more at reset (deferred work,
  scratch chunks given back to a pool, buffer states, twins, indirect
  arguments) than klbf's did. Splitting that safely needs its own review.
  The base still keeps the last `LEONIDA_BURY_LAG` landed flights' lists.
- klbf's `has_idle` gate (e1414ec): replaced upstream by 680c779, which looks
  at the segment on every send.
- The `callhook.rs` test lock in merge 71f50ab: loader code, owned by
  J!nX/sanchaton; it only serialises two loader tests. Left to them.
- `VICTORY_RELAY=0` by default on RDNA 2 device ids (klbf-lab issue #52):
  `gpu-profiles.json` cannot match device ids, so it is not set by any
  profile. Players with an RX 6000 card (device ids 0x73A0-0x73FF and
  0x7420-0x743F) who still lose the device can try `LEONIDA_RELAY=0`;
  klbf-lab measured 2.8 fps with it against 4.5-4.7 without, once the
  back-off held.

## Port changes

- `D3DKMTQueryStatistics` writes its result through the pointer it is given;
  upstream passed a shared borrow. The port passes a pointer from a unique
  borrow.
- The percent is capped at 100 and the default is 0 (upstream: 80).

If you try it, please report your card, driver, frame times and any device
removal in an issue, with and without the profile.
