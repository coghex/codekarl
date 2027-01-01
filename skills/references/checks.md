# Codekarl checks

## Owner-only checks

A year-scale test (CK-509) steps at least 365 simulated days of the shipped
game, a shipped scenario, the economy soak or a fixture it builds. Twelve
tests of the `codekarl` library and six of the `ck-economy` crate (CK-668,
CK-676) belong to `methods.year`. They are ignored in `rust.app` and
`economy.core`.

**`methods.year` and `travel.scale` are owner-only** (CK-513). No level,
planned check or batch runs them. An agent may run one only if the owner
specifically asks for it. This covers selecting the group with `--group`,
running a test by name, running a witness, and capturing or regenerating a
yearly reference. Reviewers do not ask for these tests in any form. When a
change is expected to move a yearly reference (daily trace, yearly digest or
soak CSV), report which reference and why, and leave it as it is.

## Check levels

Each group in `tools/check.py` has an ID, category and affected paths. The
doctor claims docs and editor files.

- **Floor** groups always run and open no windows. When selected (all
  levels except `--quick`), the doctor runs first, before every other step; the
  remaining floor groups are fmt, Ruff, ShellCheck, the file size check,
  Clippy, rustdoc and mypy.
- **Affected** groups run for matching paths. These include backend-neutral
  Rust tests (`rust.core`, `input.core`, `map.core`, `sim.core`,
  `render2d.core`, `resources.core`), Metal GPU tests without a window
  (`metal.gpu`, `app.metal-gpu`), Python test groups and chat CI. Native
  window groups open real windows and ignore keyboard and mouse input
  (`native.window` for Cocoa, `app.native-window`, `render2d.metal-window`
  and the presenter's `metal.window-*`). The shipped places-list and time-bar
  cases (`app.ui-witness`) are covered by `app.native-window` when selected.
  Rust source changes also run `unittest-catalog` to inventory those sources.
- **Full**-level groups (`rust.app`, `rust.app-default` and `economy.core`)
  do not run in ordinary planned checks (`--changed` or batches), even when
  failing wide; they run only in a full run, `--fast` or when named with
  `--group`. After each publication, the manager runs these three on the
  published copy in the background; nobody waits for them, and any fault is
  mended in the next batch.
- **Optional** groups run only when named. These include the owner-only
  groups, the scale runs, GLFW focus cases (`glfw.window-focus`) and the
  [Vulkan GPU and window groups](#rendering-and-architecture).

Run `tools/ck check --changed` before recording. The planned check compares
your copy with the accepted base, including recorded and unrecorded changes,
additions, deletions, both paths of a move, and mode changes. It selects the
floor and each affected group whose paths match. An unclaimed path or an
unavailable change set selects every affected group. A new untracked
directory counts as the directory itself without walking it. It selects
groups with a pattern inside it or a directory pattern containing it and
fails wide unless it lies wholly inside one group's directory pattern.

`--group ID` adds a named group and can be repeated. Used without
`--changed`, it plans without a change set. `--plan` prints the plan without
running checks. Each plan gives a run or skip reason for every group. Preserve
and report the whole plan with the result. A skipped Metal or window group
gets coverage at the milestone's full run, which also finds dependency
breakage. A planned run identifies itself as `recipe planned` and builds in
its own `target/ck-full/<n>` slot. Batch validation uses the same selection
against the candidate with `--batch`, holds `ci.lock` and binds its plan and
log to the CI receipt. Manual checks hold no project lock.

The **full** level (no flag) runs every floor, full-level and affected group once
(except `app.ui-witness`, covered by `app.native-window`). It uses
a dedicated `target/ck-full/<n>` slot and sets `CK_REQUIRE_FULL_SPEC=1` for the
all-features Rust groups. The Metal case must run, so a skip or unavailable
GPU fails. At milestone completion the manager runs this level once on a
clean accepted copy and keeps the log. If there are no pending submissions,
run it directly and use the existing empty-batch refusal.

`--quick` runs fmt, Ruff, ShellCheck and the file size check for the record
hook. `--fast` runs the full level's groups without the dedicated slot or `CK_REQUIRE_FULL_SPEC`.

Exit status is 0 for pass, 1 for failure, 2 for a refused command line and 75
for a step that reached the 3-hour infrastructure watchdog or failed `doctor`
or `doctor.graphics`.

## Rendering and architecture

Vulkan stays compile-only under the owner's 2026-11-09 decision until a native
Linux machine with a real GPU joins the test loop. A Mac run would exercise
MoltenVK. Defer MoltenVK performance work. The owner decides when Vulkan
groups and parity return.

- Land new rendering features on `native-metal`. Keep the Vulkan catch-up
  (CK-239) and Linux enablement parked until the owner says so
  (`m9-design/owner-direction-linux-r1.md`). Neither is a milestone gate, and
  the milestone does not dispatch a Vulkan port.
- Keep `glfw-vulkan` compiling. When a backend-neutral interface
  (`ck-render-2d` or `ck-window`) or shared GPU data format changes, update
  Vulkan as needed to compile. Clippy compiles every workspace target with all
  features. `glfw.core` and `vulkan.isolation` remain affected and open neither
  a window nor a GPU.
- Planned checks, levels and batches leave out Vulkan GPU and window groups
  (`glfw.window`, `vulkan.gpu`, `vulkan.window`, `render2d.vulkan-window`
  and `vulkan.app`). They use no GPU or window slots and do not block a
  submission. Name one with `--group` only at the owner's or manager's request.

Native Metal belongs in `crates/gpu-metal`, with a small C header,
Objective-C/ARC implementation and ownership-safe Rust wrapper. Compile
Metal source in `build.rs`. Keep GPU infrastructure independent of
`crates/render-2d`, `crates/resources`, `crates/sim` and `apps/codekarl`.
Discuss the design with the owner before adding a window system, ECS, renderer
abstraction or map representation.
