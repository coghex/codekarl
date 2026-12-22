# Codekarl working agreements

This is a local Rust/Metal learning project using Pijul. Do not initialize Git,
create GitHub artifacts, invoke the production Kanban pipeline or its `launch-worker`, or introduce
a CI daemon. The owner deliberately chose patch batches and on-demand acceptance.
One exception: the owner keeps a one-way, read-only mirror of accepted state on
the `master` branch of github.com/coghex/codekarl, driven only by the owner's
untracked `.pipeline/hooks/post-publish` hook, which `tools/ck` starts after a
command advances the accepted pointer. Agents never take work from, push to or
open issues on it.

Before work, read the [agent policy](skills/AGENT-POLICY.md) and your role skill.
Use `tools/ck` from the working copy for project commands. It provides pinned
Rust, Xcode selection and the local Pijul signing identity without changing
global shell settings.

Choose the reference for the work at hand:

- [Working copies](skills/references/working-copies.md) for editing, recording,
  documentation, Pijul commands, failure recovery and garbage collection.
- [Checks](skills/references/checks.md) before running tests. Read the
  [owner-only restrictions](skills/references/checks.md#owner-only-checks) before
  choosing a test or witness.
- [Review and acceptance](skills/references/review-gate.md) before moving a spec,
  submission or batch through the gate.
- [Rendering and architecture](skills/references/checks.md#rendering-and-architecture)
  before changing renderer code or test coverage.
