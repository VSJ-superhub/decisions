"""Decisions MCP server — stateless task scoring, routing, and sprint planning."""
from __future__ import annotations

import json
import logging
from pathlib import Path
from typing import Optional

from mcp.server.fastmcp import FastMCP

logger = logging.getLogger(__name__)

try:
    import decisions_core as _core
    _RUST = True
except ImportError:
    _RUST = False
    logger.warning(
        "decisions_core Rust extension not found — falling back to pure-Python scoring. "
        "Run `maturin develop` in rust_core/ to enable the optimized implementation."
    )

mcp = FastMCP("decisions")

# ---------------------------------------------------------------------------
# Pure-Python fallbacks (used when Rust extension is not installed).
#
# These MUST stay behaviour-identical to rust_core/src/lib.rs: same scoring
# formula, same Kahn topological ordering, same routing table/precedence, same
# sprint-selection semantics. A "fallback" that returns different answers based
# on whether a binary happens to be installed is worse than no fallback at all.
# ---------------------------------------------------------------------------


def _kahn_sort(tasks: list[dict]) -> list[str]:
    """Stable topological order of task ids (mirrors lib.rs::kahn_sort).

    Ties are broken by sorted id. Nodes in a dependency cycle never reach
    in-degree 0 and are appended at the end in original order.
    """
    ids = [str(t.get("id", "")) for t in tasks]
    id_set = set(ids)
    in_degree: dict[str, int] = {i: 0 for i in ids}
    reverse_adj: dict[str, list[str]] = {}

    for t in tasks:
        tid = str(t.get("id", ""))
        for dep in t.get("dependencies", []) or []:
            dep = str(dep)
            if dep in id_set:
                in_degree[tid] += 1
                reverse_adj.setdefault(dep, []).append(tid)

    queue = sorted([i for i, d in in_degree.items() if d == 0])
    result: list[str] = []
    qi = 0
    while qi < len(queue):
        node = queue[qi]
        qi += 1
        result.append(node)
        nxt = []
        for dependent in reverse_adj.get(node, []):
            in_degree[dependent] -= 1
            if in_degree[dependent] == 0:
                nxt.append(dependent)
        queue.extend(sorted(nxt))

    seen = set(result)
    for i in ids:  # cycle members / leftovers, original order
        if i not in seen:
            result.append(i)
            seen.add(i)
    return result


def _scored(tasks: list[dict]) -> list[dict]:
    """Attach a `score` to each task using the canonical weighted formula:
    priority/10*0.4 + certainty*0.3 + dep_order*0.3.
    """
    topo = _kahn_sort(tasks)
    topo_pos = {tid: i for i, tid in enumerate(topo)}
    n = max(len(tasks), 1)

    out = []
    for t in tasks:
        priority = min(max(float(t.get("priority", 5)), 0.0), 10.0)
        certainty = min(max(float(t.get("certainty", 0.5)), 0.0), 1.0)
        pos = topo_pos.get(str(t.get("id", "")), n)
        dep_score = 1.0 - pos / n
        score = priority / 10.0 * 0.4 + certainty * 0.3 + dep_score * 0.3
        out.append({**t, "score": score})
    return out


def _py_score_tasks(tasks: list[dict]) -> list[dict]:
    return sorted(_scored(tasks), key=lambda t: t["score"], reverse=True)


# CANONICAL agent-routing table. Order is precedence (first match wins) and the
# keyword sets are deduplicated so no keyword appears in two categories.
# This MUST stay byte-for-byte in sync with AGENT_KEYWORDS in rust_core/src/lib.rs.
# Backend is last because ".py"/"api" are the broadest signals.
_AGENT_KEYWORDS: dict[str, list[str]] = {
    "frontend":       [".tsx", ".jsx", ".ts", ".css", ".html", "react", "next", "component",
                       "page", "ui", "style", "render", "view", "template"],
    "database":       [".sql", "migration", "alembic", "sqlalchemy", "orm", "schema", "table",
                       "index", "postgres", "sqlite", "mongo", "query", "database", "db"],
    "ai_pipeline":    ["agent", "langchain", "langgraph", "celery", "llm", "prompt", "embedding",
                       "pipeline", "model", "train", "inference", "dataset", "etl", "ml"],
    "infrastructure": ["dockerfile", ".yml", ".yaml", "docker", "kubernetes", "helm", "terraform",
                       "ci", "cd", "deploy", "devops", "cloud", "cargo", "rust", "build", "infra"],
    "backend":        [".py", "api", "fastapi", "rest", "endpoint", "server", "router", "auth",
                       "route", "handler", "middleware", "http", "request", "response"],
}


def _classify_agent(task: dict) -> str:
    needle = (
        task.get("description", "")
        + " "
        + " ".join(task.get("target_files", []) or [])
    ).lower()
    for agent_type, keywords in _AGENT_KEYWORDS.items():
        if any(kw in needle for kw in keywords):
            return agent_type
    return "generic"


def _py_plan_sprint(
    backlog: list[dict],
    budget: Optional[int] = None,
    time_limit: Optional[float] = None,
) -> list[dict]:
    ranked = _py_score_tasks(backlog)
    backlog_ids = {str(t.get("id", "")) for t in backlog}

    # Greedy selection by score within the budget.
    selected: list[dict] = []
    total_hours = 0.0
    for task in ranked:
        if budget is not None and len(selected) >= budget:
            break
        hours = float(task.get("estimated_hours", 1.0))
        if not (hours > 0):
            hours = 1.0
        if time_limit is not None and total_hours + hours > time_limit:
            continue
        total_hours += hours
        selected.append(task)

    # Drop any task whose in-backlog dependencies weren't also selected, so the
    # sprint never contains a task that can't run. Repeat to fixpoint.
    while True:
        selected_ids = {str(t.get("id", "")) for t in selected}
        kept = [
            t for t in selected
            if all(
                str(d) not in backlog_ids or str(d) in selected_ids
                for d in (t.get("dependencies", []) or [])
            )
        ]
        if len(kept) == len(selected):
            break
        selected = kept
    return selected


# ---------------------------------------------------------------------------
# MCP Tools
# ---------------------------------------------------------------------------

@mcp.tool()
def score_tasks(tasks: list[dict], budget: Optional[int] = None) -> list[dict]:
    """Rank tasks by dependency order, certainty, and priority.

    Returns the same list sorted descending by score, with a `score` field (0–1) added to each task.
    Pass `budget` to cap the number of results returned.
    """
    result: list[dict] = _core.score_tasks(tasks) if _RUST else _py_score_tasks(tasks)
    return result[:budget] if budget else result


@mcp.tool()
def next_action(
    project_path: str,
    context: Optional[str] = None,
    tasks: Optional[list[dict]] = None,
) -> dict:
    """Return the single highest-value next task for a project.

    Reads from `tasks.json` in `project_path`, or use the `tasks` param to pass a list inline.
    `context` is reserved for future yourmemory integration.
    """
    task_list: list[dict] = tasks or []

    if not task_list:
        tasks_file = Path(project_path) / "tasks.json"
        if tasks_file.exists():
            try:
                task_list = json.loads(tasks_file.read_text(encoding="utf-8"))
            except (json.JSONDecodeError, OSError) as exc:
                return {"error": f"Could not read tasks.json: {exc}"}
            if not isinstance(task_list, list):
                return {"error": "tasks.json must contain a JSON array of task objects."}

    if not task_list:
        return {"error": "No tasks found. Pass tasks inline or create tasks.json in project_path."}

    ranked = score_tasks(task_list)
    return ranked[0] if ranked else {}


@mcp.tool()
def route_to_agent(task: dict) -> str:
    """Return which agent type should handle a task.

    Returns one of: frontend, backend, database, ai_pipeline, infrastructure, generic.
    Uses the task's `agent_type` field if already set; otherwise infers from description and target_files.
    """
    if _RUST:
        return _core.route_to_agent(task)
    explicit = task.get("agent_type")
    if explicit and isinstance(explicit, str):
        return explicit
    return _classify_agent(task)


@mcp.tool()
def plan_sprint(
    backlog: list[dict],
    budget: Optional[int] = None,
    time_limit: Optional[float] = None,
) -> list[dict]:
    """Select and order tasks for a sprint within a task-count or time budget.

    `budget`: max number of tasks to include.
    `time_limit`: max total `estimated_hours` across selected tasks.
    Tasks are ranked by score; lower-scored tasks are skipped if they would bust the time budget.
    A selected task whose dependencies didn't make the cut is dropped, so the sprint is always runnable.
    """
    if _RUST:
        return _core.plan_sprint(backlog, budget, time_limit)
    return _py_plan_sprint(backlog, budget, time_limit)


if __name__ == "__main__":
    mcp.run()
