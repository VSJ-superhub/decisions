# Decisions MCP Server

Stateless decisioning engine. Any Claude CLI, eng-team agent, or project tool can call it to get ranked task lists, next-action recommendations, and agent routing.

## Setup

### Prerequisites

- Python 3.11+
- Rust (stable) — install via [rustup](https://rustup.rs/)
- maturin — `pip install maturin`

### 1. Build the Rust extension

```bash
maturin develop --release
```

This compiles `rust_core/` and installs `decisions_core` into the active Python environment. Re-run after any changes to `rust_core/src/lib.rs`.

### 2. Install Python dependencies

```bash
pip install "mcp[cli]>=1.0"
```

Or install everything in one step:

```bash
pip install -e ".[dev]"   # once pyproject.toml dependencies are resolved by pip
```

### 3. Run the server

```bash
python src/server.py
```

Or via the MCP CLI:

```bash
mcp run src/server.py
```

### 4. Register with Claude Code (optional)

Add to your Claude Code MCP config:

```json
{
  "mcpServers": {
    "decisions": {
      "command": "python",
      "args": ["<PROJECT>/src/server.py"]
    }
  }
}
```

---

## MCP Tools

| Tool | Description |
|---|---|
| `score_tasks` | Rank a task list by dependency order, certainty, and priority |
| `next_action` | Return the single highest-value task for a project |
| `route_to_agent` | Return which agent type should handle a task |
| `plan_sprint` | Select and order tasks for a sprint within a budget |

### `score_tasks`

```json
{
  "tasks": [{ "id": "A", "priority": 8, "certainty": 0.9, "dependencies": [] }],
  "budget": 10
}
```

Returns the same list sorted descending by `score` (0–1), with `score` added to each task.

### `next_action`

```json
{
  "project_path": "/path/to/project",
  "context": "optional free-text context",
  "tasks": [...]
}
```

Pass `tasks` inline, or drop a `tasks.json` in `project_path`. Returns the single top-scored task.

### `route_to_agent`

```json
{
  "task": { "id": "B", "description": "Add REST endpoint in FastAPI" }
}
```

Returns one of: `frontend`, `backend`, `database`, `ai_pipeline`, `infrastructure`, `generic`.

### `plan_sprint`

```json
{
  "backlog": [...],
  "budget": 5,
  "time_limit": 20.0
}
```

Returns an ordered sprint list capped at `budget` tasks or `time_limit` total `estimated_hours`.

---

## Task Schema

```json
{
  "id": "unique-id",
  "description": "What to implement",
  "priority": 7,
  "certainty": 0.8,
  "dependencies": ["other-task-id"],
  "agent_type": "backend",
  "estimated_hours": 2.0
}
```

| Field | Type | Default | Notes |
|---|---|---|---|
| `id` | string | `""` | Unique identifier for dependency graph |
| `description` | string | `""` | Human-readable task description |
| `priority` | float 0–10 | `5` | Higher = more important |
| `certainty` | float 0–1 | `0.5` | How well-defined the task is |
| `dependencies` | string[] | `[]` | IDs of tasks that must run first |
| `agent_type` | string | inferred | Overrides routing classification |
| `estimated_hours` | float | `1.0` | Used by `plan_sprint` time budget |

All fields except `id` are optional. Unknown fields are passed through and ignored by the scoring engine.

---

## Architecture

```
decisions/
├── pyproject.toml          # maturin build config
├── rust_core/
│   ├── Cargo.toml
│   └── src/lib.rs          # score_tasks, build_dependency_graph, topological_sort
└── src/
    └── server.py           # FastMCP server exposing four tools
```

- **Rust core** — PyO3 extension built with maturin. Implements Kahn's topological sort for dependency ordering, then scores tasks with a weighted formula: `priority×0.4 + certainty×0.3 + dep_order×0.3`.
- **Python server** — FastMCP wrapper. Falls back to a pure-Python scorer if the Rust extension is not installed (useful for development without Rust toolchain).

## Scoring Formula

```
score = (priority / 10) × 0.4
      + certainty × 0.3
      + (1 − topo_position / n) × 0.3
```

Tasks earlier in topological order (no unresolved dependencies) receive higher `dep_order` scores, naturally scheduling blockers before blocked tasks.
