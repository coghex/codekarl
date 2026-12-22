"""Resolve bound chat sessions and read immutable-prefix model evidence."""

from __future__ import annotations

import errno
import fcntl
import hashlib
import json
import os
import re
import stat
from collections.abc import Sequence
from datetime import datetime
from pathlib import Path
from typing import NamedTuple, NoReturn, cast

from . import classes, lease
from .records import (
    AgentSession,
    ModelClasses,
    ModelRun,
    ModelUse,
    RecordError,
    RegistryRow,
    Session,
    StoredModelUse,
    load_session_roots,
    registry_row,
)

Parsed = tuple[list[ModelUse], int, str, ModelUse | None]  # contributions, length, sha256, current


class Direct(NamedTuple):
    """A Copilot session the client itself vouches for: its row, validated log and history."""

    row: RegistryRow
    log: Path
    history: Parsed


UUID = re.compile(r"[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}")


def _rows(raw: object) -> list[RegistryRow]:
    """The usable rows of a registry listing; a value that is not a row cannot match this process."""
    rows = raw if isinstance(raw, list) else []
    return [row for row in map(registry_row, rows) if row is not None]


def _registry() -> list[RegistryRow]:
    override = os.environ.get("CK_CHAT_REGISTRY")
    if override:
        value = json.loads(Path(override).read_bytes())
        return _rows(value if isinstance(value, list) else value.get("agents", []))
    return _pchat_registry()


def _pchat_registry() -> list[RegistryRow]:
    """The rows of the actual pchat registry, never the `CK_CHAT_REGISTRY` test override."""
    result = lease.run(
        ["pchat", "agent", "list", "--project", "codekarl", "--all", "--json"],
        capture_output=True,
        text=True,
        check=True,
    )
    rows = json.loads(result.stdout)
    if not isinstance(rows, list):
        raise RuntimeError(
            "`pchat agent list --json` did not return a JSON list; run it by hand to inspect its output"
        )
    return _rows(rows)


def _ancestors(pid: int | None = None) -> list[int]:
    """Return the process and its ancestors, nearest first."""
    current = os.getpid() if pid is None else pid
    result: list[int] = []
    for _ in range(128):
        if current <= 1 or current in result:
            break
        result.append(current)
        raw = lease.check_output(["ps", "-o", "ppid=", "-p", str(current)], text=True).strip()
        if not raw:
            break
        current = int(raw)
    return result


def _executable(pid: int) -> str:
    process = lease.run(
        ["ps", "-o", "comm=", "-p", str(pid)], capture_output=True, text=True, check=False
    )
    return Path(process.stdout.strip()).name


AGENT_CLIENTS = ("claude", "codex", "copilot", "agy")


def agent_ancestor() -> str | None:
    """The nearest ancestor process that is an agent client (`name (pid N)`), checked over the whole
    ancestry; None when there is none. `codex-` helpers count as Codex."""
    for pid in _ancestors():
        name = _executable(pid)
        if name in AGENT_CLIENTS or name.startswith("codex-"):
            return f"{name} (pid {pid})"
    return None


def terminals_present() -> bool:
    """Standard input and standard output are both terminals."""
    return os.isatty(0) and os.isatty(1)


TTY_PATH = "/dev/tty"  # the controlling terminal; tests point it at a disposable device


def read_confirmation(prompt: str) -> str:
    """One line typed at the controlling terminal; refuses when it cannot be opened.

    A terminal is not seekable, so it is read and written through two separate unbuffered-for-seeking
    handles on one descriptor (never a buffered read/write stream, which requires seeking)."""
    try:
        descriptor = os.open(TTY_PATH, os.O_RDWR | os.O_NOCTTY)
        with (
            os.fdopen(os.dup(descriptor), "w") as terminal_out,
            os.fdopen(descriptor) as terminal_in,
        ):
            terminal_out.write(prompt)
            terminal_out.flush()
            return terminal_in.readline().rstrip("\n")
    except OSError as error:
        raise RuntimeError(f"Cannot read a confirmation from {TTY_PATH}: {error}") from error


def _copilot_evidence(chain: list[int]) -> Direct:  # noqa: PLR0912,PLR0915  # linear workflow kept whole so failure ordering stays visible
    """Validate the Copilot client evidence inherited by this process; never fall back."""

    def refuse(reason: str) -> NoReturn:
        raise RuntimeError(f"Copilot session evidence refused: {reason}")

    session = os.environ["COPILOT_AGENT_SESSION_ID"]
    if not UUID.fullmatch(session):
        refuse("COPILOT_AGENT_SESSION_ID is not a canonical lowercase UUID")
    roots = load_session_roots(
        json.loads(os.environ.get("CK_SESSION_ROOTS", "{}")), "CK_SESSION_ROOTS"
    )
    root = Path(roots.get("copilot", Path.home() / ".copilot/session-state")).expanduser()
    directory = root / session
    if directory.is_symlink() or not directory.is_dir():
        refuse(f"session directory {directory} is missing or a symlink")
    log = directory / "events.jsonl"
    if log.is_symlink() or not log.is_file():
        refuse(f"{log} is missing or not a regular file")
    candidates = []
    for path in directory.glob("inuse.*.lock"):
        text = path.name[len("inuse.") : -len(".lock")]
        if text.isdecimal() and text == str(int(text)) and int(text) in chain:
            candidates.append((int(text), path))
    if len(candidates) != 1:
        refuse(f"expected exactly one ancestor inuse lock, found {len(candidates)}")
    pid, lock = candidates[0]
    if lock.is_symlink() or lock.read_text().strip() != str(pid):
        refuse(f"{lock.name} content is not its pid")
    if _executable(pid) != "copilot":
        refuse(f"ancestor {pid} is not a copilot process")
    hold = directory / f"inuse.{pid}.hold"
    try:
        descriptor = os.open(hold, os.O_RDONLY | os.O_NOFOLLOW)
    except OSError as error:
        refuse(f"{hold.name} cannot be opened: {error}")
    try:
        try:
            fcntl.flock(descriptor, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except BlockingIOError:
            pass
        except OSError as error:
            refuse(f"{hold.name} cannot be probed: {error}")
        else:
            fcntl.flock(descriptor, fcntl.LOCK_UN)
            refuse(f"{hold.name} is not held by a live client")
    finally:
        os.close(descriptor)
    with log.open("rb") as handle:
        first = handle.readline()
    try:
        event = json.loads(first)
        started = event["type"] == "session.start" and event["data"]["sessionId"] == session
    except (ValueError, KeyError, TypeError):
        started = False
    if not started:
        refuse("first event is not session.start for this session")
    row: RegistryRow = {
        "name": f"copilot:{session}",
        "brand": "copilot",
        "session_id": session,
        "role": None,
        "pid": pid,
    }
    return Direct(row, log, parse(log, "copilot"))


def _agy_pids(chain: list[int]) -> list[int]:
    """The Antigravity (`agy`) processes among a process and its ancestors."""
    return [pid for pid in chain if _executable(pid) == "agy"]


def _started(pid: int) -> str:
    """When the live process `pid` started, as `ps` writes it: the identity a registry row's `pid_start` must match."""
    process = lease.run(
        ["ps", "-o", "lstart=", "-p", str(pid)], capture_output=True, text=True, check=False
    )
    return " ".join(process.stdout.split())


_PS_MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
_PS_START = re.compile(
    r"\S+\s+([a-zA-Z]{3})\s+([0-9]{1,2})\s+([0-9]{2}):([0-9]{2}):([0-9]{2})\s+([0-9]{4})"
)


def _parse_lstart(value: object) -> datetime | None:
    """Read the C-locale ps start time without using the invocation's locale."""
    if not isinstance(value, str) or not (match := _PS_START.fullmatch(value.strip())):
        return None
    month, day, hour, minute, second, year = match.groups()
    try:
        return datetime(
            int(year), _PS_MONTHS.index(month) + 1, int(day), int(hour), int(minute), int(second)
        )
    except ValueError:
        return None


def _started_in_c_locale(pid: int) -> str:
    process = lease.run(
        ["ps", "-o", "lstart=", "-p", str(pid)],
        capture_output=True,
        text=True,
        check=False,
        env={**os.environ, "LC_ALL": "C"},
    )
    return " ".join(process.stdout.split()) if process.returncode == 0 else ""


def _registry_start(row: RegistryRow) -> datetime | None:
    text = row.get("pid_start")
    start = _parse_lstart(text)
    if start is not None or not text:
        return start
    pid = row["pid"]
    try:
        before = _started_in_c_locale(pid)
        local = _started(pid)
        after = _started_in_c_locale(pid)
    except (OSError, UnicodeError):
        return None
    # The C reads must agree to tie the localized read to a single process instance.
    if local and before == after and " ".join(text.split()) == local:
        return _parse_lstart(before)
    return None


def _require_live_binding(
    row: RegistryRow | None,
    brand: str,
    pids: Sequence[int],
    rows: Sequence[RegistryRow],
    label: str,
) -> RegistryRow:
    """Require an active live `pchat` registry row for `(brand, pids)` with verified start time and UUID."""
    live = [
        item
        for item in rows
        if item.get("brand") == brand
        and item.get("status") == "active"
        and item.get("pid") in pids
        and item.get("pid_start")
        and " ".join(str(item["pid_start"]).split()) == _started(item["pid"])
    ]
    if len(live) > 1:
        raise RuntimeError(f"{label} ancestor bound by more than one registry row")
    if not live or row is None:
        raise RuntimeError(f"{label} ancestor without a bound session")
    bound = live[0]
    if any(row.get(key) != bound.get(key) for key in ("name", "brand", "session_id")):
        raise RuntimeError(f"{label} ancestor without a bound session")
    session = bound.get("session_id")
    if not isinstance(session, str) or not UUID.fullmatch(session):
        raise RuntimeError(f"{label} session is not bound to a canonical lowercase UUID")
    role = bound.get("role")
    if not isinstance(role, str) or not role.strip():
        raise RuntimeError(f"{label} registry row is missing a role")
    return bound


def _require_agy_binding(
    row: RegistryRow | None, agy: list[int], rows: Sequence[RegistryRow]
) -> RegistryRow:
    """The session of the `agy` processes `agy` (detected once, by the caller, before any lookup) must be bound by an active registry row of that very process instance."""
    return _require_live_binding(row, "gemini", agy, rows, "Antigravity")


def _open_paths(pid: int) -> list[str]:
    """Paths held open by live process `pid` via `lsof` (kernel-verified live-process link)."""
    process = lease.run(
        ["lsof", "-a", "-p", str(pid), "-Fn"], capture_output=True, text=True, check=False
    )
    if process.returncode != 0:
        return []
    return [line[1:] for line in process.stdout.splitlines() if line.startswith("n")]


def _nearest_agent(chain: list[int]) -> tuple[str, int] | None:
    """Nearest ancestor process that is an agent client: `(executable_name, pid)`."""
    for pid in chain:
        name = _executable(pid)
        if name in AGENT_CLIENTS or name.startswith("codex-"):
            return name, pid
    return None


CODEX_ROLLOUT = re.compile(r"rollout-.*-(" + UUID.pattern + r")\.jsonl$")


def _root_variants(root: Path) -> tuple[Path, ...]:
    """Both `root` and its resolved path (macOS `/var` vs `/private/var`), deduplicated."""
    resolved = root.resolve()
    return (root,) if resolved == root else (root, resolved)


def _under_root(path: Path, roots: Sequence[Path]) -> Path | None:
    """Return `path` relative to the first matching root in `roots`, or None."""
    for root in roots:
        try:
            return path.relative_to(root)
        except ValueError:
            continue
    return None


def _agy_open_uuids(paths: Sequence[str], agy_home: Path | None = None) -> set[str]:
    """Canonical lowercase UUIDs held open under native `~/.gemini/antigravity-cli/`."""
    home = (Path.home() / ".gemini/antigravity-cli") if agy_home is None else agy_home
    variants = _root_variants(home)
    found: set[str] = set()
    for raw in paths:
        rel = _under_root(Path(raw), variants)
        if rel is None or not rel.parts[1:]:
            continue
        first, second, *rest = rel.parts
        if first == "brain" and UUID.fullmatch(second):
            found.add(second)
        elif (
            not rest
            and first == "presence"
            and second.endswith(".lock")
            and UUID.fullmatch(second[:-5])
        ):
            found.add(second[:-5])
        elif (
            not rest
            and first == "conversations"
            and second.endswith(".db")
            and UUID.fullmatch(second[:-3])
        ):
            found.add(second[:-3])
    return found


def _session_bound_in_registry(
    brand: str, session: str, rows: Sequence[RegistryRow]
) -> RegistryRow | None:
    """Return any current or historical registry row that owns `(brand, session)`."""
    prefixes = ("gemini", "agy") if brand in ("gemini", "agy") else (brand,)
    wanted_keys = {f"{prefix}:{session}" for prefix in prefixes}
    for row in rows:
        if row.get("brand") == brand and row.get("session_id") == session:
            return row
        keys = row.get("keys")
        if keys and any(key in wanted_keys for key in keys):
            return row
    return None


def _agy_direct_evidence(pid: int, registry: Sequence[RegistryRow]) -> Direct:
    """Resolve an unbound Antigravity (`agy`) session verified against native live descriptors."""
    session = os.environ.get("ANTIGRAVITY_CONVERSATION_ID", "")
    if not UUID.fullmatch(session):
        raise RuntimeError("Antigravity session is not bound to a canonical lowercase UUID")
    open_ids = _agy_open_uuids(_open_paths(pid))
    if open_ids != {session}:
        raise RuntimeError(
            f"Antigravity live process (pid {pid}) does not unambiguously hold session {session}"
        )
    owner = _session_bound_in_registry("gemini", session, registry)
    if owner is not None:
        raise RuntimeError(
            f"Antigravity session {session} is already registered to {owner.get('name', 'pchat')}; "
            "reconcile its binding (`pchat agent sync`) instead of running unbound"
        )
    # Live standalone resolution always reads the native brain transcript, never `CK_SESSION_ROOTS`.
    path, raw = _gemini_read("agy", session, {})
    row: RegistryRow = {
        "name": f"agy:{session}",
        "brand": "gemini",
        "session_id": session,
        "role": None,
        "pid": pid,
    }
    return Direct(row, path, parse(path, "agy", raw))


def _codex_open_evidence(
    paths: Sequence[str], codex_home: Path | None = None
) -> tuple[set[str], dict[str, set[Path]]]:
    """Canonical thread UUIDs and open rollout paths under native `~/.codex/`."""
    home = (Path.home() / ".codex") if codex_home is None else codex_home
    variants = _root_variants(home)
    ids: set[str] = set()
    rollouts: dict[str, set[Path]] = {}
    for raw in paths:
        path = Path(raw)
        rel = _under_root(path, variants)
        if rel is None or not rel.parts[1:]:
            continue
        first, second, *rest = rel.parts
        if not rest and first == "thread-writer-locks" and second.endswith(".lock"):
            stem = second[:-5]
            if UUID.fullmatch(stem):
                ids.add(stem)
        elif first == "sessions":
            match = CODEX_ROLLOUT.fullmatch(rel.parts[-1])
            if match:
                uid = match.group(1)
                ids.add(uid)
                rollouts.setdefault(uid, set()).add(path)
    return ids, rollouts


def _native_client_log(client: str, session: str) -> Path:
    """Locate a native Codex or Claude session log strictly under its home root, ignoring `CK_SESSION_ROOTS`."""
    if client == "codex":
        root = Path.home() / ".codex/sessions"
    elif client == "claude":
        root = Path.home() / ".claude/projects"
    else:
        raise RuntimeError(f"Unsupported native session client {client!r}")
    matches = list(root.rglob(f"*{session}*.jsonl")) if root.is_dir() else []
    if len(matches) != 1:
        raise RuntimeError(f"Session log is missing or ambiguous for {session}")
    path = matches[0]
    if path.is_symlink() or not path.is_file():
        raise RuntimeError(f"{client} session log {path} is not a regular file")
    return path


def _codex_meta_matches(raw: bytes, session: str) -> bool:
    """Verify the first JSONL line is `session_meta` naming `session`."""
    first = raw.splitlines()[0] if raw else b""
    try:
        event = json.loads(first)
    except (ValueError, TypeError):
        return False
    if not isinstance(event, dict) or event.get("type") != "session_meta":
        return False
    payload = event.get("payload")
    if not isinstance(payload, dict):
        return False
    return payload.get("id") == session or payload.get("session_id") == session


def _codex_direct_evidence(pid: int, registry: Sequence[RegistryRow]) -> Direct:
    """Resolve an unbound Codex session verified against unambiguous native lock/rollout and `session_meta`."""
    session = os.environ.get("CODEX_THREAD_ID", "")
    if not UUID.fullmatch(session):
        raise RuntimeError("Codex session is not bound to a canonical lowercase UUID")
    open_ids, open_rollouts = _codex_open_evidence(_open_paths(pid))
    if open_ids != {session}:
        raise RuntimeError(
            f"Codex live process (pid {pid}) does not unambiguously hold session {session}"
        )
    owner = _session_bound_in_registry("codex", session, registry)
    if owner is not None:
        raise RuntimeError(
            f"Codex session {session} is already registered to {owner.get('name', 'pchat')}; "
            "reconcile its binding (`pchat agent sync`) instead of running unbound"
        )
    # Live standalone resolution always reads the native Codex rollout, never `CK_SESSION_ROOTS`.
    path = _native_client_log("codex", session)
    if session in open_rollouts and {item.resolve() for item in open_rollouts[session]} != {
        path.resolve()
    }:
        raise RuntimeError(
            f"Codex live process (pid {pid}) open rollout disagrees with native transcript {path}"
        )
    raw = path.read_bytes()
    if not _codex_meta_matches(raw, session):
        raise RuntimeError(f"Codex transcript {path} does not identify session {session}")
    row: RegistryRow = {
        "name": f"codex:{session}",
        "brand": "codex",
        "session_id": session,
        "role": None,
        "pid": pid,
    }
    return Direct(row, path, parse(path, "codex", raw))


def _bound_from_evidence(
    evidence: Path, chain: list[int], nearest: tuple[str, int] | None, agy: list[int]
) -> tuple[RegistryRow, bool]:
    """Validate `CK_SESSION_EVIDENCE`, refusing to let fixture evidence bypass a live native client."""
    row = registry_row(json.loads(evidence.read_bytes()))
    if row is None:
        raise RuntimeError(f"{evidence}: not a bound session registry entry")
    if agy:
        return _require_agy_binding(row, agy, _pchat_registry()), True
    if nearest is not None and (nearest[0] == "codex" or nearest[0].startswith("codex-")):
        return _require_live_binding(row, "codex", [nearest[1]], _pchat_registry(), "Codex"), True
    if nearest is not None and nearest[0] == "claude":
        return _require_live_binding(row, "claude", [nearest[1]], _pchat_registry(), "Claude"), True
    return row, False


def _bound_with_mode() -> tuple[RegistryRow | None, Path | None, Parsed | None, bool]:  # noqa: PLR0912  # linear precedence kept whole so failure ordering stays visible
    """Return `(row, log, loaded, live_native)` where `live_native` requires native transcript roots."""
    chain = _ancestors()
    nearest = _nearest_agent(chain)
    agy = _agy_pids(chain) if nearest and nearest[0] == "agy" else []
    is_codex = bool(nearest and (nearest[0] == "codex" or nearest[0].startswith("codex-")))
    is_claude = bool(nearest and nearest[0] == "claude")
    if os.environ.get("CK_SESSION_EVIDENCE"):
        evidence_row, live_native = _bound_from_evidence(
            Path(os.environ["CK_SESSION_EVIDENCE"]), chain, nearest, agy
        )
        return evidence_row, None, None, live_native
    # Inherited outer Copilot env vars must never stand in for a nested non-Copilot agent client.
    direct = (
        _copilot_evidence(chain)
        if (
            "COPILOT_AGENT_SESSION_ID" in os.environ
            and (nearest is None or nearest[0] == "copilot")
        )
        else None
    )
    if direct is None and nearest and nearest[0] == "copilot":
        raise RuntimeError("Copilot ancestor without COPILOT_AGENT_SESSION_ID")
    live_native = bool(agy or is_codex or is_claude)
    # Live `agy`, `codex`, and `claude` resolution always consults the real pchat registry, never `CK_CHAT_REGISTRY`.
    registry = _pchat_registry() if live_native else _registry()
    allowed_pids = chain
    if nearest is not None and not agy:
        # Outer agent rows strictly outside the nearest agent never hijack a nested agent.
        allowed_pids = chain[: chain.index(nearest[1]) + 1]
    # Keep retired rows in the registry so their PID or session can still block standalone fallback.
    matches = [
        row for row in registry if row.get("status") == "active" and row.get("pid") in allowed_pids
    ]
    if len(matches) > 1:

        def order(row: RegistryRow) -> tuple[bool, datetime, int]:
            start = _registry_start(row)
            return start is not None, start or datetime.min, -allowed_pids.index(row["pid"])

        matches.sort(key=order, reverse=True)
        matches = matches[:1]
    row = matches[0] if matches else None
    if agy:
        agy_has_row = any(item.get("pid") in agy for item in registry)
        try:
            row = _require_agy_binding(row, agy, registry)
        except RuntimeError:
            if row is None and not agy_has_row and os.environ.get("ANTIGRAVITY_CONVERSATION_ID"):
                agy_direct = _agy_direct_evidence(agy[0], registry)
                return agy_direct.row, agy_direct.log, agy_direct.history, True
            raise
    if is_codex and nearest is not None:
        codex_pid = nearest[1]
        codex_has_row = any(item.get("pid") == codex_pid for item in registry)
        if codex_has_row or row is not None:
            row = _require_live_binding(row, "codex", [codex_pid], registry, "Codex")
        elif os.environ.get("CODEX_THREAD_ID"):
            codex_direct = _codex_direct_evidence(codex_pid, registry)
            return codex_direct.row, codex_direct.log, codex_direct.history, True
    if is_claude and nearest is not None:
        claude_pid = nearest[1]
        claude_has_row = any(item.get("pid") == claude_pid for item in registry)
        if claude_has_row or row is not None:
            row = _require_live_binding(row, "claude", [claude_pid], registry, "Claude")
    if direct and (row is None or chain.index(direct.row["pid"]) < chain.index(row["pid"])):
        return direct.row, direct.log, direct.history, False
    if row is None and nearest is not None:
        raise RuntimeError(
            f"Unverified agent session: an agent client is an ancestor: {nearest[0]} (pid {nearest[1]})"
        )
    return row, None, None, live_native


def _bound() -> tuple[RegistryRow | None, Path | None, Parsed | None]:
    """Return the bound row and, for direct client evidence, its validated log and history."""
    row, log, loaded, _ = _bound_with_mode()
    return row, log, loaded


def bound_session() -> RegistryRow | None:
    return _bound()[0]


def effective_role(
    session: Session, declared: str | None, default: str | None = None
) -> str | None:
    """Return the role an agent acts in (None for the owner), refusing unverifiable claims."""
    if session.get("human"):
        if declared:
            raise RuntimeError("declared role requires verifiable agent session evidence")
        return None
    bound = session.get("role")
    if bound:
        if declared and declared != bound:
            raise RuntimeError("Declared role contradicts the bound chat identity")
        return str(bound)
    if declared:
        return declared
    if default:
        return default
    raise RuntimeError("unbound agent session must declare --role")


def _session_log(client: str, session: str) -> Path:
    roots = load_session_roots(
        json.loads(os.environ.get("CK_SESSION_ROOTS", "{}")), "CK_SESSION_ROOTS"
    )
    if client in ("gemini", "agy"):  # an exact path, never a search
        return _gemini_log(client, session, roots)
    if client in roots:
        root = Path(roots[client]).expanduser()
    elif client == "codex":
        root = Path.home() / ".codex/sessions"
    elif client == "claude":
        root = Path.home() / ".claude/projects"
    elif client == "copilot":
        return Path.home() / ".copilot/session-state" / session / "events.jsonl"
    else:
        raise RuntimeError(f"Unsupported session client {client!r}")
    matches = list(root.rglob(f"*{session}*.jsonl"))
    if len(matches) != 1:
        raise RuntimeError(f"Session log is missing or ambiguous for {session}")
    return matches[0]


GEMINI_BRAIN = ".gemini/antigravity-cli/brain"
GEMINI_EFFORT = re.compile(r"(?P<model>.+)-(?P<effort>low|medium|high|xhigh|max)")


def _gemini_log(client: str, session: str, roots: dict[str, str]) -> Path:
    """The path of a Gemini session's one transcript (see `_gemini_read`), validated and not kept open."""
    return _gemini_read(client, session, roots)[0]


def _gemini_read(client: str, session: str, roots: dict[str, str]) -> tuple[Path, bytes]:
    """The one transcript of a Gemini (Antigravity) session and its bytes: the exact path, never a search.

    The session is the brain directory's canonical lowercase UUID. A root named in
    `CK_SESSION_ROOTS` (under `client`, `gemini` or `agy`) holds `<session>.jsonl`; the default
    root is the Antigravity brain, whose own directory holds `.system_generated/logs/transcript.jsonl`
    (it keeps every planner response past a checkpoint; `transcript_full.jsonl` is not read)."""
    if not UUID.fullmatch(session):
        raise RuntimeError(f"Gemini session {session!r} is not a canonical lowercase UUID")
    named = next((roots[name] for name in (client, "gemini", "agy") if name in roots), None)
    root = Path.home() / GEMINI_BRAIN if named is None else Path(named).expanduser()
    parts = (
        (session, ".system_generated", "logs", "transcript.jsonl")
        if named is None
        else (f"{session}.jsonl",)
    )
    path = root.joinpath(*parts)
    # Each component is opened relative to the one before it, without following links, so the file
    # that passes the checks is the very file whose bytes are read: nothing is looked up twice.
    directory = -1
    descriptor = -1
    try:
        directory = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
        for part in parts[:-1]:
            child = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=directory)
            os.close(directory)
            directory = child
        # Non-blocking, so a named pipe or device in the transcript's place is refused by the
        # check below instead of waiting for a writer.
        descriptor = os.open(
            parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory
        )
        if not stat.S_ISREG(os.fstat(descriptor).st_mode):
            raise RuntimeError(f"Gemini session transcript is not a regular file: {path}")
        with os.fdopen(descriptor, "rb") as handle:
            descriptor = -1
            return path, handle.read()
    except OSError as error:
        if error.errno in (errno.ELOOP, errno.ENOTDIR):
            raise RuntimeError(f"Gemini session path {path} contains a symbolic link") from error
        raise RuntimeError(f"Gemini session transcript is missing for {session}: {path}") from error
    finally:
        for fd in (descriptor, directory):
            if fd >= 0:
                os.close(fd)


def _read_session(client: str, session: str, *, native: bool = False) -> tuple[Path, Parsed]:
    """A session's log path and its parsed history.

    When `native` is True (any live registered or standalone agent session), fixture overrides in
    `CK_SESSION_ROOTS` are ignored so model history comes exclusively from the native client root.
    A Gemini transcript is opened, checked and read through one handle."""
    if client in ("gemini", "agy"):
        roots = (
            {}
            if native
            else load_session_roots(
                json.loads(os.environ.get("CK_SESSION_ROOTS", "{}")), "CK_SESSION_ROOTS"
            )
        )
        path, content = _gemini_read(client, session, roots)
        return path, parse(path, client, content)
    if native and client in ("codex", "claude"):
        path = _native_client_log(client, session)
        return path, parse(path, client)
    path = _session_log(client, session)
    return path, parse(path, client)


def session_history(client: str, session: str) -> tuple[list[ModelUse], int, str]:
    """The contribution list, prefix length and sha256 of a named session (see `_read_session`)."""
    _, (models, length, digest, _) = _read_session(client, session)
    return models, length, digest


def history(path: Path, client: str) -> tuple[list[ModelUse], int, str]:
    """Return the contribution list, the prefix length and its sha256."""
    models, length, digest, _ = parse(path, client)
    return models, length, digest


def compress_history(models: Sequence[ModelUse]) -> list[StoredModelUse]:
    """Store a per-turn session history as maximal consecutive model/effort runs."""
    runs: list[ModelRun] = []
    for item in models:
        if runs and (runs[-1]["model"], runs[-1]["effort"]) == (item["model"], item["effort"]):
            runs[-1]["turns"] += 1
        else:
            runs.append({"model": item["model"], "effort": item["effort"], "turns": 1})
    return cast("list[StoredModelUse]", runs)


def expand_history(models: Sequence[StoredModelUse]) -> list[ModelUse]:
    """Expand either legacy per-turn entries or stored runs into the session-history shape."""
    expanded: list[ModelUse] = []
    for item in models:
        turns = item.get("turns", 1)
        if not isinstance(turns, int) or isinstance(turns, bool) or turns < 1:
            raise RecordError("Stored model history turns must be a positive integer")
        expanded.extend({"model": item["model"], "effort": item["effort"]} for _ in range(turns))
    return expanded


def _name(value: object, what: str, client: str, number: int) -> str | None:
    """A model or effort named by a log event: a string, or None when the event leaves it out.

    Any other type is not a value the log can establish, so it is refused here, naming the line,
    rather than exported as a `ModelUse` string it is not."""
    if value is None or value == "":
        return None
    if not isinstance(value, str):
        raise RecordError(
            f"Malformed {client} session event at line {number}: {what} must be a string, "
            f"found {type(value).__name__}; inspect that line of the session log"
        )
    return value


def _gemini_use(data: ModelClasses, model: str, effort: str | None, number: int) -> ModelUse:
    """One Gemini `PLANNER_RESPONSE` as a contribution.

    An explicit effort stands. Otherwise a trailing `-low|medium|high|xhigh|max` is split from the
    model only when what is left resolves through the class master. A model that does not resolve,
    suffixed or not, is a valid event of an unknown model: it is recorded as unknown (its full name,
    never its base name as a recognised model), and the current-selection rules decide. Only a model
    that resolves but names no effort is a malformed event."""

    def resolves(name: str) -> bool:
        return classes.family_for_model(data, "gemini", name) != "unknown"

    if effort:
        return {"model": model, "effort": effort}
    suffixed = GEMINI_EFFORT.fullmatch(model)
    if suffixed and resolves(suffixed["model"]):
        return {"model": suffixed["model"], "effort": suffixed["effort"]}
    if resolves(model):
        raise RuntimeError(f"Unresolvable Gemini effort at event {number}")
    return {"model": model, "effort": suffixed["effort"] if suffixed else "unknown"}


def parse(  # noqa: PLR0912,PLR0915  # linear workflow kept whole so failure ordering stays visible
    path: Path, client: str, raw: bytes | None = None
) -> Parsed:
    """Read the contribution list and the current model selection in one pass.

    The current pair is None when the log does not establish it: a Codex context that lacks a
    model or effort, or a Copilot selection change that no later contribution confirms.
    """
    if raw is None:
        raw = path.read_bytes()
    models: list[ModelUse] = []
    current_model: str | None = None
    current_effort: str | None = None
    codex_current: ModelUse | None = None
    gemini_data: ModelClasses | None = None
    unconfirmed = False
    for number, line in enumerate(raw.splitlines(keepends=True), 1):
        try:
            event = json.loads(line)
            kind = event.get("type")
            data = event.get("payload", event.get("data", event))
            if client == "codex" and kind == "turn_context":
                current_model = _name(data.get("model"), "model", client, number)
                current_effort = _name(
                    data.get("effort", data.get("reasoning_effort")), "effort", client, number
                )
                codex_current = None
                if current_model and current_effort:
                    codex_current = {"model": current_model, "effort": current_effort}
                    models.append({"model": current_model, "effort": current_effort})
            elif client == "copilot":
                selected = False
                if kind == "session.start":
                    current_model = _name(
                        data.get("selectedModel"), "selectedModel", client, number
                    )
                    current_effort = _name(
                        data.get("reasoningEffort"), "reasoningEffort", client, number
                    )
                    selected = True
                elif kind == "session.model_change":
                    current_model = _name(data.get("newModel"), "newModel", client, number)
                    current_effort = _name(
                        data.get("reasoningEffort", current_effort),
                        "reasoningEffort",
                        client,
                        number,
                    )
                    selected = True
                elif kind == "user.message":
                    choice = data.get("responsesReasoning") or {}
                    chosen = _name(choice.get("model"), "responsesReasoning.model", client, number)
                    if chosen:
                        current_model = chosen
                        current_effort = _name(
                            choice.get("effort"), "responsesReasoning.effort", client, number
                        )
                        selected = True
                elif kind in ("assistant.message", "tool.execution_start"):
                    model = _name(data.get("model"), "model", client, number)
                    if not current_model or not current_effort:
                        raise RuntimeError(f"Unselected agent model before event {number}")
                    if model and model != current_model:
                        models.append({"model": model, "effort": current_effort})
                    else:
                        models.append({"model": current_model, "effort": current_effort})
                    unconfirmed = False
                if selected and models:
                    last = models[-1]
                    if (
                        not current_model
                        or not current_effort
                        or current_model != last["model"]
                        or current_effort != last["effort"]
                    ):
                        unconfirmed = True
            elif client == "claude" and kind in ("assistant", "assistant.message"):
                message = data.get("message")
                # Claude also emits synthetic "No response requested." events with this model marker.
                if data.get("isApiErrorMessage") is True or (
                    isinstance(message, dict) and message.get("model") == "<synthetic>"
                ):
                    continue
                model = _name((message or {}).get("model"), "model", client, number)
                effort = _name(data.get("effort"), "effort", client, number) or _name(
                    data.get("reasoning_effort"), "reasoning_effort", client, number
                )
                if not model or not effort:
                    raise RuntimeError(f"Unresolvable Claude effort at event {number}")
                models.append({"model": model, "effort": effort})
            elif client in ("gemini", "agy") and kind == "PLANNER_RESPONSE":
                model = _name(event.get("model"), "model", client, number)
                effort = _name(event.get("effort"), "effort", client, number) or _name(
                    event.get("reasoning_effort"), "reasoning_effort", client, number
                )
                if not model:
                    raise RuntimeError(f"Unresolvable Gemini effort at event {number}")
                if gemini_data is None:
                    gemini_data = classes.master()[0]
                models.append(_gemini_use(gemini_data, model, effort, number))
        except (json.JSONDecodeError, TypeError, AttributeError) as error:
            raise RuntimeError(f"Unparseable {client} session event at line {number}") from error
    if not models:
        raise RuntimeError("Session model history is unresolvable")
    if client == "codex":
        current = codex_current
    elif client == "copilot":
        current = None if unconfirmed else models[-1].copy()
    else:
        current = models[-1].copy()
    return models, len(raw), hashlib.sha256(raw).hexdigest(), current


def resolve() -> Session:
    row, log, loaded, live_native = _bound_with_mode()
    if row is None:
        return {"human": True, "identity": "human", "family": "human", "role": "owner"}
    identity = row.get("name")
    client = row.get("brand")
    session = row.get("session_id")
    if not identity or not client or not session:
        raise RuntimeError("Bound session registry entry is incomplete")
    if log:
        path = log
        models, offset, digest, current = loaded or parse(path, client)
    else:
        path, (models, offset, digest, current) = _read_session(client, session, native=live_native)
    result: AgentSession = {
        "identity": identity,
        "client": client,
        "session": session,
        "role": row.get("role"),
        "models": models,
        "current": current,
        "families": sorted({item["model"] for item in models}),
        "evidence": {"path": str(path), "offset": offset, "sha256": digest},
    }
    if log:
        result["pid"] = row["pid"]
    return result
