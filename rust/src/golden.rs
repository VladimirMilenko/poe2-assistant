//! Golden check for the engine bridge: record every call and its answer, then replay them and compare the numbers.
//!   POE2_RECORD=calls.jsonl poe2-helper --selftest …     record
//!   poe2-helper --replay calls.jsonl [--tol 1e-6] [--rounds 2]    replay in order, report differences and timings;
//!                                                                 more rounds in one process also show leftover state
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;

pub fn record(f: &str, args: &Value, result: &Value) {
    let Ok(p) = std::env::var("POE2_RECORD") else { return };
    if let Ok(mut o) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(o, "{}", serde_json::json!({ "fn": f, "args": args, "result": result }));
    }
}

/// Lua tables are walked in no fixed order, so lists of objects are compared by a stable identity where they have one.
fn canon(v: &Value) -> Value {
    match v {
        Value::Array(a) => {
            let mut b: Vec<Value> = a.iter().map(canon).collect();
            // charms and flasks have no id, only a name
            let id = |v: &Value| v.get("id").or(v.get("var")).or(v.get("req").and(v.get("name"))).map(|x| x.to_string());
            if !b.is_empty() && b.iter().all(|x| id(x).is_some()) {
                b.sort_by_key(|x| id(x));
            } else if !b.is_empty() && b.iter().all(|x| x.is_number()) {
                b.sort_by(|x, y| x.as_f64().partial_cmp(&y.as_f64()).unwrap());
            }
            Value::Array(b)
        }
        Value::Object(o) => {
            let mut o = o.clone();
            // up to four of a mod's sources, which used to be whichever came first
            if o.contains_key("var") {
                o.remove("sources");
            }
            // tree links: the same link may be written from either end (the arc's side flips with it)
            if let (Some(Value::Array(e)), Some(Value::Array(arc))) = (o.get("edges").cloned(), o.get("eo").cloned()) {
                let mut links: Vec<(i64, i64, i64)> = e
                    .iter()
                    .zip(&arc)
                    .map(|(l, a)| {
                        let n = |v: &Value| v.as_f64().unwrap_or(0.0) as i64;
                        let (p, q, a) = (n(&l[0]), n(&l[1]), n(a));
                        if p < q { (p, q, a) } else { (q, p, -a) }
                    })
                    .collect();
                links.sort();
                o.remove("eo");
                o.insert("edges".into(), Value::Array(links.iter().map(|l| Value::String(format!("{l:?}"))).collect()));
            }
            Value::Object(o.iter().map(|(k, v)| (k.clone(), canon(v))).collect())
        }
        v => v.clone(),
    }
}
fn diff(path: &str, a: &Value, b: &Value, tol: f64, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
            if (x - y).abs() > tol * x.abs().max(y.abs()).max(1.0) {
                out.push(format!("{path}: {x} → {y}"));
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                diff(&format!("{path}.{k}"), x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), tol, out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(&format!("{path}[{i}]"), p, q, tol, out);
            }
        }
        // Lua's empty table is both [] and {}
        (Value::Object(x), Value::Array(y)) if x.is_empty() && y.is_empty() => {}
        (Value::Array(x), Value::Object(y)) if x.is_empty() && y.is_empty() => {}
        _ if a == b => {}
        _ => {
            let s = |v: &Value| v.to_string().chars().take(80).collect::<String>();
            out.push(format!("{path}: {} → {}", s(a), s(b)))
        }
    }
}

pub fn replay() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let val = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1).cloned());
    let Some(file) = val("--replay") else { return 2 };
    let tol: f64 = val("--tol").and_then(|t| t.parse().ok()).unwrap_or(1e-6);
    let Ok(text) = std::fs::read_to_string(&file) else {
        println!("can't read {file}");
        return 2;
    };
    let pob = crate::pob::PobEngine::new();
    if let Err(e) = pob.start() {
        println!("engine: {e:#}");
        return 2;
    }
    println!("engine booted in {:?} ms", pob.boot_ms.lock().unwrap());
    let rounds: usize = val("--rounds").and_then(|t| t.parse().ok()).unwrap_or(1);
    let calls: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let mut all_bad = 0;
    for round in 0..rounds {
        if rounds > 1 {
            println!("── round {}", round + 1);
        }
        all_bad += pass(&pob, &calls, tol);
    }
    i32::from(all_bad > 0)
}

fn pass(pob: &crate::pob::PobEngine, calls: &[Value], tol: f64) -> usize {
    let mut times: BTreeMap<String, (usize, f64, usize)> = BTreeMap::new();
    let (mut bad, mut total) = (0, 0.0);
    for (i, v) in calls.iter().enumerate() {
        let f = v["fn"].as_str().unwrap_or("");
        let t = std::time::Instant::now();
        let r = pob.call_value(f, v["args"].clone());
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        total += ms;
        let mut d = vec![];
        match r {
            Ok(r) => diff("", &canon(&v["result"]), &canon(&r), tol, &mut d),
            Err(e) => d.push(format!("error: {e:#}")),
        }
        let e = times.entry(f.to_string()).or_default();
        e.0 += 1;
        e.1 += ms;
        e.2 += d.len();
        if !d.is_empty() {
            bad += 1;
            println!("#{i} {f}: {} differences", d.len());
            for x in d.iter().take(6) {
                println!("    {x}");
            }
        }
    }
    println!("{:<18} {:>5} {:>10} {:>6}", "call", "n", "ms", "diffs");
    for (k, (n, ms, d)) in &times {
        println!("{k:<18} {n:>5} {ms:>10.1} {d:>6}");
    }
    println!("total {total:.0} ms, {bad} calls differ");
    bad
}
