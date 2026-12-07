//! Views: the same model state, read from another place the implementation keeps it.
//!
//! A driver's `observe` reads each model field from one place: Raft's term from the node's
//! memory, say. Implementations keep many fields in more than one place (memory and the
//! persisted hard state; the commit index and what the application was handed), and a bug
//! in a copy the driver doesn't read passes every check, because neither the observation nor
//! the model ever sees it. A view is a second reading of some model fields from such a copy.
//! The harness requires each view to agree with the observation at every state it checks;
//! the observation itself is still what `spock trace` judges, so a view adds no model
//! semantics and needs no spec change.
//!
//! Paths are [`crate::audit::flatten`]'s: `node.n1.term`, `node.n1.log[0]`; a map field
//! (`[key, value]` pairs in the observation's JSON) is entered by its key. A view's value at
//! a path is compared leaf by leaf with the observation's under that path, and an array's
//! length is compared too.

use serde_json::{Value, json};

use crate::audit::flatten;

/// Some model fields as one copy of the implementation's state holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// What the copy is, for a failure's message: `storage`, `applied`.
    pub name: String,
    /// The fields, by path, and their values in this copy.
    pub fields: Vec<(String, Value)>,
}

/// Where the views disagree with the observation: one `{view, path, observed, view}` per leaf.
pub fn disagreements(observed: &Value, views: &[View]) -> Vec<Value> {
    if views.is_empty() {
        return vec![];
    }
    let seen = flatten(observed);
    let mut out = vec![];
    for v in views {
        for (path, value) in &v.fields {
            for (leaf, x) in flatten(value) {
                let full = if leaf.is_empty() {
                    path.clone()
                } else if leaf.starts_with('[') || leaf.starts_with('.') {
                    format!("{path}{leaf}")
                } else {
                    format!("{path}.{leaf}")
                };
                if seen.get(&full) != Some(&x) {
                    out.push(json!({
                        "view": v.name, "path": full, "observed": seen.get(&full), "in_view": x,
                    }));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs() -> Value {
        json!({"node": [["n1", {"term": 2, "log": [1, 2]}]]})
    }

    #[test]
    fn agreeing_views_pass() {
        let v = View {
            name: "storage".into(),
            fields: vec![
                ("node.n1.term".into(), json!(2)),
                ("node.n1.log".into(), json!([1, 2])),
            ],
        };
        assert!(disagreements(&obs(), &[v]).is_empty());
    }

    #[test]
    fn a_stale_copy_disagrees() {
        let v = View {
            name: "storage".into(),
            fields: vec![
                ("node.n1.term".into(), json!(0)),
                ("node.n1.log".into(), json!([1])),
            ],
        };
        let d = disagreements(&obs(), &[v]);
        let paths: Vec<&str> = d.iter().map(|x| x["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["node.n1.term", "node.n1.log.len"]);
    }

    #[test]
    fn a_field_the_observation_lacks_disagrees() {
        let v = View {
            name: "x".into(),
            fields: vec![("node.n2.term".into(), json!(1))],
        };
        assert_eq!(disagreements(&obs(), &[v]).len(), 1);
    }
}
