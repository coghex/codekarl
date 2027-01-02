# Working copies

An independent editable copy starts at the accepted checkpoint. From the hub,
run `tools/ck worker <name>` and verify the isolated path under the hub before
editing. Use explicit working directories to keep the session. Reconcile
unexpected worker state before making changes, instead of resetting it.

Before changing code, state the behavior and add meaningful spec coverage
where needed. `specs/` contains executable contracts. `tests/` exercises
acceptance with real Pijul repositories. The Rust CLI spec
(`apps/codekarl/tests/cli_spec.rs`, reading `specs/bootstrap.json`) and native GPU
test (`crates/gpu-metal/tests/gpu_probe.rs`) exercise the built program in
`cargo test`.

Follow the [planned check](checks.md#check-levels) before recording. Track
new files with `tools/ck pijul add --recursive <paths>`, then record code with
`tools/ck record -m "message" --issue CK-N [paths]`. The approved record hook
runs formatting and Python lint checks. If `pijul.toml` changes, inspect its
hooks before explicitly reapproving them with `tools/ck pijul hooks approve`.
See the [review gate](review-gate.md#authorship-and-independence) for provenance.

Keep one concern per patch and per submission. Give independent work separate
submissions. See [tooling](../../docs/tooling.md) and [the worker skill](../ck-work/SKILL.md).
Use `tools/ck sync` to update a clean copy after publication. A successful sync sets the default
remote to its accepted checkpoint so pulled patches are distinguished from the copy’s own work.

## Documentation

Ordinary documentation is ungated. Publish README.md and docs/**/*.md using
`tools/ck docs --from COPY -m "message" PATHS` as soon as ready. This is the Pijul
equivalent of the owner's docs-push policy; do not use the Git-only docs-push
command here. Keep executable Markdown (including AGENTS.md, skills, commands,
and any documents consumed by tests or tools) outside docs/ and pass it through the code
gate. The docs lane must never change code. For a stale docs copy, sync before
editing again; do not overwrite newer accepted text.

`docs/archive/` is history: closed records, finished plans and review verdicts. Read it only when asked
or when tracing why something was decided, and never treat it as current behavior. `.rgignore` hides it
and the guide's reports from search (`rg --no-ignore` reaches them). Move a document there with
`tools/ck docs` once its work is accepted. Never list docs paths in `.ignore`: Pijul would stop tracking
them.

Ordinary docs queue during batch review or CI. They publish after the code
pointer advances. Failure and cancellation drain them onto the unchanged code.
Use `tools/ck docs flush` to recover and `tools/ck docs resolve` for retained
conflicts.

## Suppressions and comments

A suppression is the exception and carries its reason on the same line: Python
`# noqa: CODE  # reason` (a bare or unexplained `noqa` fails
`tests/test_lint_policy.py`); Rust `#[expect(lint, reason = "...")]`, never
`#[allow]`; shell: a comment line giving the reason directly above a separate
`# shellcheck disable=SCnnnn` line (the recipe runs `shellcheck --severity=style` with
no global exclusions). Global exclusions and ignores in `pyproject.toml` carry a
comment giving their reason. Comments explain why, not what.

## When something fails

- Lock busy (`Already running`, `Timed out waiting for state.lock`): the message names
  the holder's pid and command. Wait, or inspect a batch with `tools/ck batch status BID`.
  Never delete a lock file: a child that inherited the descriptor can hold the lock
  after its parent exits.
- Dirty copy (`Record or remove pending changes in ...`): inspect with
  `tools/ck pijul status` and `tools/ck pijul diff`. Keep work by recording it
  as described above. Discard a change only deliberately with
  `tools/ck pijul reset <path>`.
- Quarantined submission (`Closure contains quarantined submission ...`): read
  `tools/ck batch status BID` and follow the
  [submission revision procedure](review-gate.md#submission-and-acceptance).
- Stale tooling: `tools/ck doctor` names the expected and found tool versions and the
  install command (`tools/bootstrap`); install, then rerun the check.
- Malformed or unfinished state: `tools/ck meta recover` repairs the metadata
  repository; `tools/ck gc --apply` refuses, naming the recovery command
  (`tools/ck batch publish BID`, `tools/ck docs flush`, the bootstrap publish recovery),
  when a record is unreadable or a publication is unfinished. `Accepted checkpoint was
  edited` means restore it from backup and do not sync.
- Collected checkpoint (`controller checkpoint was collected; rerun the command`):
  rerun the same `tools/ck` command. `tools/ck batch status BID` shows a collected
  candidate as `collected`; its receipt stays valid evidence.

## Build folders

Run `tools/ck cargo clean` in your own copy as soon as a newer copy replaces it, its submission
is accepted, withdrawn, or replaced, its work rests, or before clearing its tab. Keep logs and
evidence outside `target/`, moving any existing evidence out before cleaning. Keep one build folder
per worker. A second is allowed only for a direct comparison and goes away as soon as it ends.
Clean the build folder only. Preserve the copy, sources and patches. Managers sweep accepted
build folders after publication. Below 100 GB free, clear old folders before starting another
full test run. Batches still need 50 GB free.

## Garbage collection

`tools/ck gc` is a dry run. It deletes and writes nothing. Read its report first. The manager or
owner may run it manually on the real hub. Workers and reviewers use disposable fixture hubs.
After a pointer advance, the controller starts detached, best-effort full collection and the
owner's optional post-publish hook. Successful `ck submit`, `ck withdraw` and `ck worker` request
only worker-target and authorized trash cleanup. Both triggers run after transactional locks
are released, and simultaneous triggers in one command use the full scope. Automatic collection
logs to `.pipeline/maintenance/gc.log` and skips overlapping runs.

Full collection considers superseded lease-capable checkpoints outside the retention window
(seven days plus the three newest of each kind), their `target/` folders, worker `target/` folders
and authorized trash. A worker copy whose own launcher takes a Cargo shared directory lease is
eligible after one idle hour. A lease-capable copy can also qualify immediately when its recorded
patches indicate accepted, withdrawn or superseded work. The finished-copy heuristic describes
a rebuildable cache and does not inspect unrecorded edits. Copies with older or unreadable
launchers keep the six-hour idle window and process scan.

Collection takes the exclusive worker lease and rechecks capability, eligibility and process
activity before the atomic rename into trash. Both `tools/ck cargo` paths pass the shared lease
to Cargo and its descendants. Commands run outside that wrapper can start after the process scan
without a lease. Measurement, queue and event reads, process scans and trash deletion run outside the gate locks.
The collector confirms the metadata snapshot under the locks. A queue update during a sweep
allows one retry with a fresh snapshot. A recovery condition prevents new renames, and an initial refusal removes nothing. Sources,
patches, evidence, captures, records and the current checkpoint's source are preserved. Pre-lease
checkpoints and their build output remain report-only.

## Pijul equivalents

Use `tools/ck pijul <command>`: `status` (what changed), `diff` (the changes), `log`
(history), `change HASH` (one patch), `credit FILE` (who wrote each line), `add` (track a
new file), `move OLD NEW` (rename and keep history), `remove PATH` (untrack; the file
stays on disk), `reset [PATH]` (discard unrecorded changes). A plain filesystem move
shows as a deletion plus an untracked file: use `move`. Submitted and accepted patches
are immutable. See [submission revisions](review-gate.md#submission-and-acceptance).
