# Quiet design system with a bounded dense mode, in plain CSS

The ticket screens, the Git module (modelled on Fork) and the Work group screen had grown three visual dialects. We unified them on the ticket module's Quiet language, with a dense mode only for the Git module, the assignment inspector and diffs, because one language everywhere left Git too sparse and the native-tool look made the rest of Forge noisy. Dense mode may tighten rows and add pane headers, but never changes buttons, fields, tabs, selection or colour meanings. Of three prototyped readings, "Quiet + ghost" (filled secondary buttons and fields, unframed panes with header bars, segmented mode switches) won.

**Amended by FG-326:** the assignment inspector is no longer dense. An open work group became a run list beside one conversation that is read like a chat, and dense type made its prose hard to read. The conversation is Quiet; only its tool blocks and diffs stay dense.

Styling stays plain CSS: role-named tokens in `src/design/tokens.css` and shared classes in `src/design/components.css`, specified by [the style guide](../design/style-guide.md). Tailwind is installed but was never used beyond its reset, and adopting it would have meant restating every rule as utilities in markup, so it is removed rather than adopted.
