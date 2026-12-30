---
status: accepted
---

# The ticket list pages each stage group separately

The ticket list is always grouped by stage, but it paged as one stream in the chosen sort order. Each page added tickets to every stage group, including groups above the one being read, so loading more, and especially loading as the operator scrolls, filled groups out of sight and left an open group showing only some of its tickets with no sign that more existed.

Each stage group now pages on its own: its own query filtered to that stage, its own cursor, and its own load-as-you-scroll trigger at the end of the group. A collapsed group loads nothing until it is expanded, and keeps what it loaded when collapsed again. Stage headers show exact totals for the current view and filters from one call that counts every stage, so collapsed and partly loaded groups still show their real size. With filters on, the totals decide which groups open automatically. Trash pages the same way.

Considered options:

- **One stream, keeping the view steady while rows are inserted above it.** The screen stops jumping, but groups above still fill unseen and an open group's contents still depend on how far the rest of the list was scrolled.
- **"50+" counts from the loaded pages instead of a totals call.** No backend change, but collapsed groups, which load nothing, would have no count at all.

Consequences:

- Opening the list makes one request per expanded stage group plus the totals call, instead of one request.
- A ticket moved into a group lands at its sorted place, which may be in the part of that group not yet loaded; the stage-change message confirms the move.
