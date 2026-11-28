# U-8: restore normalized loop back edges under Proton

The renderer replacement dropped the earlier single-latch normalization from
`e1bc755` and `37cdd20`. The current emitter can again give a loop header several
back edges, or give one block back edges to two headers; empty-latch folding can
also recreate the latter shape. Investigating whether this accounts for the
persistent pipeline backlog observed on NVIDIA/Proton. No improvement is claimed
yet; native compilation and input-responsive gameplay must be validated.
