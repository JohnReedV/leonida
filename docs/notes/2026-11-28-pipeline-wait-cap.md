# A cap on the waiting for one pipeline (LEONIDA_PIPELINE_WAIT_CAP_MS)

A draw whose host pipeline is not made yet waits for it within the frame's budget
(`LEONIDA_PIPELINE_WAIT_MS`, 500 ms). A pipeline that never gets made takes that whole budget in
every frame it is drawn with. `LEONIDA_PIPELINE_WAIT_CAP_MS` sets how long one pipeline is waited
for over all frames together; past it, its draws are dropped without waiting until it is made.
Passes over the screen have their own budget and are not capped.

Off by default (unset or 0: no cap), because a capped pipeline's draws are dropped. Ported from
klbf-lab 4c79ac5 (PastiiJay2, #120), where the cap is 5000 by default: on Proton six ray-traced
shadow pipelines were never made and the game ran at 1.8 fps.

The other half of their item, picking the high-performance adapter through DXGI 1.6 (1eb1b47, for
laptops with an integrated GPU, #47), is not ported: the base already picks the card
`LEONIDA_ADAPTER` names, else the card the monitor is on, else the one with the most memory of its
own, and only then Windows' default.

## Measured

Nothing in the game yet. A unit test pins the default (no cap) and the parsing. To compare on a
card: a `scripts/measure-run.ps1` run with the cap set to 5000 and one without, checking that the
frame time stays the same where every pipeline gets made.
