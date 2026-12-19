//! Every diagnostic code has a fixture and a `wireloom explain` entry, and `check --json` reports it.
//!
//! Fixtures are `tests/fixtures/diag/<CODE>.wl`. A code that needs a saved layout also has
//! `<CODE>.saved.json`, passed with `--layout`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn wireloom(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_wireloom"))
        .current_dir(repo())
        .env_remove("WIRELOOM_LIB")
        .args(args)
        .output()
        .unwrap()
}

fn is_code(s: &str) -> bool {
    s.len() == 5
        && matches!(s.as_bytes()[0], b'E' | b'W' | b'N')
        && s[1..].bytes().all(|b| b.is_ascii_digit())
}

/// Codes listed by `wireloom explain all`.
fn explained() -> BTreeSet<String> {
    let out = wireloom(&["explain", "all"]);
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// Codes written as string literals anywhere in the compiler sources.
fn codes_in_sources() -> BTreeSet<String> {
    fn walk(dir: &Path, out: &mut BTreeSet<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                for piece in text.split('"') {
                    if is_code(piece) {
                        out.insert(piece.to_string());
                    }
                }
            }
        }
    }
    let mut out = BTreeSet::new();
    for krate in std::fs::read_dir(repo().join("crates")).unwrap() {
        let src = krate.unwrap().path().join("src");
        if src.is_dir() {
            walk(&src, &mut out);
        }
    }
    out
}

#[test]
fn every_code_in_the_compiler_has_an_explain_entry() {
    let explained = explained();
    let missing: Vec<_> = codes_in_sources().difference(&explained).cloned().collect();
    assert!(
        missing.is_empty(),
        "add these to crates/wireloom/src/explain.rs: {missing:?}"
    );
    let stale: Vec<_> = explained.difference(&codes_in_sources()).cloned().collect();
    assert!(stale.is_empty(), "explained but never emitted: {stale:?}");
}

#[test]
fn every_code_has_a_fixture_that_triggers_it() {
    for code in explained() {
        let dir = repo().join("crates/wireloom/tests/fixtures/diag");
        let script = dir.join(format!("{code}.wl"));
        assert!(script.is_file(), "missing fixture {}", script.display());
        let mut args = vec![
            "check".to_string(),
            "--json".into(),
            script.display().to_string(),
        ];
        let saved = dir.join(format!("{code}.saved.json"));
        if saved.is_file() {
            args.push("--layout".into());
            args.push(saved.display().to_string());
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = wireloom(&args);
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{code}: stdout is not JSON ({e})"));
        let found = doc["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == code.as_str());
        assert!(found, "{code}: fixture does not trigger it: {doc}");
        let severity = match &code[..1] {
            "E" => "error",
            "W" => "warning",
            _ => "note",
        };
        assert!(
            doc["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == code.as_str() && d["severity"] == severity)
        );
        assert_eq!(
            out.status.success(),
            doc["ok"] == true,
            "{code}: exit code vs ok"
        );
    }
}

#[test]
fn explain_prints_long_form_help() {
    for code in explained() {
        let out = wireloom(&["explain", &code.to_lowercase()]);
        assert!(out.status.success(), "{code}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with(&code) && text.len() > 80, "{code}: {text}");
    }
    assert!(!wireloom(&["explain", "E9999"]).status.success());
}

#[test]
fn json_carries_span_and_suggested_fix() {
    let out = wireloom(&[
        "check",
        "--json",
        "crates/wireloom/tests/fixtures/diag/E0103.wl",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty(), "json mode prints nothing on stderr");
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["counts"]["errors"], 1);
    let d = &doc["diagnostics"][0];
    assert_eq!(d["code"], "E0103");
    assert_eq!(d["span"]["line"], 9);
    assert!(d["span"]["start"].as_u64() < d["span"]["end"].as_u64());
    assert_eq!(d["explain"], "wireloom explain E0103");
    // `F2.3` is not a pin; the closest is a real one.
    let with = d["suggestion"].as_str().expect("suggestion");
    assert_eq!(d["fix"]["with"], with);
    assert_eq!(d["fix"]["replace"]["line"], 9);
}
