//! Reusable modules from library files: naming, ports, placement and merge.

use std::path::Path;

use wl_core::loader::MemLoader;
use wl_core::{Compilation, CompileOptions, compile};
use wl_layout::{Pos, resolve, to_layout_file};

const LIB: &str = r#"
partdef tag { size 20 x 10 pin r at 20,4 exit right }
partdef sensor { size 40 x 40 pin S at 0,4 exit left pin P at 0,24 exit left }
module belt {
  part S: sensor at 100,0
  part V: tag at 0,20
  wire feed: V.r -- S.P via 60,24, 60,24
  port SIG = S.S
}
"#;

const DIAGRAM: &str = r#"
import "lib/sensors.wlib"
connector X { pins 1..2 }
use A: belt at 300,100
use B: belt
wire X.1 -- A.SIG
wire X.2 -- B.SIG
"#;

fn build(main: &str, files: &[(&str, &str)]) -> Compilation {
    let mut loader = MemLoader::new().with("main.wl", main);
    for (path, text) in files {
        loader = loader.with(path, *text);
    }
    compile(Path::new("main.wl"), &loader, &CompileOptions::default())
}

fn codes(c: &Compilation) -> Vec<&str> {
    c.diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn each_use_is_an_independent_copy_wired_through_ports() {
    let c = build(DIAGRAM, &[("lib/sensors.wlib", LIB)]);
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    for id in ["X", "A/S", "A/V", "B/S", "B/V"] {
        assert!(d.find_node(id).is_some(), "missing {id}");
    }
    let ids: Vec<&str> = d.wires.iter().map(|w| w.id.as_str()).collect();
    assert!(
        ids.contains(&"A/feed") && ids.contains(&"B/feed"),
        "{ids:?}"
    );
    assert!(ids.contains(&"A/S.S--X.1"), "{ids:?}");
}

#[test]
fn pieces_keep_their_arrangement_wherever_the_module_goes() {
    let c = build(DIAGRAM, &[("lib/sensors.wlib", LIB)]);
    let d = c.diagram.unwrap();
    let at = |state: &wl_layout::LayoutState, id: &str| {
        let p = state.node_pos(d.find_node(id).unwrap());
        (p.x, p.y)
    };
    let (state, _) = resolve(&d, None);
    assert_eq!(at(&state, "A/S"), (400.0, 100.0));
    assert_eq!(at(&state, "A/V"), (300.0, 120.0));
    // `use B` has no `at`, yet its pieces stay 100 left and 20 up of each other.
    let (bs, bv) = (at(&state, "B/S"), at(&state, "B/V"));
    assert_eq!((bs.0 - bv.0, bv.1 - bs.1), (100.0, 20.0));

    // A saved piece carries the rest of its instance, including pieces the file does not list.
    let mut file = to_layout_file(&d, &state);
    file.nodes.retain(|id, _| id.as_str() != "A/V");
    file.wires.clear();
    file.nodes
        .insert(wl_core::ir::ElemId::new("A/S"), Pos { x: 600.0, y: 300.0 });
    let (moved, _) = resolve(&d, Some(&file));
    assert_eq!(at(&moved, "A/V"), (500.0, 320.0));
    let feed = d.wires.iter().position(|w| w.id.as_str() == "A/feed");
    let bends = moved.wires[feed.unwrap()].manual.clone().unwrap();
    assert_eq!(bends[0].x, 560.0, "`via` moves with the module");
}

#[test]
fn aliases_keep_equal_names_apart() {
    let other = "partdef sensor { size 10 x 10 pin S at 0,4 exit left }";
    let files = [("lib/sensors.wlib", LIB), ("other.wlib", other)];
    let clash = build(
        "import \"lib/sensors.wlib\"\nimport \"other.wlib\"\n",
        &files,
    );
    assert_eq!(codes(&clash), ["E0101"]);

    let ok = build(
        "import \"lib/sensors.wlib\" as bk\nimport \"other.wlib\"\n\
         use A: bk.belt\npart O: sensor\npart T: bk.sensor\nwire A.SIG -- O.S\n",
        &files,
    );
    assert!(!ok.has_errors(), "{:#?}", ok.diagnostics);
}

#[test]
fn reports_module_mistakes() {
    let files = [("lib/sensors.wlib", LIB)];
    let import = "import \"lib/sensors.wlib\"\n";
    let unknown = build(&format!("{import}use A: blet\n"), &files);
    assert_eq!(codes(&unknown), ["E0114"]);
    let recursive = build("module m { use I: m }\nuse A: m\n", &[]);
    assert_eq!(codes(&recursive), ["E0115"]);
    // Only ports are visible from outside.
    let hidden = build(&format!("{import}use A: belt\nwire A.S -- A.SIG\n"), &files);
    assert_eq!(codes(&hidden), ["E0103"]);
}

#[test]
fn a_library_is_checked_on_its_own() {
    let broken = "module m { part P: nothing }";
    let loader = MemLoader::new().with("bad.wlib", broken);
    let c = compile(Path::new("bad.wlib"), &loader, &CompileOptions::default());
    assert_eq!(codes(&c), ["E0104"]);
}

#[test]
fn a_library_connector_is_used_directly() {
    let lib = "connector bk_6pin { grid 2x3 pins 1..6 }";
    let main = "import \"c.wlib\"\nuse X1: bk_6pin at 40,50\nuse X2: bk_6pin\nwire X1.3 -- X2.3\n";
    let c = build(main, &[("c.wlib", lib)]);
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let (state, _) = resolve(&d, None);
    let p = state.node_pos(d.find_node("X1").unwrap());
    assert_eq!((p.x, p.y), (40.0, 50.0));
    assert!(d.find_node("X2").is_some() && d.groups.is_empty());
}
