# Codekarl session operations

## Launch and session evidence

Use the existing Codekarl cmux group and owner-provided, visible terminals.
Keep the two-pane layouts. Read `cmux-supervisor` before terminal operations.
Resolve live workspace and surface UUIDs, target them explicitly and preserve
focus, drafts, permission dialogs and histories. Leave permission dialogs to
the owner. Ask for the destination when ambiguous. Do not create, move, clear,
close, replace or launch sessions to compensate for a missing slot. Follow
[authorized renewal](#session-recovery) when reusing a session at a task boundary.

Resolve the [policy class and model](../AGENT-POLICY.md#classes-brands-and-effort)
at every launch. Use `--effort high` even if a class default changes and keep
model IDs out of skills, prompts and launch scripts. Treat a missing class or
model as a blocker. A master file without a Gemini entry still loads, but a
Gemini session fails closed for a class without one. Record the resolved class,
brand, model and effort in the handoff. Confirm the actual role, provider
session ID and launch flags using the
[chat identity and readiness checks](../ck-chat/SKILL.md#identity-and-authority).

Brand is the actual model family, regardless of client or billing provider.
Opus or Sonnet in Copilot is Claude, an OpenAI model in Copilot is Codex, a
Gemini model in Antigravity (`agy`) is Gemini, and a Claude model in `agy` is
Claude. Record the client separately. A compatible client is canonical when
its actual model and effort match the resolved class. Reconcile automatic
routing and model switches in the author and reviewer ledger.

Preserve owner changes to live sessions and reconcile with the owner when they
affect the task or review. Apply model updates at future launches. For an
existing Copilot session, verify its selected model and high effort against the
resolved class and retain the session. Record native model aliases in the
master model file. `modelclass run` launches the native clients, with Copilot
sessions checked separately.

Use `modelclass run` with explicit Codekarl identity roles, with options before
the class and brand. The worker role is set by `CHAT_ROLE=worker` because
`--chat-role` has no worker option. These examples illustrate the command form:

```sh
modelclass run --effort high --chat-project codekarl --chat-role manager A claude -- '/ck-manager'
CHAT_ROLE=worker modelclass run --effort high --chat-project codekarl A claude -- '/ck-work'
modelclass run --effort high --chat-project codekarl --chat-role reviewer A codex -- '$ck-review'
modelclass run --effort high --chat-project codekarl --chat-role reviewer A gemini -- -i '$ck-review'
modelclass run --effort high --chat-project codekarl --chat-role reviewer B codex -- '$ck-review'
```

Use `-i` for an initial interactive `agy` prompt. Choose the reviewer family
using the [independence rule](review-gate.md#authorship-and-independence).

## Gate provenance

Live `agy`, `codex` and `claude` sessions consult the real `pchat` registry
and native client transcript roots, ignoring fixture overrides. A Gemini
(`agy`) or Codex (`codex`) session resolves first from its live registry
binding. A retired, stale, ambiguous or mismatched row for that process fails
closed without fallback. Standalone resolution requires both the absence of
a row for the live process and the absence of a current or historical
Codekarl binding for the verified provider conversation UUID. A registered
conversation resumed under a new PID reconciles its binding with
`pchat agent sync`.

A genuinely unregistered standalone `agy` session requires
`ANTIGRAVITY_CONVERSATION_ID` as a canonical lowercase UUID matching
unambiguous native live-process descriptors (`presence/<uuid>.lock`,
`brain/<uuid>` or `conversations/<uuid>.db`) and its exact native
`O_NOFOLLOW` transcript (`<brain>/<session>/.system_generated/logs/transcript.jsonl`).
A genuinely unregistered standalone `codex` session requires
`CODEX_THREAD_ID` as a canonical lowercase UUID matching unambiguous native
live thread lock or rollout descriptors and native transcript `session_meta`.

A recognized agent ancestor (`claude`, `codex`, `codex-*`, `copilot` or `agy`)
without a valid binding or verified native process fails closed. No agent
process is attributed to the human owner or allowed to issue owner sign-off.

## Live checks

If a live check needs a busy agent, use a real, bounded, harmless command such
as a full `tools/ck check`. Report a tool refusal to wait or sleep.

While chat delivery is off, a guarded cmux pointer can carry only the channel,
request ID and message ID of the existing IRC request. Verify empty input with
`surface.input_state` and the current viewport, read back the exact text
before Enter, then verify consumption. The pointer carries the existing
authority and provides no evidence of automatic wake.

## Session recovery

The [automatic renewal direction](~/.codex/skills/project-manager/references/renewal.md)
defines the current landing and milestone boundaries, the authorized
supervisor and the preflight and recovery requirements. The owner retains
authority over any session. Use the current direction at each wake, dispatch,
landing and milestone completion. Confirm designer readiness during preflight.

Record each renewal in the private action record required by that procedure
with the old session ID and exact resume command, and link it in the manager's
handoff. Keep the first prompt to the cleared session pointed at the policy,
its role skill and the relevant handoff or brief. Restore a cleared manager
with its brief and handoff. For a renewed worker, reviewer or designer, the
next real assignment is that pointer. Pass the spec with the assignment and
include an identity check, since a cleared session has yet to take a turn.

For Codex, after the clear, type nothing until `pchat agent sync` and
`pchat agent list --json` show the old name bound to the new thread as the
only active name on that tab. Repeat the check at most 60 times, then stop
and report if it has not rebound. A standalone identity check may be replayed
as the task after compaction, so ask for `pchat agent who --json` within the
real startup pointer or assignment. A session launched without a model flag
takes the client's current default model after a clear. Verify the actual
model and effort against the role's class before giving it work and report
changes to the owner.
