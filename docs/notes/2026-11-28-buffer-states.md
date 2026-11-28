# State transitions for the host copies of title memory (LEONIDA_BUFFER_STATES)

The host copies of title memory (`crate::shadow`) rest in the common state, and every use in a host
list relies on implicit buffer promotion. That allows a buffer to be written, or read in several
ways, in one list; not written and then read. The meshlet cull writes arguments and counts that a
later dispatch of the same list reads, which upstream hung the RX 9070 XT.

With `LEONIDA_BUFFER_STATES=1` each host list tracks the copies it uses (`host/buffer_states.rs`):
root views, vertex and index buffers, buffer views (written through unordered access, read
otherwise), indirect counts, the argument clamps' sources, and the copies at their place in the
list (`host/place.rs`). Each draw, dispatch, clamp and copy is a command; where a copy's state
changes between commands the list records a transition, and within one command the write state
wins. The list's prelude moves each copy from common to its first state, and the list moves them
all back to common before it closes. Buffers read only through directly indexed heaps are not
tracked.

Off by default: a wrong state loses the device, on every card.

Ported from klbf-lab ae89047 (PastiiJay; upstream VIctory #334, fxceless/victory-fork #3). The
copies at their place in the list and the batched clamp are this tree's and had no klbf version.

## Measured

Nothing in the game yet. Unit tests of the state tracking (transitions between writes, reads and
copies; the write state kept within a command) and of the default. To compare on a card: a
`scripts/measure-run.ps1` pair with and without the switch on an RX 9070 XT, checking for hangs and
device removal around the meshlet cull, then the same pair on NVIDIA for frame time.
