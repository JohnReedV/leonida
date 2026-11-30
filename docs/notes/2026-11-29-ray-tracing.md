# R-1: restore the address, builder and traversal path

Independent implementation in progress on main `5d7cacf8`, at the tester's
request. Scope: correct descriptor address handling, complete structure
building and traversal, and validate real ray-traced lighting in the intro
and first gameplay room. R-1 remains open until that works end to end.

PR #22 and its review identify relevant address-handling pitfalls, but its
older implementation is not being applied. Current main already decodes
acceleration-structure addresses for fixed descriptor tables; computed heap
addresses and the builder's exact wave behavior need fresh validation on this
renderer. Existing notes describe older renderer revisions and are evidence
to investigate, not proof of current behavior.

New behavior will remain behind an off-by-default switch during validation.
Tests use authored inputs. All game inputs, logs, captures and converted
shaders remain outside the repository. No performance or lighting improvement
is claimed yet. Investigation and implementation are AI-assisted.
