use std::collections::{HashMap, HashSet};

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

struct TaskData {
    id: String,
    priority: f64,
    certainty: f64,
    dependencies: Vec<String>,
}

fn parse_tasks(tasks: &Bound<'_, PyList>) -> PyResult<Vec<TaskData>> {
    tasks
        .iter()
        .map(|item| {
            let d = item.downcast::<PyDict>()?;
            let id = d
                .get_item("id")?
                .and_then(|v| v.extract::<String>().ok())
                .unwrap_or_default();
            let priority = d
                .get_item("priority")?
                .and_then(|v| v.extract::<f64>().ok())
                .unwrap_or(5.0)
                .clamp(0.0, 10.0);
            let certainty = d
                .get_item("certainty")?
                .and_then(|v| v.extract::<f64>().ok())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let dependencies: Vec<String> = d
                .get_item("dependencies")?
                .map(|v| -> PyResult<Vec<String>> {
                    v.downcast::<PyList>()?
                        .iter()
                        .map(|i| i.extract::<String>())
                        .collect()
                })
                .transpose()?
                .unwrap_or_default();
            Ok(TaskData {
                id,
                priority,
                certainty,
                dependencies,
            })
        })
        .collect()
}

fn kahn_sort(tasks: &[TaskData]) -> Vec<String> {
    let task_ids: HashSet<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    let mut in_degree: HashMap<&str, usize> =
        tasks.iter().map(|t| (t.id.as_str(), 0usize)).collect();
    let mut reverse_adj: HashMap<&str, Vec<&str>> = HashMap::new();

    for task in tasks {
        for dep in &task.dependencies {
            if task_ids.contains(dep.as_str()) {
                *in_degree.entry(task.id.as_str()).or_insert(0) += 1;
                reverse_adj
                    .entry(dep.as_str())
                    .or_default()
                    .push(task.id.as_str());
            }
        }
    }

    let mut queue: Vec<&str> = {
        let mut q: Vec<&str> = in_degree
            .iter()
            .filter(|(_, &d)| d == 0)
            .map(|(&id, _)| id)
            .collect();
        q.sort_unstable();
        q
    };

    let mut result: Vec<String> = Vec::with_capacity(tasks.len());
    let mut qi = 0;

    while qi < queue.len() {
        let node = queue[qi];
        qi += 1;
        result.push(node.to_owned());

        if let Some(dependents) = reverse_adj.get(node) {
            let mut next: Vec<&str> = dependents
                .iter()
                .copied()
                .filter_map(|d| {
                    let deg = in_degree.get_mut(d)?;
                    *deg = deg.saturating_sub(1);
                    (*deg == 0).then_some(d)
                })
                .collect();
            next.sort_unstable();
            queue.extend(next);
        }
    }

    for t in tasks {
        if !result.iter().any(|r| r == &t.id) {
            result.push(t.id.clone());
        }
    }

    result
}

fn score_tasks_impl(task_data: &[TaskData]) -> Vec<(f64, usize)> {
    let topo = kahn_sort(task_data);
    let topo_pos: HashMap<&str, usize> = topo
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let n = task_data.len().max(1);

    let mut indexed_scores: Vec<(f64, usize)> = task_data
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let pos = topo_pos.get(t.id.as_str()).copied().unwrap_or(n);
            let dep_score = 1.0 - pos as f64 / n as f64;
            let score = t.priority / 10.0 * 0.4 + t.certainty * 0.3 + dep_score * 0.3;
            (score, i)
        })
        .collect();

    indexed_scores
        .sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    indexed_scores
}

#[pyfunction]
fn score_tasks<'py>(
    py: Python<'py>,
    tasks: &Bound<'py, PyList>,
) -> PyResult<Bound<'py, PyList>> {
    let task_data = parse_tasks(tasks)?;
    let items: Vec<Bound<'py, PyAny>> = tasks.iter().collect();

    let indexed_scores = score_tasks_impl(&task_data);

    let result = PyList::empty_bound(py);
    for (score, idx) in &indexed_scores {
        let orig = items[*idx].downcast::<PyDict>()?;
        let new_d = orig.copy()?;
        new_d.set_item("score", *score)?;
        result.append(&new_d)?;
    }
    Ok(result)
}

#[pyfunction]
fn build_dependency_graph<'py>(
    py: Python<'py>,
    tasks: &Bound<'py, PyList>,
) -> PyResult<Bound<'py, PyDict>> {
    let task_data = parse_tasks(tasks)?;
    let graph = PyDict::new_bound(py);
    for t in &task_data {
        let deps = PyList::new_bound(py, t.dependencies.iter().map(String::as_str));
        graph.set_item(&t.id, deps)?;
    }
    Ok(graph)
}

#[pyfunction]
fn topological_sort<'py>(
    py: Python<'py>,
    graph: &Bound<'py, PyDict>,
) -> PyResult<Bound<'py, PyList>> {
    let tasks: Vec<TaskData> = graph
        .iter()
        .map(|(k, v)| -> PyResult<TaskData> {
            let id = k.extract::<String>()?;
            let dependencies = v
                .downcast::<PyList>()?
                .iter()
                .map(|i| i.extract::<String>())
                .collect::<PyResult<Vec<_>>>()?;
            Ok(TaskData {
                id,
                priority: 5.0,
                certainty: 0.5,
                dependencies,
            })
        })
        .collect::<PyResult<Vec<_>>>()?;

    let sorted = kahn_sort(&tasks);
    Ok(PyList::new_bound(py, sorted.iter().map(String::as_str)))
}

// CANONICAL agent-routing table. Order is precedence (first match wins) and the
// keyword sets are deduplicated so no keyword appears in two categories.
// This MUST stay byte-for-byte in sync with `_AGENT_KEYWORDS` in src/server.py.
// Backend is last because ".py"/"api" are the broadest signals.
static AGENT_KEYWORDS: &[(&str, &[&str])] = &[
    (
        "frontend",
        &[
            ".tsx", ".jsx", ".ts", ".css", ".html", "react", "next", "component", "page", "ui",
            "style", "render", "view", "template",
        ],
    ),
    (
        "database",
        &[
            ".sql", "migration", "alembic", "sqlalchemy", "orm", "schema", "table", "index",
            "postgres", "sqlite", "mongo", "query", "database", "db",
        ],
    ),
    (
        "ai_pipeline",
        &[
            "agent", "langchain", "langgraph", "celery", "llm", "prompt", "embedding", "pipeline",
            "model", "train", "inference", "dataset", "etl", "ml",
        ],
    ),
    (
        "infrastructure",
        &[
            "dockerfile", ".yml", ".yaml", "docker", "kubernetes", "helm", "terraform", "ci", "cd",
            "deploy", "devops", "cloud", "cargo", "rust", "build", "infra",
        ],
    ),
    (
        "backend",
        &[
            ".py", "api", "fastapi", "rest", "endpoint", "server", "router", "auth", "route",
            "handler", "middleware", "http", "request", "response",
        ],
    ),
];

#[pyfunction]
fn route_to_agent(task: &Bound<'_, PyDict>) -> PyResult<String> {
    if let Some(v) = task.get_item("agent_type")? {
        let s = v.extract::<String>()?;
        if !s.is_empty() {
            return Ok(s);
        }
    }

    let description = task
        .get_item("description")?
        .and_then(|v| v.extract::<String>().ok())
        .unwrap_or_default();

    // `target_files` is a list of paths from every real caller (eng_team architect,
    // dispatcher, etc.). Join it into the haystack; tolerate a bare string defensively.
    let target_files = task
        .get_item("target_files")?
        .and_then(|v| {
            v.downcast::<PyList>()
                .ok()
                .map(|l| {
                    l.iter()
                        .filter_map(|i| i.extract::<String>().ok())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .or_else(|| v.extract::<String>().ok())
        })
        .unwrap_or_default();

    let haystack = format!("{} {}", description, target_files).to_lowercase();

    for (agent, keywords) in AGENT_KEYWORDS {
        if keywords.iter().any(|kw| haystack.contains(kw)) {
            return Ok(agent.to_string());
        }
    }

    Ok("generic".to_string())
}

#[pyfunction]
fn plan_sprint<'py>(
    py: Python<'py>,
    backlog: &Bound<'py, PyList>,
    budget: Option<usize>,
    time_limit: Option<f64>,
) -> PyResult<Bound<'py, PyList>> {
    let task_data = parse_tasks(backlog)?;
    let items: Vec<Bound<'py, PyAny>> = backlog.iter().collect();

    let indexed_scores = score_tasks_impl(&task_data);

    let max_tasks = budget.unwrap_or(usize::MAX);
    let max_hours = time_limit.unwrap_or(f64::INFINITY);

    // Greedy selection by score within the budget — collect indices into task_data.
    let mut selected: Vec<usize> = Vec::new();
    let mut total_hours = 0.0_f64;
    for (_score, idx) in &indexed_scores {
        if selected.len() >= max_tasks {
            break;
        }
        let orig = items[*idx].downcast::<PyDict>()?;
        let hours = orig
            .get_item("estimated_hours")?
            .and_then(|v| v.extract::<f64>().ok())
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or(1.0);
        if total_hours + hours > max_hours {
            continue;
        }
        total_hours += hours;
        selected.push(*idx);
    }

    // Drop any selected task whose in-backlog dependencies weren't also selected,
    // so the sprint never contains a task that can't run. Repeat to fixpoint
    // (dropping a task can orphan its dependents).
    let backlog_ids: HashSet<&str> = task_data.iter().map(|t| t.id.as_str()).collect();
    loop {
        let selected_ids: HashSet<&str> =
            selected.iter().map(|&i| task_data[i].id.as_str()).collect();
        let before = selected.len();
        selected.retain(|&i| {
            task_data[i].dependencies.iter().all(|d| {
                !backlog_ids.contains(d.as_str()) || selected_ids.contains(d.as_str())
            })
        });
        if selected.len() == before {
            break;
        }
    }

    let score_of: HashMap<usize, f64> =
        indexed_scores.iter().map(|(s, i)| (*i, *s)).collect();
    let result = PyList::empty_bound(py);
    for idx in &selected {
        let orig = items[*idx].downcast::<PyDict>()?;
        let new_d = orig.copy()?;
        new_d.set_item("score", score_of[idx])?;
        result.append(&new_d)?;
    }

    Ok(result)
}

#[pymodule]
fn decisions_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(score_tasks, m)?)?;
    m.add_function(wrap_pyfunction!(build_dependency_graph, m)?)?;
    m.add_function(wrap_pyfunction!(topological_sort, m)?)?;
    m.add_function(wrap_pyfunction!(route_to_agent, m)?)?;
    m.add_function(wrap_pyfunction!(plan_sprint, m)?)?;
    Ok(())
}
