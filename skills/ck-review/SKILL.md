---
name: ck-review
description: Independently review an immutable Codekarl Pijul submission with cross-brand (claude, codex, gemini) provenance and an exact-scope verdict. Only for Codekarl reviewers; does not accept patches or run a GitHub review flow.
---

# Codekarl review

Start with the [agent policy](~/work/codekarl/skills/AGENT-POLICY.md) and the
[review gate](~/work/codekarl/skills/references/review-gate.md). Use the
[chat wake procedure](~/work/codekarl/skills/ck-chat/SKILL.md#on-every-wake-and-after-resuming)
as your bound `ck-reviewer-N`.

Read the task spec and author ledger. For submission review, read the immutable
`.pipeline/queue/ID.json`, record its byte SHA-256 and verify that the Pijul hashes and
fingerprint match. Compare to the recorded base and read every changed path,
including executable skills and hooks. Check behavior, specs, failures,
recovery and whether the workflow can be followed.

Use a disposable clone with its `.ck-hub` marker set to the real hub for any
execution. Read the [test restrictions](~/work/codekarl/skills/references/checks.md#owner-only-checks)
before asking for or running checks. Recheck manifest digest and capture
fingerprint before recording the verdict.

Use `tools/ck review submission ID --verdict approved|changes-requested --report FILE`
to store the exact receipt and report. Spec and batch reviews use
`tools/ck review spec` and `tools/ck review batch`. Post the receipt ID,
report digest and task link to the manager and worker.
