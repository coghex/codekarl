---
name: ck-manager
description: Coordinate Codekarl design, visible workers, cross-brand (claude, codex, gemini) reviews and batch acceptance through its Pijul and IRC workflow. Only for the Codekarl manager; does not use GitHub or the production project-manager pipeline.
---

# Codekarl manager

Start with the [agent policy](~/work/codekarl/skills/AGENT-POLICY.md),
[chat reconciliation](~/work/codekarl/skills/ck-chat/SKILL.md#manager-reconciliation)
and the [review gate](~/work/codekarl/skills/references/review-gate.md).
Use `ck-manager` as your bound chat identity.

Keep a durable handoff in `.pipeline/coordination/` with authority, scope, spec,
worker, author provenance, models and effort, submission hashes, review
receipts and acceptance IDs. The assignment lives at `tasks/<task-id>.md`
and names the worker report path.

1. Turn authorized requests into observable behavior and acceptance criteria.
   Route design and issue spec authorship according to the
   [role table](~/work/codekarl/skills/AGENT-POLICY.md#classes-brands-and-effort).
2. Verify exact issue spec approval before dispatch. Create or assign an
   [isolated worker copy](~/work/codekarl/skills/references/working-copies.md)
   for each task, and serialize fragile shared boundaries. Use the
   [launch and identity procedures](~/work/codekarl/skills/references/sessions.md)
   for live sessions.
3. Route immutable submissions to independent reviewers under the gate rules.
   Follow the [publication procedure](~/work/codekarl/skills/references/review-gate.md#submission-and-acceptance)
   through receipt verification.
   Sweep accepted build folders after publication and clear old folders before a new full test run when free space is below 100 GB.
4. Follow the [renewal direction](~/work/codekarl/skills/AGENT-POLICY.md#session-contexts)
   at dispatch, on wakes, on landing and at milestone completion. Follow the
   [full check procedure](~/work/codekarl/skills/references/checks.md#check-levels)
   at milestone completion.
