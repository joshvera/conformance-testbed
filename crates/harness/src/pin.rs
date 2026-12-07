//! Shrunk cases as pinned case files.
//!
//! A shrunk case is kept as three files in a folder per failure signature:
//!
//! ```text
//! PINS/<kind>.<action>.<signature hash>/<case hash>.json       the failing inputs
//! PINS/<kind>.<action>.<signature hash>/<case hash>.pass.json  the nearest passing input
//! PINS/<kind>.<action>.<signature hash>/<case hash>.read.json  what tells them apart
//! ```
//!
//! The case and its passing input are bare `[{action, args}]` arrays, as `spock check --pin`
//! and spock-pin write them, so the same replay reads both. When the read says `probe`, the
//! last input of each is tried as a probe after the others (kept only if the implementation
//! takes it), not taken as a step. The read holds the signature, the values that differed,
//! where the case came from (spec, model, seed, walk settings), the edit from the case to its
//! passing input, and how many fresh replays reproduced both.
//!
//! The case hash is of the case file's bytes (and whether its last input is a probe), so a
//! rerun that shrinks to the same case names the same files. Files are never overwritten: an
//! identical file is left as it is, and a different passing input or read for a case already
//! pinned is reported and kept, so a shorter or different shrink of a bug arrives as a new
//! file for review, never as a rewrite.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::shrink::{Case, Shrunk};
use crate::{Failure, Input, Kind, Target, Verdict, Witness};

/// 64-bit FNV-1a, as 16 hex digits: stable across platforms and Rust versions, unlike
/// `std::hash`.
pub fn hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A case file's text: a bare `[{action, args}]` array, pretty-printed, newline at the end.
pub fn render(inputs: &[Input]) -> String {
    let array: Vec<Value> = inputs
        .iter()
        .map(|i| json!({"action": i.action, "args": i.args}))
        .collect();
    let mut text = serde_json::to_string_pretty(&array).expect("JSON");
    text.push('\n');
    text
}

/// Reads a case file.
pub fn parse(text: &str) -> Result<Vec<Input>, String> {
    let array: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    array
        .into_iter()
        .map(|v| {
            Ok(Input {
                action: v["action"]
                    .as_str()
                    .ok_or_else(|| format!("no action in {v}"))?
                    .to_string(),
                args: v["args"].clone(),
            })
        })
        .collect()
}

/// The folder a failure's pins go in: kind, trigger action and a hash of the whole signature,
/// as in `diverged.handle_commit_notice.1f2e3d4c`.
pub fn signature_dir(failure: &Failure) -> String {
    let kind = match &failure.kind {
        Kind::Violated(name) => format!("violated-{name}"),
        // As the signature: a probe taken to a wrong state is a step that diverged.
        Kind::WrongEffect => "diverged".into(),
        k => serde_json::to_value(k)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| format!("{k:?}")),
    };
    let action = failure
        .trigger
        .action
        .rsplit("::")
        .next()
        .unwrap_or(&failure.trigger.action);
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!(
        "{}.{}.{}",
        clean(&kind),
        clean(action),
        &hash(failure.signature().key().as_bytes())[..8]
    )
}

/// The name of a case's files: the hash of its case file, and of whether it ends in a probe.
pub fn case_hash(case: &Case) -> String {
    let mut bytes = render(&case.steps_with_trigger()).into_bytes();
    if case.probe {
        bytes.extend_from_slice(b"probe\n");
    }
    hash(&bytes)
}

/// How the passing input differs from the case: the positions deleted, or the one position
/// replaced and with what.
pub fn edit(case: &[Input], pass: &[Input]) -> Value {
    if case.len() == pass.len() {
        let changed: Vec<usize> = (0..case.len()).filter(|&i| case[i] != pass[i]).collect();
        if let [i] = changed[..] {
            return json!({"replaced": i, "with": {"action": pass[i].action, "args": pass[i].args}});
        }
    }
    // Is `pass` a subsequence of `case`? Then which positions it drops.
    let (mut deleted, mut j) = (vec![], 0);
    for (i, input) in case.iter().enumerate() {
        if j < pass.len() && pass[j] == *input {
            j += 1;
        } else {
            deleted.push(i);
        }
    }
    if j == pass.len() {
        json!({"deleted": deleted})
    } else {
        json!({"other": true})
    }
}

/// Whether `pass` is one edit from `case`: one input deleted, or one replaced.
pub fn one_edit(case: &[Input], pass: &[Input]) -> bool {
    let e = edit(case, pass);
    e.get("replaced").is_some() || e["deleted"].as_array().is_some_and(|d| d.len() == 1)
}

/// The read: what the shrunk case shows that its passing input doesn't, and where it came
/// from. `found` is the caller's: spec, model, seed and walk settings. `reliability` is how
/// many of `replays` fresh replays failed with the signature (case) and passed (pass).
pub fn read(
    shrunk: &Shrunk,
    found: Value,
    replays: usize,
    case_failed: usize,
    pass_passed: Option<usize>,
) -> Value {
    let f = &shrunk.failure;
    let hash = case_hash(&shrunk.case);
    json!({
        "signature": f.signature(),
        "kind": f.kind,
        "trigger": {"action": f.trigger.action, "args": f.trigger.args},
        "probe": shrunk.case.probe,
        "whys": f.whys,
        "fields": f.fields,
        "differences": f.differences,
        "length": shrunk.case.len(),
        "case": format!("{hash}.json"),
        "pass": shrunk.pass.as_ref().map(|p| json!({
            "file": format!("{hash}.pass.json"),
            "edit": edit(&shrunk.case.steps_with_trigger(), p),
            // Else the closest `repair` met: no input one edit away passes.
            "one_edit": one_edit(&shrunk.case.steps_with_trigger(), p),
        })),
        "found": found,
        "reliability": {
            "replays": replays,
            "case_failed": case_failed,
            "pass_passed": pass_passed,
        },
    })
}

/// Each pin's case file, and what was wrong with it, if anything.
pub type Outcomes = Vec<(PathBuf, Result<(), String>)>;

/// What happened to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrote {
    Created,
    /// It was there, byte for byte.
    Same,
    /// A different file was there, and was kept.
    Kept,
}

/// The pin written for one shrunk case.
#[derive(Clone, Debug)]
pub struct Written {
    pub dir: PathBuf,
    pub hash: String,
    pub files: Vec<(PathBuf, Wrote)>,
}

impl Written {
    pub fn summary(&self) -> String {
        let n = |w: Wrote| self.files.iter().filter(|(_, x)| *x == w).count();
        format!(
            "{}/{}: {} created, {} same, {} kept",
            self.dir.file_name().unwrap_or_default().to_string_lossy(),
            self.hash,
            n(Wrote::Created),
            n(Wrote::Same),
            n(Wrote::Kept)
        )
    }

    pub fn json(&self) -> Value {
        json!({
            "dir": self.dir.file_name().map(|d| d.to_string_lossy().to_string()),
            "hash": self.hash,
            "files": self.files.iter().map(|(p, w)| json!({
                "file": p.file_name().map(|d| d.to_string_lossy().to_string()),
                "wrote": format!("{w:?}").to_lowercase(),
            })).collect::<Vec<_>>(),
        })
    }
}

/// Creates `path` with `text` unless it exists; never overwrites.
fn create(path: &Path, text: &str) -> Result<Wrote, String> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut f) => {
            f.write_all(text.as_bytes())
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
            Ok(Wrote::Created)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let old = std::fs::read_to_string(path)
                .map_err(|e| format!("reading {}: {e}", path.display()))?;
            Ok(if old == text {
                Wrote::Same
            } else {
                Wrote::Kept
            })
        }
        Err(e) => Err(format!("creating {}: {e}", path.display())),
    }
}

/// Writes `shrunk` under `root` as its case, passing input and `read`. A case file that is
/// there and different is an error (its name is its content's hash, so only a change in how
/// cases are written can do that); a passing input or read that is there and different is
/// kept, and reported.
pub fn write(root: &Path, shrunk: &Shrunk, read: &Value) -> Result<Written, String> {
    let dir = root.join(signature_dir(&shrunk.failure));
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let hash = case_hash(&shrunk.case);
    let mut files = vec![];
    let case = dir.join(format!("{hash}.json"));
    let wrote = create(&case, &render(&shrunk.case.steps_with_trigger()))?;
    if wrote == Wrote::Kept {
        return Err(format!(
            "{} is there with other inputs than its name's hash",
            case.display()
        ));
    }
    files.push((case, wrote));
    if let Some(pass) = &shrunk.pass {
        let path = dir.join(format!("{hash}.pass.json"));
        let wrote = create(&path, &render(pass))?;
        files.push((path, wrote));
    }
    let path = dir.join(format!("{hash}.read.json"));
    let mut text = serde_json::to_string_pretty(read).expect("JSON");
    text.push('\n');
    let wrote = create(&path, &text)?;
    files.push((path, wrote));
    Ok(Written { dir, hash, files })
}

/// A pinned case read back from its files.
#[derive(Clone, Debug)]
pub struct Pinned {
    /// The case file.
    pub path: PathBuf,
    pub case: Case,
    pub pass: Option<Vec<Input>>,
    /// The read sidecar, if there is one.
    pub read: Value,
}

impl Pinned {
    /// The signature the read records.
    pub fn signature(&self) -> Option<crate::Signature> {
        serde_json::from_value(self.read["signature"].clone()).ok()
    }

    /// The passing input as a case: the same trigger kind as the failing one.
    pub fn pass_case(&self) -> Option<Case> {
        let pass = self.pass.as_ref()?;
        let (trigger, prefix) = pass.split_last()?;
        Some(Case {
            prefix: prefix.to_vec(),
            trigger: trigger.clone(),
            probe: self.case.probe,
        })
    }
}

/// Every pinned case under `root`, in path order; none if `root` doesn't exist. Cases are in
/// signature folders, so files at `root` itself (such as `cargo xtask golden`'s records) are
/// not read.
pub fn load(root: &Path) -> Result<Vec<Pinned>, String> {
    let mut files = BTreeSet::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if dir != root {
                files.insert(path);
            }
        }
    }
    let mut pins = vec![];
    for path in &files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.ends_with(".json") || name.ends_with(".pass.json") || name.ends_with(".read.json")
        {
            continue;
        }
        let stem = name.trim_end_matches(".json");
        let text =
            |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
        let inputs = parse(&text(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
        let read_path = path.with_file_name(format!("{stem}.read.json"));
        let read: Value = if read_path.exists() {
            serde_json::from_str(&text(&read_path)?)
                .map_err(|e| format!("{}: {e}", read_path.display()))?
        } else {
            Value::Null
        };
        let pass_path = path.with_file_name(format!("{stem}.pass.json"));
        let pass = if pass_path.exists() {
            Some(parse(&text(&pass_path)?).map_err(|e| format!("{}: {e}", pass_path.display()))?)
        } else {
            None
        };
        let probe = read["probe"].as_bool().unwrap_or(false);
        let Some((trigger, prefix)) = inputs.split_last() else {
            return Err(format!("{}: no inputs", path.display()));
        };
        pins.push(Pinned {
            path: path.clone(),
            case: Case {
                prefix: prefix.to_vec(),
                trigger: trigger.clone(),
                probe,
            },
            pass,
            read,
        });
    }
    Ok(pins)
}

/// Replays `case` once against a fresh implementation, as the shrinker does.
pub fn replay<T: Target>(
    spec: &Path,
    model: &str,
    make: &dyn Fn() -> T,
    strict: bool,
    case: &Case,
) -> Result<Verdict, String> {
    let witness = Witness {
        action: String::new(),
        inputs: case.steps(),
        probe: case.probe.then(|| case.trigger.clone()),
    };
    let mut seen = Default::default();
    Ok(crate::replay(
        spec,
        model,
        make(),
        &witness,
        &[],
        strict,
        &mut seen,
    )?)
}

/// Replays each pin under `root`, its case and its passing input, in the model and strictness
/// its read records (else `model`, strictly). With `bug`, each case must fail with the
/// signature its read records and each passing input pass: the implementation still has the
/// bug. Without, both must pass: the bug is fixed, or never was. Returns each pin's outcome.
pub fn check<T: Target>(
    spec: &Path,
    model: &str,
    make: &dyn Fn() -> T,
    root: &Path,
    bug: bool,
) -> Result<Outcomes, String> {
    let mut lines = vec![];
    for pin in load(root)? {
        let model = pin.read["found"]["model"].as_str().unwrap_or(model);
        let strict = pin.read["found"]["strict"].as_bool().unwrap_or(true);
        // The inputs must still be a behavior of the model (the trigger only if a step).
        let init = make().observe()?;
        let outcome = (|| {
            if let Some(i) = crate::shrink::valid(spec, model, &init, &pin.case.steps())? {
                return Err(format!("the model no longer takes input {i}"));
            }
            match (replay(spec, model, make, strict, &pin.case)?, bug) {
                (Verdict::Pass, false) => {}
                (Verdict::Fail(f), true) if Some(f.signature()) == pin.signature() => {}
                (v, _) => return Err(format!("case: {v}")),
            }
            if let Some(pass) = pin.pass_case()
                && let Verdict::Fail(f) = replay(spec, model, make, strict, &pass)?
            {
                return Err(format!("passing input: FAIL: {f}"));
            }
            Ok(())
        })();
        lines.push((pin.path, outcome));
    }
    Ok(lines)
}

/// Panics listing each pin [`check`] found wrong; prints how many were checked.
pub fn assert_ok(root: &Path, outcomes: Outcomes) {
    let bad: Vec<String> = outcomes
        .iter()
        .filter_map(|(p, r)| r.as_ref().err().map(|e| format!("{}: {e}", p.display())))
        .collect();
    eprintln!(
        "{} pins under {}, {} wrong",
        outcomes.len(),
        root.display(),
        bad.len()
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn input(action: &str, arg: i64) -> Input {
        Input {
            action: action.into(),
            args: json!([arg]),
        }
    }

    fn shrunk() -> Shrunk {
        let trigger = input("State::poll", 3);
        Shrunk {
            case: Case {
                prefix: vec![input("State::admit", 1), input("State::admit", 2)],
                trigger: trigger.clone(),
                probe: false,
            },
            failure: Failure {
                kind: Kind::Diverged,
                at: 2,
                trigger,
                probe: false,
                whys: BTreeSet::from(["differs".to_string()]),
                fields: BTreeSet::from(["applied".to_string()]),
                differences: vec![json!({"path": "applied", "seen": 2, "spec": 1})],
                detail: String::new(),
            },
            pass: Some(vec![input("State::admit", 2), input("State::poll", 3)]),
            stats: Default::default(),
            slipped: vec![],
        }
    }

    #[test]
    fn hash_is_fnv1a() {
        // FNV-1a 64 test vectors.
        assert_eq!(hash(b""), "cbf29ce484222325");
        assert_eq!(hash(b"a"), "af63dc4c8601ec8c");
    }

    #[test]
    fn edits() {
        let a = vec![input("x", 1), input("y", 2), input("z", 3)];
        assert_eq!(edit(&a, &a[1..]), json!({"deleted": [0]}));
        let mut b = a.clone();
        b[1] = input("y", 9);
        assert_eq!(
            edit(&a, &b),
            json!({"replaced": 1, "with": {"action": "y", "args": [9]}})
        );
        assert_eq!(edit(&a, &[input("q", 0)]), json!({"other": true}));
        assert!(one_edit(&a, &a[1..]) && one_edit(&a, &b));
        assert!(!one_edit(&a, &a[2..]) && !one_edit(&a, &a));
    }

    #[test]
    fn writes_once_and_reads_back() {
        let root = std::env::temp_dir().join(format!("pin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let s = shrunk();
        let r = read(&s, json!({"seed": 1}), 3, 3, Some(3));
        assert_eq!(r["pass"]["edit"], json!({"deleted": [0]}));
        let w = write(&root, &s, &r).unwrap();
        assert!(w.dir.ends_with(signature_dir(&s.failure)));
        assert!(signature_dir(&s.failure).starts_with("diverged.poll."));
        assert!(w.files.iter().all(|(_, x)| *x == Wrote::Created));
        assert_eq!(w.files.len(), 3);
        // The same again changes nothing.
        let again = write(&root, &s, &r).unwrap();
        assert!(again.files.iter().all(|(_, x)| *x == Wrote::Same));
        // Another read for the same case is kept, not overwritten.
        let other = read(&s, json!({"seed": 2}), 3, 3, Some(3));
        let kept = write(&root, &s, &other).unwrap();
        assert_eq!(kept.files.last().unwrap().1, Wrote::Kept);
        let pins = load(&root).unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].case, s.case);
        assert_eq!(pins[0].pass, s.pass);
        assert_eq!(pins[0].read["found"]["seed"], 1);
        assert_eq!(pins[0].signature(), Some(s.failure.signature()));
        // A probe case of the same inputs is another case.
        let mut p = s.clone();
        p.case.probe = true;
        assert_ne!(case_hash(&p.case), case_hash(&s.case));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn files_beside_the_signature_folders_are_not_pins() {
        let root = std::env::temp_dir().join(format!("pin-root-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let s = shrunk();
        write(&root, &s, &read(&s, json!({"seed": 1}), 3, 3, Some(3))).unwrap();
        // `cargo xtask golden` keeps its records at a protocol's root.
        std::fs::write(root.join("lengths.json"), r#"{"m": {"length": 3}}"#).unwrap();
        assert_eq!(load(&root).unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
