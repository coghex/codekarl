# Review and acceptance

## Eligibility

Post-activation eligibility for manager, worker and reviewer requires a resolved
known model family. Independent review also requires cross-brand coverage.
The gate records actual class, model, effort and any `off_class` audit metadata
and permits off-class or non-high-effort work. Pre-activation bootstrap
verification (`tools/gate/bootstrap_core.py`) retains the strict Class A,
high-effort whole-history requirement. The
[agent policy](../AGENT-POLICY.md#classes-brands-and-effort) gives the routine
launch classes and the [session reference](sessions.md#gate-provenance) gives
the live-process verification rules.

A manager or worker whose earlier contributions are unknown may proceed once
the current model resolves to a known brand. Keep the unknown history in the
ledger and preserve the required coverage. A reviewer with mixed or unknown
history cannot issue a counted receipt.

## Authorship and independence

A Pijul signing key identifies neither the author nor the model family. Local
agents share the signing identity. Use the
[record command](working-copies.md) to capture author provenance and record
actual author brands and session identities in the handoff. A plain human shell
outside agent ancestry records `family = "human"`. Raw Pijul records have
unknown authorship.

Every issue spec, implementation (including executable Markdown) and batch
requiring integration review needs fresh independent review. Work by one brand (`claude`, `codex` or `gemini`) is covered by either of
the other two. For mixed, human or unknown authorship, obtain two distinct
eligible review brands in two distinct sessions, each contribution covered by
another brand. An explicit exact-subject owner sign-off can cover the work
but cannot satisfy the AI-only single-submission publication basis.
`tools/ck review ... --owner` is reserved for the owner.

Exclude the authors and submitter by identity and session. The
submitter's brand does not affect coverage. The manager's brand does not affect reviewer
selection. A reviewer who implements a fix declares authorship and obtains
fresh independent review of that fix.

## Exact subject and verdict

Review the immutable capture. Bind approval to the subject digests and spec
revisions in the receipt. A verdict records:

- Task ID, spec revision, submission ID and exact patch hashes.
- SHA-256 of the queue manifest bytes, which bind the spec and full fingerprint.
- Author and reviewer identities and brands, and reviewer class, model and effort.
- The examined base and scope, findings and meaningful validation evidence.
- APPROVED if no blocking findings remain, or CHANGES_REQUESTED with each
  unresolved finding's location, consequence and required behavior.

Changed code, scope or specification needs a new review. Changed batch
membership invalidates the affected review. Conflict resolution is new
implementation and needs review. Base advancement alone preserves the review
of identical patches. The combined candidate still runs its planned checks.
Passing CI, a chat acknowledgement and a worker's done message confer no
review approval or publication authority.

## Submission and acceptance

Keep checkpoints, captures, queue records, manifests, accepted pointers and
receipts immutable outside the commands that own them.

1. **Spec.** After activation, `tools/ck issue` stores immutable issue specs and
   review events in the sibling Pijul metadata repository. Verify approval
   of the exact revision before dispatch.
2. **Checked locally.** The [planned check](checks.md#check-levels) passed in
   the working copy.
3. **Submitted.** After recording, run
   `tools/ck submit --issue CK-N[,CK-M] --spec 'behavior and tests'` to capture
   the recorded state for review. Captures include prerequisites. For a fix,
   keep the worker copy, record a dependent patch and submit the revised
   capture with `--supersedes ID` (include `--issue CK-N` for the affected
   issue). Preserve earlier reports and receipts and obtain fresh review.
   `ck retry` is retired.
4. **Frozen and validated.** The manager runs `tools/ck batch prepare` to freeze
   only eligible submissions and run combined planned checks against the exact
   base. Do not create an empty batch: with no eligible submissions, `prepare`
   refuses, and that refusal is the answer.
   Inspect `tools/ck batch status BID` for the `publication_basis` and
   its reason. A `single-submission` batch has one member whose candidate
   equals its reviewed capture and an AI submission review. That review is the
   publication basis. For `integration-review`, obtain independent review of
   the validated batch before publishing. The CI slot is free during this review.
   A rejection naming members with `--blame` blocks those members and preserves
   the unaffected approvals.
5. **Accepted.** The manager publishes with `tools/ck batch publish BID`. The
   publisher locks and rechecks exact base, membership, captures, CI receipt,
   reviews and issue state, and refuses a batch that was cancelled, rejected or
   failed even if it was approved earlier (except finishing an interrupted
   publication whose intent is already written). It then atomically advances
   the v2 pointer and records the publication basis. Its gates are the
   authorization. `ck accept` is removed. Verify the accepted IDs and receipt
   before announcing completion. Only accepted work is project state. Keep
   failed and quarantined groups visible.

Workers hand off submissions to the manager and report them as awaiting review
until a real acceptance receipt exists. The reviewer issues verdicts. The
worker handles fixes. Workers and reviewers never publish or alter acceptance
state, and reviewers never submit or alter queue state.
