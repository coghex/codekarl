# Tooling decisions and recovery

## What Pijul buys us

Pijul records changes with identities and explicit dependencies. Independent
changes can commute without being rewritten to new change identities after each
integration. It can still report conflicts, and changes without textual
conflicts can still interact incorrectly. Combined-state checks establish an
accepted result.

This project uses local Pijul repositories only. It pins beta.24 and tests the
CLI behaviors it relies on. Upgrading Pijul is a deliberate tooling change.
Use its default Cargo features when installing; beta.24's no-default-features
build failed in its log implementation during setup.

## The review-gated acceptance transaction

`ck issue new` creates a versioned issue specification in the sibling metadata
repository. An issue becomes ready after fresh independent review of its spec
from another model family. Starting with CK-542, the expected class at high
effort is S for issue spec review and A for workers, submission reviewers and
integration reviewers. Review receipts record any `off_class` history for
audit. Contract or acceptance criterion edits create a new revision and make
the old receipt stale.

`ck record -m MESSAGE --issue CK-N[,CK-M]` records code with immutable,
session-verified provenance. Once activated, `ck pijul record` is disabled;
raw Pijul changes without provenance are treated as unknown authorship and need
both reviewer families.

`ck submit --issue CK-N --spec DESCRIPTION` captures a clean worker state and
binds its issue revisions, patch closure, files, authors and fingerprint in a
manifest. Reviews bind that exact manifest and fingerprint. A revision must
explicitly supersede its predecessor; previous approval does not transfer to
changed code. Unknown, human or mixed-family authorship needs approval from
both families, each by a reviewer independent of every author.

`ck batch prepare` freezes only eligible submissions, builds their combined
candidate, and runs the planned checks selected by the union of member changes
against the frozen base. The selected groups and reasons are bound to the CI
receipt. Independent groups may be split after
a failed combined run; each passing subset is a new candidate. The CI lock is
released while the validated batch waits for integration review. Changed
membership or code needs fresh CI and integration approval. `ck batch publish`
rechecks the base, manifests, captures, reviews and receipts under the state
and metadata locks before atomically replacing the accepted pointer. It refuses
a batch that was cancelled, rejected or failed, even one approved before that
(CK-865): such a batch is over, and a new one is prepared.

**Single-submission batches (CK-38).** If the batch has exactly one member and its candidate is byte-identical to the
approved capture, `ck batch publish` needs no separate integration review. Under the publication locks it requires the
member to be eligible with fresh AI submission coverage (an owner sign-off alone does not count), the base and patches to
match, CI to have passed, and the CI log, bound at prepare, to have one valid recipe header and finite step timings (no step-duration bound since CK-537). Otherwise it refuses and asks for an integration review. The pointer records `basis: single-submission` with the
submission receipts and the timing evidence. `ck batch status BID` shows the expected basis beforehand; it is advisory.

Only batch validation holds the project CI lock, so one batch validates at a time;
a manual `ck check` holds no project lock, and a manual full check builds in its
own `target/ck-full/<n>` slot.
Cargo may use several compiler threads within a check. This is a local trusted-code workflow, not a
sandbox for hostile patches. Code, tests and build scripts execute as your
user. Integrity checks prevent accidental state drift, not intentional bypass
by an actor who can edit the gate or its state directory.

## Check levels and timeouts

The checks are a catalog of groups in `tools/check.py` (CK-77, modelled on the owner's moskophoros validation). Each group has an id, a
category (`floor`, `affected`, `optional`), its exact commands and the paths that affect it, and a class: plain, GPU, or opening real
windows. Window tests ignore keyboard and mouse input by default; `glfw.window-focus` is the explicitly owner-scheduled focus group.
A group's class covers every command it starts, nested checks included.

- **`ck check --changed`** (the planned check, used while working and before recording): compares the copy with the accepted base and
  runs the floor groups plus every affected group a changed path matches, printing every group as run or skip with the reason. An
  unclaimed path or a change set it cannot compute runs every affected group (it fails wide); a new untracked directory counts as touching
  the directory itself. `--group ID` adds a group, `--plan` prints the plan without running it. The window groups of one backend are
  selected only by that backend's own paths, so work on one backend never opens another's windows. A manual planned run calls itself
  `recipe planned`; batch validation uses the same planned recipe with `--batch`, binds the changed paths and selection to the CI receipt,
  and verifies them against the validated candidate before publication.
- **Groups of the full level only** (CK-893; owner, 2026-12-31: lighter required tests). `rust.app`, `rust.app-default` and `economy.core` have
  the category `full`: no planned check selects them, not even one that fails wide; `ck check`, `--fast` and `--group` run them. After each
  publication ck-manager runs the three on the published copy in the background, nobody waits for them, and a fault is mended in the next
  batch. `unittest-batch`, `-check`, `-bootstrap` and `-lease` are planned only when the gate's own tools or those groups' test modules change.
- **Two links beyond a group's own paths** (CK-263; owner, 2026-11-10: "ok fine, add the three links"; the third, from
  the economy to the application tests, ended with CK-893). They amend the owner's "tests
  by crate" rule (CK-186) and the rule that a change to the shared configuration or scripts selects no native window group, only as far
  as stated here:
  - a change under any Rust source directory the catalog test inventories (`RUST_SOURCE_DIRS`: the application and every crate) also
    selects `unittest-catalog`, whose guard inventory must list what such code reads;
  - a change to the shipped UI (`scripts/ui/`, `assets/ui/`, `apps/codekarl/src/ui_link.rs`, `apps/codekarl/src/ui_link/` or
    `apps/codekarl/src/window_api.rs`) selects `app.ui-witness`, an affected window group that runs only the two cases of the
    application's `windowed` target that drive the shipped UI script: the places list and the time bar, each in its quiet and typing
    variants. When `app.native-window` is in the same plan, `app.ui-witness` is skipped as "covered by app.native-window".

  Otherwise the owner's script rule stands: a change to the shared configuration or scripts selects no other window group
  (`native.window`, `app.native-window`, the `metal.window-*` groups or `render2d.metal-window`), and `config/` or `scripts/gameplay/`
  selects none.
- **Guards that read other files** (CK-84, from the milestone 3.5 guide): a test or build step that reads files outside its own group's
  paths, such as source scans, `unsafe` and symbol guards, hook-isolation scans, or native test support compiled by another crate, is
  listed in the catalog's guard inventory, and the files it reads select its group. Static guards that need no GPU or window run in their
  own plain groups (`metal.isolation`, `vulkan.isolation`, `unittest-catalog`), so an application edit runs them without opening a Metal
  or native window. A catalog test fails when a guard reads an unregistered input.
- **Vulkan is compile-only for now** (owner, 2026-11-09, `.pipeline/coordination/m9-design/owner-direction-vulkan-r1.md`). Until a
  native Linux machine with a real GPU is in the test loop, Vulkan on this Mac would only test MoltenVK, so the Vulkan GPU and window
  groups (`glfw.window`, `vulkan.gpu`, `vulkan.window`, `render2d.vulkan-window`, `vulkan.app`) are `optional` in the catalog (CK-238):
  no planned check, level or batch runs them, and they run only when named with `--group`. Vulkan must still compile: the Clippy floor
  builds it, and `glfw.core` and `vulkan.isolation`, which open no window or GPU, stay affected. New render features land on native
  Metal. Their Vulkan port is one catch-up issue per milestone (CK-239 for milestone 9), and the owner has parked it and all Linux work
  until they say so.
- **`ck check`** (full): every floor and affected group once, except `app.ui-witness`, which is in no level: the full and fast levels
  run `app.native-window`, which includes those cases. Two groups are **owner-only** (CK-513) and in no level, planned check or batch:
  `travel.scale` checks reachability from every place in Ireland, and `methods.year` runs eighteen year-scale tests (CK-509: a
  test that steps 365 or more simulated days of the shipped game, a shipped scenario, the economy soak or a fixture it builds):
  twelve of the `codekarl` library (the yearly method checks, ten years of the shipped game and the soak's years, the shipped
  scenario's year in the economy and the game, and the fixture years) and six of the `ck-economy-world` crate (CK-668, CK-676: two
  years of the shipped-levels fixture and of the herd fixture, fed and unfed, a year of production with and without category
  labels, and two and five years of switching). These tests carry `#[ignore]` naming `methods.year`, so `rust.app`, `app.long`
  and `economy.core` skip them.
  They run only when the owner asks for them specifically, with `--group methods.year` or `--group travel.scale`. An agent never adds
  either group to a planned check to widen its coverage, and never runs a test of either group in any form (the group, a test by name, a witness, or a capture or regeneration of a yearly
  reference), and reviewers do not ask for them. A change expected to move a yearly reference (a daily trace, a yearly digest,
  a soak CSV) reports which one and why, and leaves it as it is. The rendering scale runs, GLFW focus cases, and Vulkan GPU and window groups run only when requested
  by name. The full level sets `CK_REQUIRE_FULL_SPEC=1` for the all-features
  Rust groups, so a skipped or unavailable Metal case fails. The manager runs this level once at milestone completion. If no eligible
  submission remains, keep the existing empty-batch refusal and run `tools/ck check` on a clean accepted copy, retaining the log as
  milestone evidence.
- **The Python groups of a batch run three at a time** (CK-842). In the combined check they run in three fixed rows (`UNITTEST_ROWS` in
  `tools/check.py`), each with its own temp folder and its own time limit. A new Python group must be put in a row. What they say is
  printed when all have ended, in the usual order. If one fails, the others are ended and called `cancelled`. Manual runs go one after
  another.
- `--fast` runs the full level's groups without the build slot or `CK_REQUIRE_FULL_SPEC`.
- `--quick` runs formatting, Ruff, ShellCheck and the file size check, which refuses a tracked file over 95,000,000 bytes.

Every step has a 3-hour watchdog (CK-893; 15 minutes before), the owner-only groups (`methods.year`, `travel.scale`) included. When a
watchdog fires the check kills the
step's process group and exits 75, which the gate treats as an infrastructure failure rather than a patch failure. A failed `doctor`
or `doctor.graphics` step exits 75 too (CK-800): it examines the machine, not the patches. Where a patch changed a pinned tool version or the
doctor itself, that patch is the cause. The doctor runs before every
other step (CK-864), so a missing or wrong tool is named before a step fails on it. `--quick` runs without it. The exact catalog
(groups, paths, commands, classes) is in `tools/check.py` and its worker report,
`.pipeline/coordination/runtime-m3/ck77-worker-result.md`.

## Garbage collection

`ck gc` is a dry run that classifies every checkpoint, build output directory,
worker build output, capture and record as a candidate, in use, protected or
report-only, and removes nothing. `ck gc --apply` recomputes that plan under the
state and metadata locks, takes each candidate's exclusive lease, moves it to
`.pipeline/trash/` and then deletes it. It removes superseded lease-capable
checkpoints outside the retention window, their build output, and worker-copy
`target/` directories whose copy has no process cwd or open file and whose
contents have been idle for at least six hours. For worker output it takes the
exclusive worker-directory lease and rechecks process use and age before rename.
Builds must hold the shared worker-directory lease; an external unleased build
that starts after this recheck is outside the guarantee. Captures, records,
worker source, `.pijul`, patches and evidence are never removed. Pre-lease
checkpoints remain report-only, and gc refuses while any recovery condition
exists (an unfinished publication or unreadable record), naming its repair
command.

After a command advances the accepted pointer, the controller starts detached,
best-effort `gc --apply` after releasing publication locks. The log at
`.pipeline/maintenance/gc.log` records the plan, removals and refusals. The
publication result never waits for or depends on this run; another automatic
run is skipped while one is in progress. Workers and reviewers may execute GC
only against disposable fixture hubs, never the shared project hub.

## Failed batches

Read `ck batch status BID`, the candidate log and the structural conflict
report. A failed subset is quarantined.
A check that exits 75 quarantines nobody: mend the machine and prepare again. A dependent corrective submission must
explicitly supersede the affected live submission and include its prerequisite
patches. It receives new review and full validation. Independent submissions
and their approvals remain eligible when their exact manifests are unchanged.

An integration rejection is recorded with `ck review batch BID --verdict
rejected --report FILE --blame CK-SUBMISSION...`. Only blamed submissions are
quarantined; docs queued during the batch drain onto the unchanged accepted
code. Cancellation is explicit with `ck batch cancel BID --reason REASON`.
Nothing publishes after validation alone. The removed `ck accept` command
refuses and directs the operator to prepare, review and publish.

## Ordinary documentation

`ck docs --from COPY -m MESSAGE README.md docs/example.md` records ordinary
documentation as a real Pijul patch. It publishes immediately when no code
batch is active and otherwise queues the patch. After code publication, queued
documentation drains in FIFO order onto the newly accepted code. If validation
fails, a batch is cancelled or integration rejects it, queued docs drain onto
the unchanged code.

Conflicted and dependency-blocked docs remain visible in the queue and are
never dropped. `ck docs resolve DID` creates a working copy with the recorded
conflict. Resolve the documentation there, then run `ck docs resolve DID
--record -m MESSAGE`; the resulting resolution is queued with its original
patch as one group. `ck sync` updates a clean working copy; it refuses to
discard unaccepted code changes.

## Interrupted commands and recovery

Batch prepare, review and publish are separate durable operations. Before the
publication intent, an interruption publishes nothing. After publication
intent, rerun the same publish command to verify the recorded state and finish
publication; never edit an accepted pointer by hand. The docs journal records
pointer ancestry so recovery preserves docs already published after a code
checkpoint.

Bootstrap uses the reviewed helper in its immutable submission capture. It
freezes the legacy pointer and queue, installs a hold tombstone, and runs the
full candidate check without publishing. The helper then waits for integration
evidence. Publish verifies the saved base, candidate, CI receipt, manifests,
review evidence and helper bytes under the publication locks before writing
the final tombstone and v2 pointer. The final tombstone prevents old controller
copies from writing state after activation.

If bootstrap validation fails, an interrupted prepare is recovered, or the
operator cancels, the helper restores the saved legacy pointer and drains docs
captured during the hold. A crash during restore is resumed by `cancel` or the
next `prepare`. A crash after the final tombstone is resumed by the same
publish command, which re-verifies the candidate and evidence before installing
the v2 pointer. A hold, tombstone or inconsistent pointer is a stop condition;
do not edit it manually.

The CI lock descriptor is inherited by validation subprocesses, so interrupting
their parent does not admit another CI job while checks are still running. The
kernel releases the lock after its last holder exits; there is no stale PID
lock to delete. These guarantees cover process interruption, not power loss or
damaged storage. Keep the accepted pointer, referenced checkpoints, receipts,
queue captures and Pijul databases in backups, together with the sibling metadata
repository `~/work/codekarl-meta` (issues, specs and review receipts); see the README.

**Ctrl+C on `tools/ck check`, `cargo` and `pijul` (CK-327).** `tools/ck` runs these three as a child process,
with a private signing agent (`ssh-agent`) in a temporary directory. The terminal sends Ctrl+C to the whole
foreground group, so the child gets it as it would without the launcher and handles it in its own way: the game
shuts down cleanly. The launcher catches the signal and goes on waiting for the child. It does not stop the
child or wait less for it, and it prints nothing of its own. Before CK-327 the interrupt was raised in the
launcher, which printed a Python `KeyboardInterrupt` traceback after the game had shut down.

When the child has ended, the launcher stops the agent and removes the directory, as on any exit; a Ctrl+C
during that step is ignored. Its exit status is the child's: the child's exit code, or 128 plus the signal's
number when a signal ended the child (130 for Ctrl+C), as a shell reports it. The other commands are not run
this way: for them `tools/ck` replaces itself with the accepted controller, and what that does at an interrupt
is unchanged. Two tests in `tests/test_bootstrap.py` (`test_c32_…`) send the interrupt to the launcher's process
group, with a child that exits 0 after it and with one that the signal ends.

**Temp folders of test runs (CK-654).** Each step of `tools/ck check`, and each `tools/ck cargo test`, `t` or `bench`, runs with `TMPDIR` set
to a new `ckt-…` folder, which is removed when the run ends. To look at a test's files, have the test print what matters. If the run's
processes could not be ended, or the folder could not be removed, one line names the folder that was left. A run ended by SIGKILL also
leaves its folder; macOS clears it after about three days. These cargo commands run in their own process group with no terminal input;
Ctrl+C ends the group and gives status 130. A test program started without `tools/ck` is not covered.

## Metal and Cargo

The boundary is `Rust -> extern "C" -> Objective-C -> Apple's Metal framework`.
Objective-C uses ARC and autorelease pools. The opaque retained context has one
Rust owner; Drop releases it. The wrapper is neither Send nor Sync. The
bootstrap probe waits for completion before returning CPU-visible results. An
asynchronous renderer needs a separately designed resource-lifetime model.

The GPU crate's build.rs invokes Apple's clang to compile bridge.m into a
static archive, then Apple's Metal compiler to produce IR and a .metallib.
Cargo embeds that compiled library into the executable with include_bytes!.
Loading it and creating a Metal pipeline at runtime can still involve
device-specific driver work; the application does not compile MSL source at
runtime.

The Rust toolchain is pinned. Xcode and the SDK are reported in each validation
log but are not vendored or fully pinned. The build targets the native Mac's
architecture; cross-compilation is not configured. Development targets the current Mac
only (owner decision, 2026-10-17): `.cargo/config.toml` forces
`MACOSX_DEPLOYMENT_TARGET=26.0` for every Cargo build, and the GPU crate's build
script passes that one target to the native bridge, the shaders and the Rust
link. An exported shell value cannot change it. Older macOS versions are not
supported or tested.

**Shader debug information and profiling.** Shader debug information follows
Cargo's debug-info setting: dev and test builds embed the shader source and line
tables in the metallib (Xcode's Metal debugger and Instruments can show source
lines), and release builds carry neither. `cargo build --profile profiling` is a
release build with line tables for Rust and shaders, for Instruments. The
`shader_debug` test checks the embedded metallib in each case.

References: [Cargo workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html),
[Cargo build scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html),
[Apple's precompiled shader libraries](https://developer.apple.com/documentation/metal/building-a-shader-library-by-precompiling-source-files),
[Pijul manual](https://pijul.org/manual/).
