# Codekarl agent workflow

The master role policy is [skills/AGENT-POLICY.md](../skills/AGENT-POLICY.md).
It is executable workflow guidance and travels through the code/review lane.
Every ck skill reads it. The table includes the role changes in CK-542.
Current model IDs live only in
`~/.config/model-classes.toml`; inspect them with `modelclass list`.

| Job | Class | Default model family | Effort |
| --- | --- | --- | --- |
| Management | A | Claude | high |
| Design | S | Claude | high |
| Implementation | A | Claude | high |
| Issue spec review | A | Different from the spec author's family, normally Codex for a Claude spec | high |
| Submission and integration review | B | Different from the implementation family (`claude`, `codex`, or `gemini`) | high |

Management was Class S, with design, until CK-319 (2026-11-14): the owner made the manager Class A and kept the designers
on Class S. The gate checks a manager session against Class A (review gate plan §2.1).

The owner set the review rows on 2026-12-12 (CK-550, CK-553): spec reviews are Class A and code and
integration reviews Class B, dispatched by the manager to reviewer sessions in existing tabs. The gate's nominal
classes are unchanged, so these reviews carry `off_class` audit metadata (`skills/AGENT-POLICY.md`).

The model family (`claude`, `codex`, or `gemini`) determines review independence, not the application or billing
provider. Opus/Sonnet through Copilot or Antigravity counts as Claude; an OpenAI model through
Copilot counts as Codex; a Gemini model through Antigravity (`agy`) counts as Gemini. A session is canonical when its actual selected model
and effort match the requested class. Preserve owner overrides and histories;
record model changes in task evidence. Single-family implementation needs one review from a different family;
unknown or mixed implementation provenance requires two distinct independent review families.

`tools/ck session --role ROLE` shows the current model and effort and lists
turns outside the expected class and effort as `off_class`. With CK-542,
review receipts compare the history against the class for the kind of review.
The active gate uses the resolved model family and review independence for
eligibility. The pre-activation bootstrap retains its strict Class A/high
reviewer requirement.

`modelclass run` resolves the native `claude`, `codex`, and `gemini` (`agy`) clients. Copilot is
selected separately against that same master when present. Its model spelling can
differ; the master's `clients.copilot.model_aliases` table records verified
aliases. An alias is not permission to substitute a model. No plugin is used.

## Skills and terminals

- `ck-manager` coordinates design, tasks, reviews and eventual batch acceptance.
  (Its former alias `ck-manage` was retired by CK-75 on 2026-10-20.)
- `ck-work` implements a bounded assignment in its own Pijul worker directory.
- `ck-review` reviews an exact immutable submission with recorded provenance.
- `ck-chat` owns inbox recovery, acknowledgements and project conversation.

The owner supplies the cmux terminals and prefers two vertical panes per
workspace. Keep the existing layout and full session histories. A session's
role is distinct from its model family and its terminal location. Resolve UUIDs
from live cmux state before operating on a terminal; do not rely on stale refs.

Manager handoff and task records live under `.pipeline/coordination/`. Each task
ties its authorization and spec to the working copy, implementing sessions and
brands, submission, exact review evidence and eventual CI receipt. IRC remains
the shared development record. Ordinary documentation publishes through `ck docs`.

## Current state (2026-10-17)

The role/skill policy and the mechanical review gate are installed, and the owner's `ck-workflow-ready` goal is
complete: every pilot repair and setup-hardening slice is accepted (see
[setup-hardening-plan.md](archive/setup-hardening-plan.md) §3.2 and the closed
[live-pilot-findings.md](archive/live-pilot-findings.md)). Chat delivery is on as the routine state. There is no open issue.
The setup hold is lifted (CK-39, 2026-10-17): the manager dispatches owner-authorized work through the normal review and
acceptance workflow, and does not choose its own backlog or take on work beyond what the owner assigns. The owner's deliberate deferrals (busy Codex stop through
chat; remaining live recovery coverage) are known limitations, not pending tasks.

Copilot provenance support is installed, but its chat discovery/delivery
adapter is not. The pilot used native clients. An Opus model does not make a
Copilot terminal behave like Claude Code; a Copilot session must not
impersonate another IRC identity or claim automatic wake-up works.

The gate requires reviewed specs and immutable submissions, combined full CI,
and independent integration review before publication. A batch with one submission whose candidate is byte-identical to
the approved capture skips the separate integration review (CK-38): its submission review is the reviewed basis, and the
gate checks the identity, the fresh coverage and the CI timing margin itself. Chat completion and
passing CI alone confer no acceptance authority. The former model-history
limitation (PF-12) was resolved by CK-9.

See [chat-workflow.md](chat-workflow.md) for the bridge and inbox contract,
including observed implementation gaps and historical deployment evidence.
