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
# Pure-Python fallbacks (used when Rust extension is not installed)
# ---------------------------------------------------------------------------

def _py_score_tasks(tasks: list[dict]) -> list[dict]:
    def _score(t: dict) -> float:
        priority = float(t.get("priority", 5)) / 10.0
        certainty = float(t.get("certainty", 0.5))
        return priority * 0.5 + certainty * 0.5

    return sorted(
        [{**t, "score": _score(t)} for t in tasks],
        key=lambda t: t["score"],
        reverse=True,
    )


_AGENT_KEYWORDS: dict[str, list[str]] = {
    "frontend":       [".tsx", ".ts", ".jsx", ".css", "react", "next", "component", "page", "ui"],
    "database":       [".sql", "migration", "alembic", "sqlalchemy", "model", "orm", "schema"],
    "infrastructure": ["dockerfile", ".yml", ".yaml", "docker", "ci/cd", "terraform", "helm", "deploy"],
    "ai_pipeline":    ["agent", "langchain", "langgraph", "celery", "llm", "prompt", "embedding", "pipeline"],
    "backend":        [".py", "api", "fastapi", "rest", "endpoint", "server", "router"],
}


def _classify_agent(task: dict) -> str:
    needle = (
        task.get("description", "")
        + " "
        + " ".join(task.get("target_files", []))
    ).lower()
    for agent_type, keywords in _AGENT_KEYWORDS.items():
        if any(kw in needle for kw in keywords):
            return agent_type
    return "generic"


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
    budget: Optional[int] = None,
) -> dict:
    """Return the single highest-value next task for a project.

    Reads from `tasks.json` in `project_path`, or use the `tasks` param to pass a list inline.
    `context` is reserved for future yourmemory integration.
    """
    task_list: list[dict] = tasks or []

    if not task_list:
        tasks_file = Path(project_path) / "tasks.json"
        if tasks_file.exists():
            task_list = json.loads(tasks_file.read_text(encoding="utf-8"))

    if not task_list:
        return {"error": "No tasks found. Pass tasks inline or create tasks.json in project_path."}

    ranked = score_tasks(task_list, budget=budget)
    return ranked[0] if ranked else {}


@mcp.tool()
def route_to_agent(task: dict) -> str:
    """Return which agent type should handle a task.

    Returns one of: frontend, backend, database, ai_pipeline, infrastructure, generic.
    Uses the task's `agent_type` field if already set; otherwise infers from description and target_files.
    """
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
    """
    ranked = score_tasks(backlog)
    result: list[dict] = []
    total_hours = 0.0

    for task in ranked:
        if budget and len(result) >= budget:
            break
        hours = float(task.get("estimated_hours", 1.0))
        if time_limit is not None and total_hours + hours > time_limit:
            continue
        result.append(task)
        total_hours += hours

    return result


if __name__ == "__main__":
    mcp.run()
