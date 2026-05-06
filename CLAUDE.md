# Decisions MCP Server

A centralized decisioning engine that any Claude CLI, eng-team agent, or project tool can call to get ranked task lists, next-action recommendations, and agent routing.

## Architecture

- **Python MCP server** (`src/server.py`) — exposes MCP tools, handles I/O, calls Rust extension
- **Rust scoring core** (`rust_core/`) — CPU-bound algorithms: dependency graph traversal, certainty weighting, priority scoring, topological sort

## Rust Extension (`rust_core/`)

Built as a Python extension via PyO3/maturin. Exported symbols:
- `score_tasks(tasks: list[dict]) -> list[dict]` — ranks tasks by dependency order, certainty, context locality; returns sorted list with `score` field added
- `build_dependency_graph(tasks: list[dict]) -> dict` — returns adjacency graph from task dependency declarations
- `topological_sort(graph: dict) -> list[str]` — stable topo sort respecting declared dependencies

## MCP Tools

| Tool | Description |
|------|-------------|
| `score_tasks` | Rank a list of tasks; returns sorted with scores |
| `next_action` | Given project_path + optional context string, return the single highest-value next task |
| `route_to_agent` | Given a task dict, return which agent type (architect/frontend/backend/etc.) should handle it |
| `plan_sprint` | Given a backlog list, select and order tasks for a sprint within a token/time budget |

## Stack

- Python 3.11+, `mcp` SDK (Python), `fastapi` for any REST endpoints
- Rust (stable), PyO3, maturin for building the extension
- No database — stateless; callers pass tasks in, scores come back out

## Key Design Principles

- **Stateless scoring** — no DB writes; pure function input→output
- **Budget-aware** — every tool accepts an optional `budget` param (token count or time limit)
- **yourmemory-aware** — `next_action` can optionally query yourmemory MCP for recent context
