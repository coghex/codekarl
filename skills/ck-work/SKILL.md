---
name: ck-work
description: Implement an assigned Codekarl task in an isolated Pijul worker copy, validate it and hand its immutable submission to opposite-brand review. Only for Codekarl workers.
---

# Codekarl work

Start with the [agent policy](~/work/codekarl/skills/AGENT-POLICY.md) and
[chat wake procedure](~/work/codekarl/skills/ck-chat/SKILL.md#on-every-wake-and-after-resuming)
as your bound `ck-worker-N`. With no assignment, report readiness and wait.

Read the task handoff, approved spec, dependencies and local AGENTS.md. Work
under the [isolated copy and recording rules](~/work/codekarl/skills/references/working-copies.md),
including the [planned check and test restrictions](~/work/codekarl/skills/references/checks.md).
Keep one build folder and `tools/ck cargo clean` your old copy on replacement, submission settlement, rest or before tab clear.

Follow the [submission and revision procedure](~/work/codekarl/skills/references/review-gate.md#submission-and-acceptance).
To hand off the immutable result, report each issue included in the capture,
submission ID, patch hashes, queue-manifest SHA-256, author sessions and
families, and the validation result and plan.
