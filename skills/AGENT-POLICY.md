# Codekarl agent policy

Read this policy at skill entry, after resumption, and before dispatch or review
approval. It applies to Codekarl. Use [ck-chat](ck-chat/SKILL.md) for identity,
authority, coordination and wake reconciliation. Keep stable task IDs and
durable handoffs. Keep Codekarl out of the old GitHub manager's state directory.
Do not apply the production GitHub manager workflow, GitHub tracker or Kanban
workflow here; from the production project-manager skill only its renewal and
flow references apply, as directed by the owner's standing instructions.

## Classes, brands and effort

| Work | Class | Default brand | Effort |
| --- | --- | --- | --- |
| Management | A | Claude | high |
| Design | S | Claude | high |
| Issue spec authorship | S | Claude | high |
| Implementation | A | Claude | high |
| Issue spec review | A | Another brand than the spec's author; normally Codex for a Claude-written spec | high |
| Code and integration review | B | Another brand than the implementation's (either of the other two); normally Codex for Claude work | high |
| Guide review (advisory) | S | Claude or Codex | high |

The owner may choose any of the three brands for a role. The class of each kind of work is the same for every
brand. These are the routine launch classes: defaults, not hard requirements. A class the owner names for any
assignment, a worker's included, applies without asking again. Resolve the current model in the
[shared model-classes skill](~/.codex/skills/model-classes/SKILL.md) with
`modelclass check` and `modelclass list`. The sole source of model IDs is
`~/.config/model-classes.toml`. See [launch and session evidence](references/sessions.md#launch-and-session-evidence)
when selecting, launching or verifying a session, and
[gate eligibility](references/review-gate.md#eligibility) when acting at a gate.

Design and issue spec authorship, including each revision of a spec, are Class S work for a designer session. A
worker returns design to the manager for routing. The manager routes every new issue spec to a Class S session, a bug
fix or a tidy-up included, and writes none itself.

The owner set these classes on 2026-12-12 for assignments made from then on. A chain assigned earlier finishes with
its existing author and reviewer, and earlier receipts stay valid. The manager dispatches each code and integration
review to a Class B reviewer session in an existing tab, of a brand the
[independence rule](references/review-gate.md#authorship-and-independence) allows: another brand than the author's for
work by one brand, and two brands in two sessions for mixed, human or unknown authorship. A review chain that began
with a Class A reviewer may finish with that reviewer.
The gate's nominal classes are unchanged (Class S for a spec reviewer, Class A for its other roles),
so a Class A spec review and a Class B code or integration review carry `off_class` audit metadata. That metadata
is expected: keep it. Independence and every gate are unchanged.

## Assignment and delivery

The 2026-10-15 live chat pilot and 2026-10-17 readiness goal lifted the setup
hold. The manager carries owner-authorized scope through dispatch, review and
publication without asking the owner again. The assignment confers only the
authority in its scope. It grants no new daemon, session or launch authority.
The busy Codex chat stop and untested live recovery cases remain deferred.

- [Manager](ck-manager/SKILL.md), [worker](ck-work/SKILL.md),
  [reviewer](ck-review/SKILL.md) and [guide](ck-guide/SKILL.md) instructions cover
  their role-specific steps.
- [Review and acceptance](references/review-gate.md) defines evidence,
  independence, freshness and publication authority.
- [Session operations](references/sessions.md) governs live checks, launches,
  terminal operations and renewal.

## Session contexts

Apply the owner's [automatic renewal direction](~/.codex/skills/project-manager/references/renewal.md)
and the [Codekarl recovery steps](references/sessions.md#session-recovery) at
the boundaries named there. Keep tabs, identities and resumable history.

A designer's or manager's start-up brief lives at
`.pipeline/coordination/session-clears/briefs/<chat name>.md`. Rewrite it to
about 1,500 tokens of current state, including the pointers and decisions
needed to resume. Link to older handoffs and decisions for history. Keep the
brief as a current snapshot without an append log.
