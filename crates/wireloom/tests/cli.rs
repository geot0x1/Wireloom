//! Command-line behaviour: exit codes, default paths, and the layout round-trip through files.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn wireloom() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_wireloom"));
    c.current_dir(repo());
    c.env_remove("WIRELOOM_LIB");
    c
}

const FIXTURE: &str = "crates/wireloom/tests/fixtures/harness.wl";

/// An empty directory holding everything the fixture refers to.
fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wireloom-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("assets")).unwrap();
    let fixtures = repo().join("crates/wireloom/tests/fixtures");
    for file in ["parts.wlib", "assets/logo.svg"] {
        std::fs::copy(fixtures.join(file), d.join(file)).unwrap();
    }
    d
}

#[test]
fn check_accepts_the_fixture() {
    let out = wireloom().args(["check", FIXTURE]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("ok: 7 nodes"));
}

#[test]
fn errors_exit_nonzero_and_write_nothing() {
    let dir = temp_dir("err");
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    std::fs::write(
        dir.join("bad.wl"),
        src.replace("X1.B4 -- X2.3", "X1.B6 -- X2.3"),
    )
    .unwrap();
    let out = wireloom()
        .arg("build")
        .arg(dir.join("bad.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr.contains("E0103") && stderr.contains("did you mean `B5`?"),
        "{stderr}"
    );
    assert!(!dir.join("bad.html").exists());
}

#[test]
fn build_picks_up_sidecar_layout_and_reports_merge() {
    let dir = temp_dir("build");
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    std::fs::write(dir.join("p.wl"), &src).unwrap();

    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = std::fs::read_to_string(dir.join("p.html")).unwrap();
    assert!(
        html.contains("Αντλιοστάσιο Π-3"),
        "Greek text survives into the HTML"
    );
    assert!(html.contains("\"file\":\"p.layout.json\""));
    assert!(html.contains("REAR VIEW"));

    // A sidecar with a stale entry, a moved node and one extra wire in the script.
    std::fs::write(
        dir.join("p.layout.json"),
        r#"{ "schema": 1, "nodes": { "X1": { "x": 100, "y": 300 }, "OLD": { "x": 0, "y": 0 } } }"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("p.wl"),
        format!("{src}\nwire X1.A3 -- X2.5 [color=GY]\n"),
    )
    .unwrap();
    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("merged") && stderr.contains("1 stale entry ignored (OLD)"),
        "{stderr}"
    );
    let html = std::fs::read_to_string(dir.join("p.html")).unwrap();
    assert!(html.contains(r#"data-id="X1" transform="translate(100,300)""#));
}

#[test]
fn invalid_layout_file_is_reported() {
    let dir = temp_dir("badlayout");
    std::fs::copy(repo().join(FIXTURE), dir.join("p.wl")).unwrap();
    std::fs::write(dir.join("p.layout.json"), r#"{ "schema": 9 }"#).unwrap();
    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("schema 9"));
}

/// The fixture with F1 given a script position, next to a layout a person saved for it.
fn layout_fixture(name: &str, layout: &str) -> PathBuf {
    let dir = temp_dir(name);
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    let placed = "part F1: fuse [label=\"5A T\"] at 100,100";
    let src = src.replace("part F1: fuse         [label=\"5A T\"]", placed);
    assert!(src.contains(placed));
    std::fs::write(dir.join("p.wl"), src).unwrap();
    std::fs::write(dir.join("p.layout.json"), layout).unwrap();
    dir
}

const MOVED_AND_STALE: &str = r#"{ "schema": 1,
  "nodes": { "F1": { "x": 300, "y": 120 } },
  "wires": { "X1.B9--X2.3": { "ends": ["X1.B9", "X2.3"], "bends": [[300, 120], [300, 180]] } } }"#;

#[test]
fn check_reads_the_saved_layout() {
    let dir = layout_fixture("check-layout", MOVED_AND_STALE);
    let out = wireloom()
        .arg("check")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("N0301") && stderr.contains("`F1` is at 300,120 in the saved layout"),
        "{stderr}"
    );
    assert!(
        stderr.contains("W0302") && stderr.contains("hand-drawn route for `X1.B9--X2.3`"),
        "{stderr}"
    );
    assert!(stderr.contains("1 warning(s)"), "{stderr}");
}

#[test]
fn build_lists_layout_loss_but_only_counts_overrides() {
    let dir = layout_fixture("build-layout", MOVED_AND_STALE);
    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("W0302"), "{stderr}");
    assert!(!stderr.contains("N0301"), "{stderr}");
    assert!(stderr.contains("overrides 1 position(s)"), "{stderr}");
}

#[test]
fn deny_layout_loss_fails_and_writes_nothing() {
    let dir = layout_fixture("deny-layout", MOVED_AND_STALE);
    for cmd in ["check", "build"] {
        let out = wireloom()
            .arg(cmd)
            .arg(dir.join("p.wl"))
            .arg("--deny-layout-loss")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{cmd}: {stderr}");
        assert!(stderr.contains("error[W0302]"), "{cmd}: {stderr}");
    }
    assert!(!dir.join("p.html").exists());

    // Nothing lost: the flag changes nothing.
    std::fs::write(
        dir.join("p.layout.json"),
        r#"{ "schema": 1, "nodes": { "F1": { "x": 300, "y": 120 } } }"#,
    )
    .unwrap();
    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .arg("--deny-layout-loss")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("p.html").exists());
}

/// The sheet in docs/authoring.md is copied by whoever reads it, so it has to stay clean.
#[test]
fn the_authoring_guide_example_checks_without_warnings() {
    let guide = std::fs::read_to_string(repo().join("docs/authoring.md")).unwrap();
    let example = guide
        .replace('\r', "")
        .split("```wl\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .unwrap()
        .to_string();
    let dir = temp_dir("authoring");
    let script = dir.join("example.wl");
    std::fs::write(&script, example).unwrap();
    let out = wireloom().arg("check").arg(&script).output().unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(!log.contains("warning"), "{log}");
}

#[test]
fn parts_lists_imported_partdefs_with_pins() {
    let out = wireloom().args(["parts", FIXTURE]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "partdef fuse 60x24: 1 0,12 left | 2 60,12 right",
            "partdef sensor_3wire 90x60: V+ 0,12 left | OUT 0,28 left | 0V 0,44 left",
            "connector X1: A1..A5, B1..B5 [grid 2x5]",
            "connector X2: 1..6 [grid 2x3]",
        ]
    );
}

#[test]
fn parts_lists_modules_and_still_works_with_errors_in_the_script() {
    let dir = temp_dir("parts");
    std::fs::write(
        dir.join("lib.wlib"),
        "partdef dot { size 8 x 8  pin c at 4,4 exit left }\n\
         connector plug { grid 1x4  pins P1..P3, GND }\n\
         module pair {\n  part A: dot at 0,0\n  part B: dot at 40,0\n  port L = A.c\n  port R = B.c\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("p.wl"), "import \"lib.wlib\"\npart X: nothing\n").unwrap();
    let out = wireloom()
        .arg("parts")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "partdef dot 8x8: c 4,4 left",
            "module pair: L, R",
            "connector plug: P1..P3, GND [grid 1x4]",
        ]
    );
    assert!(stderr.contains("1 error(s)"), "{stderr}");
}

#[test]
fn check_boxes_lists_positions_routes_and_labels() {
    let dir = layout_fixture("boxes", MOVED_AND_STALE);
    let out = wireloom()
        .args(["check", "--boxes"])
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "sheet 1587x1123");
    assert!(
        lines.contains(&"F1 part fuse 300,120 60x24 (saved)"),
        "{stdout}"
    );
    assert!(
        lines.contains(&"  label \"5A T\" 300,150 22.7x10"),
        "{stdout}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("wire X1.A1 -- F1.1: 212,212 ")),
        "{stdout}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("wire GND/X2.2 X2.2 -- GND#1.J net: ")),
        "{stdout}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("N1 note warning \"")),
        "{stdout}"
    );

    // Without the flag, nothing goes to stdout.
    let plain = wireloom()
        .arg("check")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    assert!(plain.stdout.is_empty());
}

#[test]
fn parts_lists_connector_grid_fill_and_cell_and_boxes_lists_pads() {
    let dir = temp_dir("pads");
    std::fs::write(
        dir.join("lib.wlib"),
        "connector hdr { style pads grid 2x2 pins 1..4 fill columns }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("p.wl"),
        "import \"lib.wlib\"\nconnector J1 { style pads grid 2x2 pins 1..4 fill columns } at 40,40\n",
    )
    .unwrap();
    let out = wireloom()
        .arg("parts")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let want = "[grid 2x2, fill columns, style pads, cell 32x32]";
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            format!("connector hdr: 1..4 {want}"),
            format!("connector J1: 1..4 {want}"),
        ]
    );
    let out = wireloom()
        .args(["check", "--boxes"])
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    // Column-first: pins 1 and 2 are stacked in the left column, 3 and 4 in the right one.
    for line in [
        "  pin 1 56,40",
        "  pin 2 56,104",
        "  pin 3 88,40",
        "  pin 4 88,104",
    ] {
        assert!(stdout.lines().any(|l| l == line), "{line}\n{stdout}");
    }
}

const PADS: &str = "crates/wireloom/tests/fixtures/pads_header.wl";

/// stderr of `check` on the pads fixture, with `edit` applied to the script.
fn check_pads(name: &str, edit: impl Fn(&str) -> String, extra: &[&str]) -> (bool, String, String) {
    let dir = temp_dir(name);
    let src = std::fs::read_to_string(repo().join(PADS)).unwrap();
    std::fs::write(dir.join("pads.wl"), edit(&src)).unwrap();
    let out = wireloom()
        .arg("check")
        .arg(dir.join("pads.wl"))
        .args(extra)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn wide_pad_labels_go_outside_and_do_not_overlap() {
    let (ok, stdout, stderr) = check_pads("padsauto", str::to_owned, &["--boxes"]);
    assert!(ok, "{stderr}");
    assert!(!stderr.contains("W04"), "{stderr}");
    // Turned labels: 10 px wide, as long as their text, beyond the end rows.
    let line = stdout
        .lines()
        .find(|l| l.contains("pad label \"GPIO14\""))
        .unwrap_or_else(|| panic!("{stdout}"));
    assert!(line.contains(" 10x"), "{line}");
    assert!(stdout.contains("pad label \"GPIO22\""), "{stdout}");
}

#[test]
fn pad_labels_beside_overlap_and_are_reported() {
    let (_, _, stderr) = check_pads(
        "padsbeside",
        |s| s.replace("style pads", "style pads\n  labels beside"),
        &[],
    );
    assert!(
        stderr.contains("W0401") && stderr.contains("the label of pad `J8."),
        "{stderr}"
    );
}

#[test]
fn unlabelled_pads_have_no_label_boxes_and_a_bad_side_is_an_error() {
    // Without labels there is nothing to place.
    let (ok, stdout, stderr) = check_pads(
        "padsshort",
        |s| {
            let mut out = String::new();
            for l in s.lines() {
                if l.trim_start().starts_with("label ") || l.starts_with("        ") {
                    continue;
                }
                out.push_str(l);
                out.push('\n');
            }
            out
        },
        &["--boxes"],
    );
    assert!(ok, "{stderr}");
    assert!(!stdout.contains("pad label"), "{stdout}");
    let (ok, _, stderr) = check_pads(
        "padsbad",
        |s| s.replace("style pads", "style pads\n  labels sideways"),
        &[],
    );
    assert!(!ok && stderr.contains("E0113"), "{stderr}");
}

const LABEL_WIRE: &str =
    "wire X1.A1 -- F1.1   [color=RD, gauge=1.0, label=\"Τροφοδοσία / Supply\"]";

/// The fixture with a `label_at` on one wire, next to a layout that moved that wire's label.
fn label_fixture(name: &str, layout: &str) -> PathBuf {
    let dir = temp_dir(name);
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    assert!(src.contains(LABEL_WIRE));
    let src = src.replace(
        LABEL_WIRE,
        "wire X1.A1 -- F1.1   [color=RD, gauge=1.0, label=\"Τροφοδοσία / Supply\", label_at=\"0.7\"]",
    );
    std::fs::write(dir.join("p.wl"), src).unwrap();
    std::fs::write(dir.join("p.layout.json"), layout).unwrap();
    dir
}

#[test]
fn a_saved_label_position_overrides_label_at_with_a_note() {
    let dir = label_fixture(
        "label-pos",
        r#"{ "schema": 1, "label_pos": { "F1.1--X1.A1": [ { "at": 0.3, "flip": true } ] } }"#,
    );
    let out = wireloom()
        .arg("check")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("N0301") && stderr.contains("label 1 of wire `F1.1--X1.A1` is at 0.3"),
        "{stderr}"
    );
    assert!(!stderr.contains("W0302"), "{stderr}");

    let out = wireloom()
        .arg("build")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = std::fs::read_to_string(dir.join("p.html")).unwrap();
    assert!(html.contains(r#""labels":[{"at":0.3,"flip":true}]"#));
}

#[test]
fn a_saved_label_position_for_a_missing_wire_warns_and_can_be_denied() {
    let dir = label_fixture(
        "label-gone",
        r#"{ "schema": 1, "label_pos": { "X1.A1--GONE.1": [ { "at": 0.3 } ] } }"#,
    );
    let out = wireloom()
        .arg("check")
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("W0302") && stderr.contains("label position for `X1.A1--GONE.1`"),
        "{stderr}"
    );
    let out = wireloom()
        .args(["check", "--deny-layout-loss"])
        .arg(dir.join("p.wl"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
}

/// Background, banner title, tags, pairs, bus, legend, dots and hops, checked and drawn.
#[test]
fn the_styles_fixture_uses_every_explainer_feature() {
    let styles = "crates/wireloom/tests/fixtures/styles.wl";
    let out = wireloom()
        .args(["check", "--boxes", styles])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(!log.contains("warning"), "{log}");
    let boxes = String::from_utf8_lossy(&out.stdout);
    for line in [
        "title banner 0,0 1100x56",
        "T1 note tag \"Live\" 560,540 48x22",
        "bus L1 rail 120,388 -- 320,388: 3 pins",
    ] {
        assert!(boxes.lines().any(|l| l == line), "{line}\n{boxes}");
    }
    assert!(boxes.lines().any(|l| l.starts_with("LG note legend ")));
    assert!(boxes.contains("label \"Inverter\" "), "{boxes}");

    let dir = temp_dir("styles");
    let script = dir.join("styles.wl");
    std::fs::copy(repo().join(styles), &script).unwrap();
    let out = wireloom().arg("build").arg(&script).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = std::fs::read_to_string(dir.join("styles.html")).unwrap();
    for needle in [
        r#"class="sheet" style="fill:#d9f1ff""#,
        r#"class="title-banner""#,
        r#"class="p-pill""#,
        r#"class="bus" data-idx="0""#,
        r#"class="wire pair-follow""#,
        r#"id="wl-dot-0""#,
        r#"id="wl-head-"#,
        "A4 4 0 0 1",
        r#"class="lg-line""#,
        r#""hop":true"#,
        r#""follow":0"#,
    ] {
        assert!(html.contains(needle), "missing {needle}");
    }
}

#[test]
fn expand_prints_the_script_and_brief_is_one_line_per_problem() {
    let dir = temp_dir("expand");
    std::fs::write(
        dir.join("e.wl"),
        "let N = 2\nrepeat i in 1..N {\nwire A.$i -- B.${i + 1}\n}\n",
    )
    .unwrap();
    let out = wireloom().arg("expand").arg(dir.join("e.wl")).output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "\nwire A.1 -- B.2\nwire A.2 -- B.3\n"
    );

    std::fs::write(dir.join("bad.wl"), "part B$q: bulb\n").unwrap();
    let out = wireloom()
        .args(["--brief", "check"])
        .arg(dir.join("bad.wl"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    let first = err.lines().next().unwrap();
    assert!(first.contains("bad.wl:1:1: error[E0010] `q` is not defined"), "{err}");
    assert!(!err.contains('╭'), "{err}");
}

#[test]
fn layout_status_reports_and_writes_nothing() {
    let dir = temp_dir("status");
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    std::fs::write(dir.join("s.wl"), src).unwrap();
    let layout = dir.join("s.layout.json");
    std::fs::write(&layout, r#"{"schema":1,"nodes":{"GONE":{"x":8,"y":8}}}"#).unwrap();
    let before = std::fs::read(&layout).unwrap();
    let out = wireloom()
        .args(["layout", "status"])
        .arg(dir.join("s.wl"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("orphaned (1)") && text.contains("GONE"),
        "{text}"
    );
    assert!(text.contains("unplaced"), "{text}");
    assert_eq!(std::fs::read(&layout).unwrap(), before);
}

#[test]
fn export_is_deterministic_csv_and_json() {
    let run = |fmt: &str| {
        let out = wireloom()
            .args(["export", FIXTURE, "--format", fmt])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let csv = run("csv");
    assert_eq!(csv, run("csv"));
    assert!(csv.starts_with("from,to,colour,gauge,label\n"));
    assert!(csv.contains("F1.1,X1.A1,RD,1mm2,"), "{csv}");
    let json: serde_json::Value = serde_json::from_str(&run("json")).unwrap();
    assert_eq!(json.as_array().unwrap().len(), csv.lines().count() - 1);
}

#[test]
fn diff_reports_netlist_changes_and_exit_code() {
    let dir = temp_dir("diff");
    let src = std::fs::read_to_string(repo().join(FIXTURE)).unwrap();
    std::fs::write(dir.join("a.wl"), &src).unwrap();
    // Same connections, different layout: no difference.
    std::fs::write(dir.join("same.wl"), format!("{src}\n// moved\n")).unwrap();
    let diff = |b: &str| {
        wireloom()
            .arg("diff")
            .arg(dir.join("a.wl"))
            .arg(dir.join(b))
            .output()
            .unwrap()
    };
    assert!(diff("same.wl").status.success());
    std::fs::write(
        dir.join("b.wl"),
        src.replace(
            "X1.A1 -- F1.1   [color=RD, gauge=1.0",
            "X1.A1 -- F1.1   [color=OG, gauge=1.0",
        )
        .replace("X2.3  -- B1.OUT", "X2.3  -- B1.0V"),
    )
    .unwrap();
    let out = diff("b.wl");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("rewired:")
            && stdout.contains("changed:")
            && stdout.contains("colour RD -> OG"),
        "{stdout}"
    );
}

#[test]
fn export_and_diff_include_bus_connections() {
    let dir = temp_dir("bus");
    let write = |name: &str, bus: &str| {
        let parts = "partdef m { size 40x40 pin IN at 20,0 exit up }\n\
                     part M1: m at 80,200\npart M2: m at 180,200\npart M3: m at 280,200\n";
        std::fs::write(dir.join(name), format!("{parts}{bus}\n")).unwrap();
    };
    write("a.wl", "bus L1 [color=RD] { M1.IN, M2.IN }");
    write("order.wl", "bus L1 [color=RD] { M2.IN, M1.IN }");
    write("moved.wl", "bus L1 [color=RD] { M1.IN, M3.IN }");
    write("colour.wl", "bus L1 [color=BU] { M1.IN, M2.IN }");

    let out = wireloom()
        .arg("export")
        .arg(dir.join("a.wl"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        "from,to,colour,gauge,label\nM1.IN,net:L1,RD,,L1\nM2.IN,net:L1,RD,,L1\n"
    );

    let diff = |b: &str| {
        let out = wireloom()
            .arg("diff")
            .arg(dir.join("a.wl"))
            .arg(dir.join(b))
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    assert_eq!(diff("order.wl").0, Some(0));
    let (code, text) = diff("moved.wl");
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("rewired: M2.IN -- net:L1") && text.contains("-> M3.IN -- net:L1"),
        "{text}"
    );
    let (code, text) = diff("colour.wl");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("colour RD -> BU"), "{text}");
}
