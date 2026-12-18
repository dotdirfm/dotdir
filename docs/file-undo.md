# Undo a file operation

With focus in a file panel, press Cmd+Z on macOS or Ctrl+Z elsewhere.
**F1 → Undo Last File Operation** lists the paths before you confirm.
Both panels use the same window history. In an editor, undo still edits text.

- A same-volume move or rename returns the item to its original name.
- Undoing a copy or creation sends the new items to the system Trash.
- On macOS a move to Trash can be reversed if the system returns a path
  and DotDir can verify the item. On other platforms use the system Trash.

Only confirmed changes are recorded. The history holds up to 16 groups in
memory. Overwrites, merges, permanent deletes and remote operations have no
safe inverse here. A group can be unavailable for large selections or trees
(over 128 pending items or a 10,000 descendant inspection budget), changed
files, missing permissions, swaps or case-insensitive name collisions.
Implicitly created parent directories may remain. A move between devices
may change identity and be excluded.

Undo checks all paths first, then rechecks each immediately before changing
it. Another process can still intervene. If interrupted, check both panels
for completed moves. DotDir never replaces an occupied original path or
attempts a destructive rollback of a partially completed group.
