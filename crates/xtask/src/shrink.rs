//! `cargo xtask shrink`, `cargo xtask golden` and `cargo xtask pin`: the shrinker's runs.
//!
//! Each runs a driver's ignored `shrink_walks` test with a [`Plan`] built from typed flags and
//! handed over as JSON in `$SHRINK_PLAN`. An unknown flag or value is an error, and so is a
//! run with a failed shrink or pin: the exit code is nonzero.
//!
//! ```text
//! cargo xtask shrink [FLAGS] [PROTOCOL [MUTANT...]]
//! cargo xtask golden [write|check|shortest] [PROTOCOL [MUTANT...]]
//! cargo xtask pin [FLAGS] PROTOCOL
//!
//! FLAGS:
//!   --seeds A..B        walks' seeds (default 1..41)
//!   --steps N           steps per walk (60)
//!   --max N             failing walks shrunk per mutant (5)
//!   --variant V[,V..]   delete (the default), jump, best; repeatable
//!   --probe-every N     probe every input in every Nth state (1; 0: never)
//!   --no-strict         don't fail a refused probe the model enables
//!   --pin               also pin each bug, shrunk with best (shrink only)
//!   --pin-max N         the most bugs to pin
//!   --reliability N     fresh replays of a pin (3)
//!   --reach-max N       spock reach --max-distinct for jump
//!   --model NAME        the model to walk (Multi-Paxos: three_ballots)
//!   --debug             print each candidate tried
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use harness::shrink::{Plan, Variant};
use serde_json::{Value, json};

use super::{Protocol, median, mutate, protocol, root};

const USAGE: &str = "usage: cargo xtask shrink [FLAGS] [PROTOCOL [MUTANT...]]
       cargo xtask golden [write|check|shortest] [PROTOCOL [MUTANT...]]
       cargo xtask pin [FLAGS] PROTOCOL
FLAGS: --seeds A..B --steps N --max N --variant delete|jump|best[,..] --probe-every N
       --no-strict --pin --pin-max N --reliability N --reach-max N --model NAME --debug
PROTOCOL: paxos|multipaxos|inbox|ring|circbuf|memref|unrelated";

/// A command line read: the plan's flags, `--pin`, and the words that aren't flags.
#[derive(Debug, Default)]
struct Args {
    plan: Plan,
    /// Which flags were given, to tell a default from a choice.
    given: Vec<&'static str>,
    pin: bool,
    words: Vec<String>,
}

fn number<N: std::str::FromStr>(flag: &str, value: Option<&String>) -> Result<N, String> {
    let value = value.ok_or_else(|| format!("{flag} needs a value"))?;
    value
        .parse()
        .map_err(|_| format!("{flag}: `{value}` is not a number"))
}

/// Reads the flags after the subcommand. Every flag must be known and its value well formed.
fn parse(args: &[String], plan: Plan) -> Result<Args, String> {
    let mut out = Args {
        plan,
        ..Args::default()
    };
    let mut variants: Option<Vec<Variant>> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let flag: &'static str = match arg.as_str() {
            "--seeds" => {
                let v = it.next().ok_or("--seeds needs A..B")?;
                let (a, b) = v
                    .split_once("..")
                    .ok_or_else(|| format!("--seeds: `{v}` is not A..B"))?;
                let a: u64 = number("--seeds", Some(&a.to_string()))?;
                let b: u64 = number("--seeds", Some(&b.to_string()))?;
                if a >= b {
                    return Err(format!("--seeds: `{v}` is empty"));
                }
                out.plan.seeds = (a, b);
                "--seeds"
            }
            "--steps" => {
                out.plan.steps = number(arg, it.next())?;
                "--steps"
            }
            "--max" => {
                out.plan.shrink = number(arg, it.next())?;
                "--max"
            }
            "--variant" => {
                let v = it.next().ok_or("--variant needs a name")?;
                for name in v.split(',') {
                    let variant = Variant::parse(name.trim()).ok_or_else(|| {
                        format!("--variant: `{name}` is not delete, jump or best")
                    })?;
                    variants.get_or_insert_with(Vec::new).push(variant);
                }
                "--variant"
            }
            "--probe-every" => {
                out.plan.probe_every = number(arg, it.next())?;
                "--probe-every"
            }
            "--no-strict" => {
                out.plan.strict = false;
                "--no-strict"
            }
            "--pin" => {
                out.pin = true;
                "--pin"
            }
            "--pin-max" => {
                out.plan.pin_max = number(arg, it.next())?;
                "--pin-max"
            }
            "--reliability" => {
                out.plan.reliability = number(arg, it.next())?;
                "--reliability"
            }
            "--reach-max" => {
                out.plan.reach_max = Some(number(arg, it.next())?);
                "--reach-max"
            }
            "--model" => {
                out.plan.model = Some(it.next().ok_or("--model needs a name")?.clone());
                "--model"
            }
            "--debug" => {
                out.plan.debug = true;
                "--debug"
            }
            a if a.starts_with('-') => return Err(format!("unknown flag `{a}`")),
            _ => {
                out.words.push(arg.clone());
                continue;
            }
        };
        out.given.push(flag);
    }
    if let Some(v) = variants {
        out.plan.variants = v;
    }
    Ok(out)
}

/// `cargo xtask shrink|golden|pin ...`.
pub fn main(args: &[String]) -> ExitCode {
    let command = args[0].as_str();
    let rest = &args[1..];
    let run = || -> Result<bool, String> {
        match command {
            "golden" => {
                let mut words: Vec<&str> = rest.iter().map(String::as_str).collect();
                if let Some(flag) = words.iter().find(|w| w.starts_with('-')) {
                    return Err(format!("cargo xtask golden takes no flags, not `{flag}`"));
                }
                let mode = match words.first() {
                    Some(&m @ ("write" | "check" | "shortest")) => {
                        words.remove(0);
                        m
                    }
                    _ => "check",
                };
                let (protocol, name) = named(words.first().copied())?;
                let only: Vec<String> = words.iter().skip(1).map(|s| s.to_string()).collect();
                if mode == "shortest" {
                    return Ok(shortest(&protocol, name, &only));
                }
                Ok(golden(&protocol, name, mode == "write", &only))
            }
            "pin" => {
                let first = rest
                    .iter()
                    .find(|a| !a.starts_with('-'))
                    .map(String::as_str);
                let golden = golden_plan(first.unwrap_or("paxos"));
                let args = parse(rest, golden)?;
                if args.pin {
                    return Err("cargo xtask pin always pins; --pin is for shrink".into());
                }
                let (protocol, name) = named(args.words.first().map(String::as_str))?;
                if args.words.len() > 1 {
                    return Err(format!(
                        "cargo xtask pin takes one protocol, not {:?}",
                        args.words
                    ));
                }
                let mut plan = args.plan;
                if !args.given.contains(&"--pin-max") {
                    plan.pin_max = usize::MAX;
                }
                Ok(pin(&protocol, name, plan))
            }
            _ => {
                let args = parse(rest, Plan::default())?;
                let (protocol, name) = named(args.words.first().map(String::as_str))?;
                let only: Vec<String> = args.words.iter().skip(1).cloned().collect();
                Ok(shrink(&protocol, name, &only, args.pin, args.plan))
            }
        }
    };
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn named(name: Option<&str>) -> Result<(Protocol, &'static str), String> {
    protocol(name).ok_or_else(|| format!("unknown protocol `{}`", name.unwrap_or_default()))
}

/// Runs a driver's ignored test `test` with `plan`, writing its records to `out`, and reads
/// them.
fn run_test(package: &str, test: &str, plan: &Plan, out: &Path) -> Result<Vec<Value>, String> {
    let mut plan = plan.clone();
    plan.out = Some(out.to_path_buf());
    let _ = std::fs::remove_file(out);
    let output = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "-p", package, "--test", "replay"])
        .args(["--", "--ignored", "--exact", test, "--nocapture"])
        .env(Plan::VAR, plan.to_env())
        .current_dir(root())
        .output()
        .map_err(|e| format!("running cargo test: {e}"))?;
    if !output.status.success() {
        let log = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = log.lines().rev().take(30).collect();
        return Err(format!(
            "{package} {test} failed:\n{}",
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    // A test that writes no records (a check) leaves no file.
    let Ok(text) = std::fs::read_to_string(out) else {
        return Ok(vec![]);
    };
    text.lines()
        .map(|l| {
            serde_json::from_str(l).map_err(|e| format!("a record that isn't JSON ({e}): {l}"))
        })
        .collect()
}

/// Runs a driver's `shrink_walks` test with `plan`.
fn shrink_walks(package: &str, out: &Path, plan: &Plan) -> Result<Vec<Value>, String> {
    run_test(package, "shrink_walks", plan, out)
}

/// The records' errors: shrinks and pins that failed.
fn errors(records: &[Value]) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| {
            let e = r["error"].as_str()?;
            Some(format!(
                "{} seed {}: {e}",
                r["kind"].as_str().unwrap_or("?"),
                r["seed"]
            ))
        })
        .collect()
}

/// `cargo xtask shrink`: per mutant, the walk tier's verdict and each variant's shrinking.
/// With `--pin`, each bug is also shrunk once with `best` and pinned under
/// `target/shrink/PROTOCOL/pins/MUTANT/` ([`harness::pin`]). Fails if any run, shrink or pin
/// failed.
fn shrink(protocol: &Protocol, name: &str, only: &[String], pin: bool, plan: Plan) -> bool {
    let dir = root().join("target/shrink").join(name);
    std::fs::create_dir_all(&dir).expect("create target/shrink");
    let mut failed: Vec<String> = vec![];
    let mut run = |out: &Path, mutant: Option<&str>| -> Vec<Value> {
        let mut plan = plan.clone();
        if let (true, Some(m)) = (pin, mutant) {
            plan.pins = Some(dir.join("pins").join(m));
        }
        match shrink_walks(protocol.package, out, &plan) {
            Ok(records) => {
                failed.extend(errors(&records));
                records
            }
            Err(e) => {
                failed.push(e);
                vec![]
            }
        }
    };
    let base = run(&dir.join("none.jsonl"), None);
    let false_alarms = base
        .iter()
        .filter(|r| r["kind"] == "walk" && !r["signature"].is_null())
        .count();
    println!(
        "without mutants: {false_alarms} of {} walks fail\n",
        base.len()
    );
    println!(
        "| mutant | walks failing | variant | walk | truncated | shrunk (median, min-max) | distinct cases | shortest | candidates | trace calls | seconds | other bug rejected | passing neighbour |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let shortest = shortest_lengths(name);
    let mut pinned = vec![];
    let (mut caught, mut total) = (0, 0);
    // Each mutant named (or all), and `A+B` names several seeded together, as two bugs in
    // one implementation.
    let mut units: Vec<(String, Vec<&super::Mutant>)> = vec![];
    let mut unknown: Vec<String> = vec![];
    if only.is_empty() {
        units.extend(
            protocol
                .mutants
                .iter()
                .map(|m| (m.name.to_string(), vec![m])),
        );
    }
    for name in only {
        let ms: Vec<&super::Mutant> = name
            .split('+')
            .filter_map(|n| protocol.mutants.iter().find(|m| m.name == n))
            .collect();
        if ms.len() != name.split('+').count() {
            unknown.push(format!("unknown mutant in `{name}`"));
            continue;
        }
        units.push((name.clone(), ms));
    }
    for (label, ms) in &units {
        total += 1;
        let records = {
            // Restored last to first, so two mutants of one file restore its original.
            let mut guards: Vec<_> = ms.iter().map(|m| mutate(m)).collect();
            let records = run(&dir.join(format!("{label}.jsonl")), Some(label.as_str()));
            while let Some(g) = guards.pop() {
                drop(g);
            }
            records
        };
        let m = Mutant {
            name: label.as_str(),
        };
        let least = shortest
            .get(m.name)
            .map_or_else(String::new, |n| n.to_string());
        for r in records.iter().filter(|r| r["kind"] == "pin") {
            pinned.push(match r["error"].as_str() {
                Some(e) => format!("{}: seed {}: error: {e}", m.name, r["seed"]),
                None => format!(
                    "{}: seed {}: {} inputs, {}/{} ({})",
                    m.name,
                    r["seed"],
                    r["length"],
                    r["pin"]["dir"].as_str().unwrap_or_default(),
                    r["pin"]["hash"].as_str().unwrap_or_default(),
                    wrote(&r["pin"]),
                ),
            });
        }
        let walks: Vec<_> = records.iter().filter(|r| r["kind"] == "walk").collect();
        let failing = walks.iter().filter(|r| !r["signature"].is_null()).count();
        caught += usize::from(failing > 0);
        if failing == 0 {
            println!(
                "| {} | 0 of {} | | | | | | {least} | | | | | |",
                m.name,
                walks.len()
            );
            continue;
        }
        let shrunk: Vec<_> = records.iter().filter(|r| r["kind"] == "shrunk").collect();
        let mut variants: Vec<String> = vec![];
        for r in &shrunk {
            let v = r["variant"].as_str().unwrap_or_default().to_string();
            if !variants.contains(&v) {
                variants.push(v);
            }
        }
        for v in variants {
            let rs: Vec<_> = shrunk
                .iter()
                .filter(|r| r["variant"] == v.as_str() && r["error"].is_null())
                .collect();
            let errors = shrunk
                .iter()
                .filter(|r| r["variant"] == v.as_str() && !r["error"].is_null())
                .count();
            let f = |key: &str| median(rs.iter().filter_map(|r| r[key].as_f64()).collect());
            let s =
                |key: &str| median(rs.iter().filter_map(|r| r["stats"][key].as_f64()).collect());
            let lens: Vec<u64> = rs.iter().filter_map(|r| r["length"].as_u64()).collect();
            let other: u64 = rs
                .iter()
                .filter_map(|r| r["stats"]["other_bug"].as_u64())
                .sum();
            let pass = rs.iter().filter(|r| !r["pass"].is_null()).count();
            // Canonical repros (TSTL's measure): how many different texts the cases shrank to.
            let distinct = rs
                .iter()
                .map(|r| r["case"].to_string())
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            println!(
                "| {} | {failing} of {} | {v}{} | {} | {} | {} ({}-{}) | {distinct} | {least} | {} | {} | {:.1} | {other} | {pass} of {} |",
                m.name,
                walks.len(),
                if errors > 0 {
                    format!(" ({errors} errors)")
                } else {
                    String::new()
                },
                f("walk"),
                f("truncated"),
                f("length"),
                lens.iter().min().unwrap_or(&0),
                lens.iter().max().unwrap_or(&0),
                s("candidates"),
                s("trace_calls"),
                s("seconds"),
                rs.len(),
            );
        }
    }
    println!("\nwalks: {caught} of {total} mutants caught");
    if pin {
        println!("\npinned under {}:", dir.join("pins").display());
        for p in pinned {
            println!("- {p}");
        }
    }
    failed.extend(unknown);
    if !failed.is_empty() {
        eprintln!("\n{} failures:", failed.len());
        for f in &failed {
            eprintln!("- {f}");
        }
    }
    failed.is_empty()
}

/// What each written pin file was: created, the same, or kept.
/// A mutant's name, or several joined by `+`, in the table.
struct Mutant<'a> {
    name: &'a str,
}

fn wrote(pin: &Value) -> String {
    pin["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| f["wrote"].as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The walk settings a protocol's golden pins are found with: the seeds tried for each
/// mutant (the first failing walk is pinned), and the probing. Golden runs also shrink the
/// pinned walk once with the default variant, whose length `lengths.json` records.
fn golden_plan(name: &str) -> Plan {
    // Walks pick an action before its arguments (spock#26), which moved the first failing
    // seed of Paxos `vote-keeps-old-value` to 36 and inbox `ring-wraps-to-one` to 55.
    let (seeds, probe_every) = match name {
        "paxos" => ((1, 51), 3),
        "inbox" => ((1, 61), 1),
        // Strict probes over Multi-Paxos's 144 inputs cost about 30 s a state probed, so
        // probe only the first and last states.
        "multipaxos" => ((1, 4), 1000),
        _ => ((1, 21), 1),
    };
    Plan {
        seeds,
        probe_every,
        strict: true,
        steps: 60,
        variants: vec![],
        pin_max: 1,
        ..Plan::default()
    }
}

/// `cargo xtask pin PROTOCOL`: walks the model against the implementation as it is (no
/// mutant), and pins each bug it finds, shrunk with `best`, under the driver's `pins/`, to be
/// committed with the fix. Flags override the golden settings.
fn pin(protocol: &Protocol, name: &str, mut plan: Plan) -> bool {
    let dir = root().join("crates/drivers").join(name).join("pins");
    let scratch = root().join("target/shrink").join(name);
    std::fs::create_dir_all(&scratch).expect("create target/shrink");
    plan.pins = Some(dir);
    let records = match shrink_walks(protocol.package, &scratch.join("pin.jsonl"), &plan) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return false;
        }
    };
    let walks = records.iter().filter(|r| r["kind"] == "walk").count();
    let failing = records
        .iter()
        .filter(|r| r["kind"] == "walk" && !r["signature"].is_null())
        .count();
    println!("{failing} of {walks} walks fail");
    for r in records.iter().filter(|r| r["kind"] == "pin") {
        match r["error"].as_str() {
            Some(e) => println!("- seed {}: error: {e}", r["seed"]),
            None => println!(
                "- seed {}: {} inputs, {}/{}: {}",
                r["seed"],
                r["length"],
                r["pin"]["dir"].as_str().unwrap_or_default(),
                r["pin"]["hash"].as_str().unwrap_or_default(),
                wrote(&r["pin"]),
            ),
        }
    }
    errors(&records).is_empty()
}

/// Every file under `dir`, by path relative to it, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("read a pin");
                out.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    out
}

/// `crates/xtask/golden/shortest.json`: the ground truth, per protocol and mutant, the
/// length of the shortest failing input, found by `shortest_failing`'s breadth-first search
/// (or by hand where noted). Shrunk lengths are scored against it.
fn shortest_lengths(name: &str) -> BTreeMap<String, u64> {
    let path = root().join("crates/xtask/golden/shortest.json");
    let text = std::fs::read_to_string(&path).expect("read golden/shortest.json");
    let all: Value = serde_json::from_str(&text).expect("golden/shortest.json is JSON");
    all[name]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(m, v)| Some((m.clone(), v["length"].as_u64()?)))
        .collect()
}

/// `cargo xtask golden shortest PROTOCOL`: for a protocol whose replay tests have
/// `shortest_failing`, searches each mutant's shortest failing input and records its length in
/// `shortest.json`.
fn shortest(protocol: &Protocol, name: &str, only: &[String]) -> bool {
    if !protocol.shortest {
        eprintln!("{name} has no shortest_failing test; its ground truth is recorded by hand");
        return false;
    }
    let path = root().join("crates/xtask/golden/shortest.json");
    let mut all: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}));
    let scratch = root().join("target/golden").join(name);
    std::fs::create_dir_all(&scratch).expect("create target/golden");
    let mut ok = true;
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        let _restore = mutate(m);
        let out = scratch.join(format!("{}.shortest.jsonl", m.name));
        match run_test(protocol.package, "shortest_failing", &Plan::default(), &out) {
            Ok(records) => {
                let length = records
                    .first()
                    .map(|r| r["length"].clone())
                    .unwrap_or_default();
                println!("{}: {length}", m.name);
                all[name][m.name] = json!({"length": length, "by": "shortest_failing"});
            }
            Err(e) => {
                ok = false;
                println!("{}: error: {e}", m.name);
            }
        }
    }
    let text = serde_json::to_string_pretty(&all).expect("serialize") + "\n";
    std::fs::write(&path, text).expect("write shortest.json");
    ok
}

/// The lengths file of a protocol's golden run: per mutant, the seed, the default variant's
/// shrunk length and signature, and the pinned (`best`) length.
fn lengths_path(name: &str) -> PathBuf {
    root()
        .join("crates/xtask/golden")
        .join(name)
        .join("lengths.json")
}

/// One mutant's golden run: shrinks its first failing walk with the default variant, and
/// pins it with `best` under `pins`. Returns its `lengths.json` entry, or why there is none.
fn golden_run(
    protocol: &Protocol,
    plan: &Plan,
    pins: &Path,
    out: &Path,
) -> Result<Option<Value>, String> {
    let mut plan = plan.clone();
    plan.pins = Some(pins.to_path_buf());
    plan.variants = vec![Variant::DEFAULT];
    plan.shrink = 1;
    let records = shrink_walks(protocol.package, out, &plan)?;
    if let Some(e) = errors(&records).first() {
        return Err(e.clone());
    }
    let Some(pinned) = records.iter().find(|r| r["kind"] == "pin") else {
        return Ok(None);
    };
    let shrunk = records
        .iter()
        .find(|r| r["kind"] == "shrunk" && r["seed"] == pinned["seed"])
        .ok_or("no default shrink of the pinned walk")?;
    Ok(Some(json!({
        "seed": pinned["seed"],
        "default": {
            "variant": Variant::DEFAULT,
            "length": shrunk["length"],
            "signature": shrunk["signature"],
        },
        "best": pinned["length"],
    })))
}

/// `cargo xtask golden [write|check]`: one pinned case per mutant under
/// `crates/xtask/golden/PROTOCOL/MUTANT/`, and `crates/xtask/golden/PROTOCOL/lengths.json`,
/// a test of the shrinker.
///
/// `write` seeds each mutant, walks with [`golden_plan`], and pins the first failing walk's
/// bug, shrunk with `best`, never overwriting a file; it also shrinks that walk with the
/// default variant and records both lengths. `check` seeds each mutant that has a golden pin
/// and checks three things: the pin's case still fails with its read's signature and its
/// passing input passes (`pinned_cases_show_their_bug`); shrinking the same walk again (the
/// seed in the read) writes the same files, byte for byte; and the default variant shrinks
/// it to the recorded length and signature. A shrunk length below the ground truth in
/// `shortest.json` fails either way. Without mutants the golden pins are regression cases that
/// must pass (`golden_pins_pass`, in `cargo test`).
fn golden(protocol: &Protocol, name: &str, write: bool, only: &[String]) -> bool {
    let golden = root().join("crates/xtask/golden").join(name);
    let scratch = root().join("target/golden").join(name);
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create target/golden");
    let recorded: BTreeMap<String, Value> = std::fs::read_to_string(lengths_path(name))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut lengths = recorded.clone();
    let shortest = shortest_lengths(name);
    let mut failures = 0;
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        let dir = golden.join(m.name);
        let started = std::time::Instant::now();
        let below = |entry: &Value| -> Option<String> {
            let least = *shortest.get(m.name)?;
            [&entry["default"]["length"], &entry["best"]]
                .into_iter()
                .filter_map(Value::as_u64)
                .any(|n| n < least)
                .then(|| format!("a shrunk length is below the shortest, {least}: {entry}"))
        };
        if write {
            let _restore = mutate(m);
            let out = scratch.join(format!("{}.jsonl", m.name));
            match golden_run(protocol, &golden_plan(name), &dir, &out) {
                Ok(None) => println!("{}: no failing walk, no golden pin", m.name),
                Err(e) => {
                    failures += 1;
                    println!("{}: error: {e}", m.name);
                }
                Ok(Some(entry)) => {
                    if let Some(why) = below(&entry) {
                        failures += 1;
                        println!("{}: {why}", m.name);
                    }
                    println!(
                        "{}: seed {}, default {} inputs, best {} inputs ({:.0} s)",
                        m.name,
                        entry["seed"],
                        entry["default"]["length"],
                        entry["best"],
                        started.elapsed().as_secs_f64()
                    );
                    lengths.insert(m.name.to_string(), entry);
                }
            }
            continue;
        }
        let expected = files(&dir);
        let Some(seed) = expected
            .iter()
            .filter(|(p, _)| p.to_string_lossy().ends_with(".read.json"))
            .filter_map(|(_, b)| serde_json::from_slice::<Value>(b).ok())
            .find_map(|r| r["found"]["seed"].as_u64())
        else {
            println!("{}: no golden pin", m.name);
            continue;
        };
        let _restore = mutate(m);
        // The pin still shows the bug, and its passing input passes.
        let mut check = golden_plan(name);
        check.pins = Some(dir.clone());
        let replays = run_test(
            protocol.package,
            "pinned_cases_show_their_bug",
            &check,
            &scratch.join(format!("{}.check.jsonl", m.name)),
        );
        // Shrinking the same walk again pins the same files and the same default length.
        let again = scratch.join(m.name);
        let mut plan = golden_plan(name);
        plan.seeds = (seed, seed + 1);
        let entry = golden_run(
            protocol,
            &plan,
            &again,
            &scratch.join(format!("{}.jsonl", m.name)),
        );
        let got = files(&again);
        let mut wrong = vec![];
        if let Err(e) = &replays {
            wrong.push(format!("the pin doesn't replay as its read says:\n{e}"));
        }
        if got != expected {
            let differ: Vec<String> = expected
                .keys()
                .chain(got.keys())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|k| expected.get(*k) != got.get(*k))
                .map(|k| k.display().to_string())
                .collect();
            wrong.push(format!(
                "shrinking again pins other files: {} (new ones in {})",
                differ.join(", "),
                again.display()
            ));
        }
        match (&entry, recorded.get(m.name)) {
            (Err(e), _) => wrong.push(format!("shrinking again failed: {e}")),
            (Ok(None), _) => wrong.push("the golden seed no longer fails".into()),
            (Ok(Some(e)), Some(r)) if e != r => wrong.push(format!(
                "lengths.json records {r}, shrinking again gives {e}"
            )),
            (Ok(Some(_)), None) => wrong.push("lengths.json has no entry".into()),
            (Ok(Some(e)), _) => {
                if let Some(why) = below(e) {
                    wrong.push(why);
                }
            }
        }
        failures += usize::from(!wrong.is_empty());
        println!(
            "{}: {} ({:.0} s){}",
            m.name,
            if wrong.is_empty() { "ok" } else { "FAIL" },
            started.elapsed().as_secs_f64(),
            wrong.iter().map(|w| format!("; {w}")).collect::<String>()
        );
    }
    if write {
        let text = serde_json::to_string_pretty(&lengths).expect("lengths serialize");
        std::fs::write(lengths_path(name), text + "\n").expect("write lengths.json");
    }
    failures == 0
}

#[cfg(test)]
mod tests {
    use super::{Plan, Variant, parse};

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn flags_set_the_plan() {
        let a = parse(
            &args(&[
                "--seeds",
                "3..9",
                "--variant",
                "jump,best",
                "--no-strict",
                "--pin",
                "ring",
                "bad-rem",
            ]),
            Plan::default(),
        )
        .unwrap();
        assert_eq!(a.plan.seeds, (3, 9));
        assert_eq!(a.plan.variants, vec![Variant::Jump, Variant::Best]);
        assert!(!a.plan.strict && a.pin);
        assert_eq!(a.words, vec!["ring", "bad-rem"]);
        let d = parse(&args(&["inbox"]), Plan::default()).unwrap();
        assert_eq!(d.plan.variants, vec![Variant::Delete]);
    }

    #[test]
    fn unknown_flags_and_values_are_errors() {
        for bad in [
            &["--variant", "ddmin"][..],
            &["--seeds", "9..3"],
            &["--seeds", "1-4"],
            &["--steps", "many"],
            &["--steps"],
            &["--jump-goals", "rest"],
        ] {
            assert!(parse(&args(bad), Plan::default()).is_err(), "{bad:?}");
        }
    }
}
