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

#[pyfunction]
fn score_tasks<'py>(
    py: Python<'py>,
    tasks: &Bound<'py, PyList>,
) -> PyResult<Bound<'py, PyList>> {
    let task_data = parse_tasks(tasks)?;
    let items: Vec<Bound<'py, PyAny>> = tasks.iter().collect();

    let topo = kahn_sort(&task_data);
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

#[pymodule]
fn decisions_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(score_tasks, m)?)?;
    m.add_function(wrap_pyfunction!(build_dependency_graph, m)?)?;
    m.add_function(wrap_pyfunction!(topological_sort, m)?)?;
    Ok(())
}
