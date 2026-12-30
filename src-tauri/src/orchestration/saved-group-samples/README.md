# Saved work group samples

One paused and one stopped work group as Forge 0.19.0 saved them in `work-groups/`, in format 1. Only the machine's paths were replaced by `/sample` and the JSON indented.

Every later version of Forge must keep opening them (ADR 0020): an update never costs the operator a saved group. `every_version_opens_the_saved_group_samples` in `runtime_saved_groups_tests.rs` checks it. When that test fails, fix how Forge reads saved groups; do not change these files. When the format changes, add samples of the new one beside them.
