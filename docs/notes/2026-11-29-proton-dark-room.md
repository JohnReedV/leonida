# R-1: light the first Proton gameplay room without local program names

The existing diffuse light stand-in was enabled by the NVIDIA swap profile but did nothing unless
the player supplied the title's program names in a local file. The first gameplay room therefore
had almost black walls and furnishings outside the direct sunlight. This change recognizes the
three diffuse passes from the resources each translated compute program uses and the dimensions
and formats of its bound output. It captures the descriptor tables rebuilt for those passes before
recording the stand-in. Explicit `LEONIDA_AMBIENT_PROGRAMS` entries still take precedence.

`LEONIDA_AMBIENT_AUTO=1` enables recognition; it has an effect only when `LEONIDA_AMBIENT=1`
also enables the stand-in. The `proton-ambient-auto` profile, selected by the opt-in `proton`
preset on NVIDIA, sets both. The optional reflection miss pass still requires a local
program name. The automatic match does not embed title program names or shader hashes.

## Measured in gameplay

Baseline main `9bf096d` and the changed build on that base, Intel Core i9-14900KS, RTX 5090, NVIDIA
580.173.02, Pop!_OS 22.04, Steam Proton 11.0 with a locally patched vkd3d-proton, Series X,
3840x2160 virtual display. Each run used a separate clone of the same saved state and cache,
offline, and reached the first room. The baseline selected `proton` with no local program names.
The changed build selected the same profile with automatic recognition. A separate current-main
run with local names confirmed that the stand-in itself could light the room.

At 600 frames into gameplay, a fixed region of the room's right wall had mean RGB intensity
9.02 with the baseline, 24.37 with local names, and 23.94 with automatic recognition. The share
of that region below intensity 16 fell from 93.0% to 15.9% with automatic recognition. A fixed
region of the left wall rose from 7.32 to 26.74. The captures were visually checked: the walls,
bunks and other room surfaces became visible, with a similar result from the manual names and
the automatic path. All three stand-in passes ran at the start of gameplay. The automatic run
continued to 1,000 gameplay frames, and forward and camera input injected after the 600-frame
capture changed the later view. No native GPU wait exceeded the 1.5 second test guard.

Between the 600 and 1,000 frame captures, the baseline took 59.98 seconds (6.67 fps, about
150 ms per frame), the manually named run took 53.81 seconds (7.43 fps, about 135 ms), and the
automatic run took 82.55 seconds (4.85 fps, about 206 ms). These are single runs; caches and
scene timing may differ, and the baseline did not receive the later movement input. They show
the observed gameplay rate, not a controlled estimate of the stand-in's cost. The visual gain is
the reason to include it in the Proton preset despite the slower automatic run.

This estimates diffuse indirect light from the visible scene. It does not restore ray-traced
bounce light or shadows, and other rooms, cards and title builds were not measured. A changed
resource layout may fail to match or could match another pass; the profile remains limited to
the tested Proton/NVIDIA path while that is checked.
