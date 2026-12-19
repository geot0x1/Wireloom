//! Lowering and electrical-rule-check tests, run entirely in memory.

use std::path::Path;

use wl_core::ir::{ConnectorView, NodeKind, WireOrigin};
use wl_core::loader::MemLoader;
use wl_core::{Compilation, CompileOptions, compile};

const LIB: &str = r#"
partdef sensor_3wire {
  svg  "sensor.svg"
  size 90 x 60
  pin V+  at 0,12 exit left
  pin OUT at 0,28 exit left
  pin 0V  at 0,44 exit left
}
partdef fuse {
  size 60 x 24
  pin 1 at 0,12  exit left
  pin 2 at 60,12 exit right
}
"#;

const HEADER: &str = r#"
import "parts.wl"
connector X1 "ECU" {
  grid 2x5
  pins A1..A5, B1..B5
  label A1 "+24V IN"
}
connector X2 "Harness" { grid 2x3 pins 1..6 exit both view rear }
part F1: fuse [label="F1 5A"]
part B1: sensor_3wire
part B2: sensor_3wire
"#;

fn build(body: &str) -> Compilation {
    let loader = MemLoader::new()
        .with("proj/main.wl", format!("{HEADER}{body}"))
        .with("lib/parts.wl", LIB)
        .with(
            "lib/sensor.svg",
            "<svg xmlns='http://www.w3.org/2000/svg'/>",
        );
    let opts = CompileOptions {
        lib_dirs: vec!["lib".into()],
    };
    compile(Path::new("proj/main.wl"), &loader, &opts)
}

fn codes(c: &Compilation) -> Vec<&'static str> {
    c.diagnostics.iter().map(|d| d.code).collect()
}

/// Text under the primary label of the first diagnostic.
fn primary_text(c: &Compilation) -> &str {
    let span = c.diagnostics[0].primary_span().expect("primary label");
    c.sources.slice(span)
}

#[test]
fn valid_diagram_lowers_with_splices_and_stable_ids() {
    let c = build(
        r#"
        wire X1.A1 -- F1.1 [color=RD, gauge=1.0, label="Τροφοδοσία 24V"]
        wire X1.B4 -- X2.3 [color=BU]
        wire X2.3 -- B1.OUT [color=BU]
        net "+24V DC" [color=RD] { F1.2, X2.1, B1.V+, B2.V+ [color=RD/WH] }
        net GND [color=BK] { X1.A2, X2.2, B1.0V, B2.0V }
        note N1 warning [attach=X1] { "Disconnect 24V first" }
        "#,
    );
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();

    // 5 declared nodes + 2 splices
    assert_eq!(d.nodes.len(), 7);
    let splice = d.find_node("+24V DC#1").expect("splice node");
    assert!(d.node(splice).is_splice());

    let ids: Vec<&str> = d.wires.iter().map(|w| w.id.as_str()).collect();
    assert!(
        ids.contains(&"F1.1--X1.A1"),
        "canonical id is endpoint-sorted: {ids:?}"
    );
    assert!(ids.contains(&"+24V DC/B2.V+"));
    let leg = d
        .wires
        .iter()
        .find(|w| w.id.as_str() == "+24V DC/B2.V+")
        .unwrap();
    assert_eq!(leg.color.code(), "RD/WH");
    assert_eq!(leg.origin, WireOrigin::NetLeg);
    let w = d
        .wires
        .iter()
        .find(|w| w.id.as_str() == "F1.1--X1.A1")
        .unwrap();
    assert_eq!(w.label.as_deref(), Some("Τροφοδοσία 24V"));

    // X1.B4 -- X2.3 -- B1.OUT forms one implicit net.
    let net = &d.nets[d
        .wires
        .iter()
        .find(|w| w.id.as_str() == "X1.B4--X2.3")
        .unwrap()
        .net
        .0];
    assert!(net.name.is_none());
    assert_eq!(net.wires.len(), 2);

    let x2 = d.node(d.find_node("X2").unwrap());
    let NodeKind::Connector(conn) = &x2.kind else {
        panic!()
    };
    assert_eq!(conn.view, ConnectorView::Rear);
    assert_eq!(x2.pins[0].anchors.len(), 2, "exit both gives two anchors");
    assert_eq!(
        d.notes[0].attach,
        d.find_node("X1").map(wl_core::ir::Target::Node)
    );
}

#[test]
fn unknown_pin_is_located_with_suggestion() {
    let c = build("wire X1.B6 -- X2.3\n");
    assert_eq!(codes(&c), ["E0103"]);
    assert_eq!(primary_text(&c), "B6");
    let d = &c.diagnostics[0];
    assert_eq!(d.help.as_deref(), Some("did you mean `B5`?"));
    assert!(
        d.labels[0].message.contains("A1..A5, B1..B5"),
        "{}",
        d.labels[0].message
    );
}

#[test]
fn unknown_component_and_partdef() {
    let c = build("wire X3.1 -- X2.3\npart B3: sensor_3wir\n");
    assert_eq!(codes(&c), ["E0104", "E0102"]);
    assert_eq!(
        c.diagnostics[0].help.as_deref(),
        Some("did you mean `sensor_3wire`?")
    );
}

#[test]
fn duplicate_ids_share_one_namespace() {
    let c = build("part X1: fuse\nwire F1: X1.A1 -- X2.1\n");
    assert_eq!(codes(&c), ["E0101", "E0101"]);
    assert_eq!(c.diagnostics[0].labels[1].message, "first defined here");
}

#[test]
fn grid_mismatch_and_bad_range() {
    let c = build("connector X9 { grid 2x2 pins 1..3 }\nconnector X8 { pins A1..B2 }\n");
    assert_eq!(codes(&c), ["E0106", "E0105"]);
}

#[test]
fn shorts_are_detected() {
    let c = build(
        r#"
        net P24 { F1.2, X2.1 }
        net GND { X2.2, X2.1 }
        "#,
    );
    assert_eq!(codes(&c), ["E0111"]);
    assert_eq!(primary_text(&c), "X2.1");

    let c = build(
        r#"
        net P24 { F1.2, X2.1 }
        net GND { X2.2, B1.0V }
        wire X2.1 -- B1.0V
        "#,
    );
    assert_eq!(codes(&c), ["E0111"]);
    assert!(c.diagnostics[0].message.contains("P24") && c.diagnostics[0].message.contains("GND"));
}

#[test]
fn wire_attribute_errors() {
    let c = build("wire X1.A1 -- F1.1 [color=RED, gauge=thick, colr=RD]\n");
    assert_eq!(codes(&c), ["E0108", "E0113", "E0113"]);
}

#[test]
fn net_needs_two_members() {
    let c = build("net Lonely { X1.A3 }\n");
    assert_eq!(codes(&c), ["E0110"]);
}

#[test]
fn imports_are_resolved_and_restricted() {
    let loader = MemLoader::new()
        .with("main.wl", "import \"missing.wl\"\nimport \"bad.wl\"\n")
        .with("bad.wl", "wire X1.1 -- X2.1\n");
    let c = compile(Path::new("main.wl"), &loader, &CompileOptions::default());
    assert_eq!(codes(&c), ["E0109", "E0112"]);
}

#[test]
fn duplicate_wire_is_a_warning_with_distinct_ids() {
    let c = build("wire X1.A3 -- X2.4\nwire X2.4 -- X1.A3\n");
    assert_eq!(codes(&c), ["W0202"]);
    let d = c.diagram.expect("warnings do not block output");
    let ids: Vec<&str> = d.wires.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["X1.A3--X2.4", "X1.A3--X2.4~2"]);
}

#[test]
fn face_connector_anchors_leave_the_drawn_cavity() {
    let src = r#"
connector X1 { style face cell 30 x 20 grid 2x2 pins 1..4 view rear side 1 right }
connector X2 { pins 1..2 }
wire X1.1 -- X2.1
wire X1.3 -- X2.2 [label_at="0.25,0.75"]
"#;
    let loader = wl_core::loader::MemLoader::new().with("t.wl", src);
    let c = wl_core::compile(
        std::path::Path::new("t.wl"),
        &loader,
        &wl_core::CompileOptions::default(),
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let pins = &d.nodes[0].pins;
    // Rear view mirrors the grid, so pin 1 is drawn in the right-hand column. The cell centre
    // (y = 10) is off the 4 px grid, so the wire end goes to the nearest grid point.
    let one = pins[0].anchors[0];
    assert_eq!((one.pos.x, one.pos.y), (60.0, 12.0));
    // Pin 3 is on the bottom row and leaves downwards by default. Centre x = 45 → 44.
    let three = pins[2].anchors[0];
    assert_eq!((three.pos.x, three.pos.y), (44.0, 40.0));
    assert_eq!(d.wires[1].label_at, [0.25, 0.75]);
}

#[test]
fn off_grid_positions_are_warned_and_generated_pins_are_on_the_grid() {
    let lib = "partdef p { size 40 x 40 pin A at 0,10 exit left pin B at 0,16 exit left }";
    let src = r#"
import "lib.wlib"
part P1: p at 101,40
part P2: p at 200,40
connector X1 "Main" { pins 1..5 }
connector X2 { style face cell 29 x 29 grid 1x2 pins 1..2 }
wire P2.B -- X1.2 via 150,41, 150,52
net N { X1.1, X1.3, P2.A }
"#;
    let loader = wl_core::loader::MemLoader::new()
        .with("t.wl", src)
        .with("lib.wlib", lib);
    let c = wl_core::compile(
        std::path::Path::new("t.wl"),
        &loader,
        &wl_core::CompileOptions::default(),
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let grid: Vec<&str> = c
        .diagnostics
        .iter()
        .filter(|d| d.code == "W0203")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(grid.len(), 3, "{grid:#?}");
    assert!(grid[0].contains("pin `A` is at 0,10"), "{grid:#?}");
    assert!(
        grid.iter().any(|m| m.contains("`P1` is at 101,40")),
        "{grid:#?}"
    );
    assert!(grid.iter().any(|m| m.contains("`via` point")), "{grid:#?}");
    let help = c.diagnostics[0].help.as_deref().unwrap_or_default();
    assert!(help.contains("use 0,12"), "{help}");

    // Every pin the compiler generates is on the grid, whatever the cell size.
    let d = c.diagram.unwrap();
    let on = |v: f64| (v / wl_core::geom::GRID).fract() == 0.0;
    for n in d
        .nodes
        .iter()
        .filter(|n| n.id.as_str() != "P1" && n.id.as_str() != "P2")
    {
        for a in n.pins.iter().flat_map(|p| &p.anchors) {
            assert!(on(a.pos.x) && on(a.pos.y), "{} {:?}", n.id, a.pos);
        }
    }
}

#[test]
fn free_wire_ends_get_their_own_nodes_and_stable_ids() {
    let c = build(
        r#"
        wire X1.A1 -- end "24V DC" [color=RD]
        wire end "GND" -- X1.A1
        wire W7: X1.A2 -- end "ΓΕΙΩΣΗ"
        wire X1.A3 -- end """
          Σήμα από
          Διακόπτη
        """ at 400,200
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let wires: Vec<&str> = d.wires.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(wires, ["X1.A1--end", "X1.A1--end~2", "W7", "X1.A3--end"]);
    // The IDs come from the pin or the wire, not from the text, and are what the layout keys on.
    for id in ["X1.A1/end", "X1.A1/end~2", "W7/end", "X1.A3/end"] {
        assert!(d.find_node(id).is_some_and(|i| d.node(i).is_end()), "{id}");
    }
    assert_eq!(d.pin_path(d.wires[0].ends[1]), "X1.A1/end");
    assert_eq!(d.pin_path(d.wires[1].ends[0]), "X1.A1/end~2");
    // A two-line text makes a taller end, still on the grid.
    let tall = d.node(d.find_node("X1.A3/end").unwrap());
    assert_eq!(tall.size.h, 32.0);
    assert_eq!(tall.size.w % 8.0, 0.0);
}

#[test]
fn a_wire_needs_at_least_one_pin() {
    let c = build(r#"wire end "a" -- end "b""#);
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn wire_labels_name_the_colour_of_wires_without_a_label() {
    let body = r#"
        wire X1.A1 -- F1.1 [color=RD]
        wire X1.A2 -- F1.2 [color=BU, label="CANL"]
        wire X1.A3 -- end "x" [color=GNYE, label=""]
        wire X1.A4 -- end "y"
        net GND [color=BK] { X1.B1, X2.1, B1.0V [color=VT] }
    "#;
    let labels = |c: &Compilation| -> Vec<Option<String>> {
        assert!(!c.has_errors(), "{:#?}", c.diagnostics);
        let d = c.diagram.as_ref().unwrap();
        d.wires.iter().map(|w| w.label.clone()).collect()
    };
    let named = labels(&build(&format!("wire_labels colour el\n{body}")));
    let expected = [
        Some("ΚΟΚΚΙΝΟ"),
        Some("CANL"),
        None,
        None,
        Some("ΜΑΥΡΟ"),
        Some("ΜΑΥΡΟ"),
        Some("ΜΩΒ"),
    ];
    assert_eq!(named, expected.map(|l| l.map(str::to_string)));
    // Without the setting only written labels show.
    assert_eq!(labels(&build(body)).iter().flatten().count(), 1);
}

#[test]
fn wire_labels_rejects_an_unknown_language() {
    let c = build("wire_labels colour de");
    assert_eq!(codes(&c), ["E0113"]);
    assert_eq!(primary_text(&c), "de");
}

#[test]
fn rotate_turns_a_parts_box_and_pins_clockwise() {
    let c = build(
        r#"
        partdef odd { size 90 x 56 pin 1 at 0,20 exit left }
        part A: odd [rotate=90]
        part B: odd [rotate=180]
        part C: odd [rotate=270]
        part D: odd
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let part = |id: &str| {
        let n = d.node(d.find_node(id).unwrap());
        let a = n.pins[0].anchors[0];
        (n.size.w, n.size.h, a.pos.x, a.pos.y, format!("{:?}", a.dir))
    };
    // The 90 px width is rounded up to 92 so that turned pins stay on the grid.
    assert_eq!(part("A"), (56.0, 92.0, 36.0, 0.0, "Up".into()));
    assert_eq!(part("B"), (92.0, 56.0, 92.0, 36.0, "Right".into()));
    assert_eq!(part("C"), (56.0, 92.0, 20.0, 92.0, "Down".into()));
    assert_eq!(part("D"), (90.0, 56.0, 0.0, 20.0, "Left".into()));
}

#[test]
fn rotate_takes_quarter_turns_only() {
    let c = build("part F9: fuse [rotate=45]");
    assert_eq!(codes(&c), ["E0113"]);
    assert_eq!(primary_text(&c), "45");
}

#[test]
fn letter_sheets_and_title_fields() {
    let c = build(
        r#"
        sheet Letter landscape
        title { title "T" customer "ΔΕΗ ΑΝΑΝΕΩΣΙΜΕΣ" status RELEASE }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.sheet.size_px().w, 1056.0);
    assert_eq!(d.sheet.size_px().h, 816.0);
    let t = d.title.as_ref().unwrap();
    assert_eq!(t.customer.as_deref(), Some("ΔΕΗ ΑΝΑΝΕΩΣΙΜΕΣ"));
    assert_eq!(t.status.as_deref(), Some("RELEASE"));
}

#[test]
fn a_cable_core_is_two_wires_through_the_sheath() {
    let c = build(
        r#"
        cable C1 "Cable 2x0.5" {
          #1 X1.A1 -- F1.1         [color=BK..RD]
          #2 X1.A2 -- end "NC"     [color=GN]
        }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let wires: Vec<(&str, String)> = d
        .wires
        .iter()
        .map(|w| (w.id.as_str(), w.color.code()))
        .collect();
    assert_eq!(
        wires,
        [
            ("C1#1a", "BK".to_string()),
            ("C1#1b", "RD".to_string()),
            ("C1#2a", "GN".to_string()),
            ("C1#2b", "GN".to_string()),
        ]
    );
    assert_eq!(d.pin_path(d.wires[0].ends[1]), "C1.L1");
    assert_eq!(d.pin_path(d.wires[1].ends[0]), "C1.R1");
    assert_eq!(d.pin_path(d.wires[3].ends[1]), "C1#2b/end");
    // Both halves of a core are the same electrical net.
    assert_eq!(d.wires[0].net, d.wires[1].net);
    assert_ne!(d.wires[0].net, d.wires[2].net);
}

#[test]
fn a_cable_cannot_join_two_named_nets() {
    let c = build(
        r#"
        net A { X1.A1, F1.1 }
        net B { X1.A2, F1.2 }
        cable C1 { #1 X1.A1 -- X1.A2 }
        "#,
    );
    assert!(codes(&c).contains(&"E0111"), "{:#?}", c.diagnostics);
}

#[test]
fn cable_mistakes_are_reported() {
    let c = build("cable C1 { #1 X1.A1 -- F1.1 #1 X1.A2 -- F1.2 }");
    assert_eq!(codes(&c), ["E0107"]);
    let c = build("cable C1 { }");
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn splice_blocks_make_a_rail_of_dots_and_trunks() {
    let c = build(
        r#"
        net GND [color=BK] {
          splice { X1.A1, end "GND" }
          splice mid { X1.A2 }
          splice { X1.A3, X1.A4 }
        }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let wires: Vec<&str> = d.wires.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        wires,
        [
            "GND/X1.A1",
            "GND/GND#@X1.A1/end",
            "GND#@X1.A1--GND#mid",
            "GND/X1.A2",
            "GND#mid--GND#@X1.A3",
            "GND/X1.A3",
            "GND/X1.A4",
        ]
    );
    // Old position-based IDs stay readable as aliases of the stable ones.
    let alias = |old: &str| {
        d.aliases
            .iter()
            .find(|(o, _)| o.as_str() == old)
            .map(|(_, n)| n.as_str().to_string())
    };
    assert_eq!(alias("GND#1").as_deref(), Some("GND#@X1.A1"));
    assert_eq!(alias("GND#1/end").as_deref(), Some("GND#@X1.A1/end"));
    assert_eq!(alias("GND#3").as_deref(), Some("GND#@X1.A3"));
    assert_eq!(alias("GND#mid"), None);
    assert_eq!(d.nets.len(), 1);
    assert_eq!(d.nets[0].splices.len(), 3);
    assert_eq!(
        d.nets[0].pins.len(),
        4,
        "the free end is not a pin of the net"
    );
    assert!(d.wires.iter().all(|w| w.color.code() == "BK"));
}

#[test]
fn splice_blocks_cannot_be_mixed_with_loose_members() {
    let c = build("net G { X1.A1 splice { X1.A2 } }");
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn a_block_has_named_pins_and_a_hidden_one_on_each_other_side() {
    let c = build(
        r#"
        block PSU "PSU" { top "24V DC", "220V AC"  left A, B }
        wire PSU."24V DC" -- X1.A1
        wire PSU.right -- X1.A2
        wire PSU.bottom -- X1.A3
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let n = d.node(d.find_node("PSU").unwrap());
    let names: Vec<&str> = n.pins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["A", "B", "24V DC", "220V AC", "right", "bottom"]);
    let NodeKind::Block { named, .. } = n.kind else {
        panic!()
    };
    assert_eq!(named, 4);
    for a in n.pins.iter().flat_map(|p| &p.anchors) {
        assert_eq!((a.pos.x % 4.0, a.pos.y % 4.0), (0.0, 0.0), "{:?}", a.pos);
    }
}

#[test]
fn block_and_image_mistakes_are_reported() {
    assert_eq!(codes(&build("block B { middle 1 }")), ["E0113"]);
    assert_eq!(codes(&build("block B { left 1 right 1 }")), ["E0107"]);
    assert_eq!(
        codes(&build(r#"image I "sensor.svg" [size=8x8]"#)),
        ["E0109"]
    );
    assert_eq!(
        codes(&build(r#"image I "../lib/sensor.svg""#)),
        ["E0113"],
        "size is required"
    );
}

#[test]
fn images_and_styled_notes_and_wires() {
    let c = build(
        r#"
        image PIC "../lib/sensor.svg" [size=200x100, rotate=90]
        note N text [bold=no, italic, size=22, color=RD, align=right, rotate=90] { "Hello" }
        note P text { "Hello" }
        wire X1.A1 -- F1.1 [arrow=both, line=dashed, corner=round, width=5]
        net G [line=dotted] { X1.A2, F1.2 }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let pic = d.node(d.find_node("PIC").unwrap());
    assert_eq!((pic.size.w, pic.size.h, pic.pins.len()), (100.0, 200.0, 0));
    let (styled, plain) = (&d.notes[0], &d.notes[1]);
    // Twice the font and turned a quarter.
    assert!(styled.size.h > plain.size.w);
    assert_eq!(styled.style.bold, Some(false));
    assert!(styled.style.italic);
    let line = d.wires[0].line;
    assert_eq!(line.arrows, [true, true]);
    assert_eq!(line.width, Some(5.0));
    assert_eq!(format!("{:?} {:?}", line.dash, line.corner), "Dashed Round");
    assert!(
        d.wires[1..]
            .iter()
            .all(|w| format!("{:?}", w.line.dash) == "Dotted")
    );
}

#[test]
fn wrong_line_styles_are_reported() {
    let c = build("wire X1.A1 -- F1.1 [arrow=up, line=wavy, corner=bevel, width=99]");
    assert_eq!(codes(&c), ["E0113"; 4]);
}

#[test]
fn frames_tables_and_leaders() {
    let c = build(
        r#"
        frame INNER "Inner" { F1, B1 }
        frame OUTER { INNER, N1 }
        note N1 boxed [attach=OUTER, leader=dashed] { "look" }
        table T { "S/N" | "Meter" ; "" | "MK10A" ; "x" }
        wire X1.A1 -- F1.1 [color=YE, tag, label="Y"]
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.frames[0].nodes.len(), 2);
    assert_eq!(d.frames[1].frames, [0]);
    assert_eq!(d.frames[1].notes.len(), 1);
    let note = d.notes.iter().find(|n| n.id.as_str() == "N1").unwrap();
    assert_eq!(format!("{:?}", note.attach), "Some(Frame(1))");
    let table = d.notes.iter().find_map(|n| n.table.as_ref()).unwrap();
    assert!(
        table.rows.iter().all(|r| r.len() == 2),
        "short rows are padded"
    );
    assert_eq!(table.widths.len(), 2);
    assert!(d.wires[0].line.tag);
}

#[test]
fn frame_table_and_leader_mistakes_are_reported() {
    assert_eq!(codes(&build("frame G { NOPE }")), ["E0102"]);
    assert_eq!(codes(&build("frame G { }")), ["E0113"]);
    assert_eq!(codes(&build("table T { }")), ["E0113"]);
    assert_eq!(
        codes(&build(r#"table T [widths="1"] { "a" | "b" }"#)),
        ["E0113"]
    );
    assert_eq!(
        codes(&build(r#"note N text [leader=solid] { "a" }"#)),
        ["E0113"]
    );
}

#[test]
fn pages_keep_their_elements_and_wires_stay_on_one() {
    let c = build(
        r#"
        wire X1.A1 -- F1.1
        page "Inside" {
          connector X5 { pins 1, 2 }
          wire X5.1 -- end "GND"
          net N { X5.2, end "A" }
        }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.pages, [Some("Inside".to_string())]);
    for (id, page) in [
        ("X1", 0),
        ("X5", 1),
        ("X5.1/end", 1),
        ("N#1", 1),
        ("N#1/end", 1),
    ] {
        assert_eq!(d.node(d.find_node(id).unwrap()).place.page, page, "{id}");
    }

    let c = build("page { connector X5 { pins 1 } wire X5.1 -- X1.A1 }");
    assert_eq!(codes(&c), ["E0116"]);
}

#[test]
fn terminals_pads_and_a_second_view_of_a_connector() {
    let c = build(
        r#"
        connector TB { style terminal pins 1..3 }
        connector J2 { style pads shell box pins 1, 2 }
        show FRONT : X2 [view=mating, style=face]
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.as_ref().unwrap();
    let node = |id: &str| d.node(d.find_node(id).unwrap());
    let tb = node("TB");
    assert_eq!((tb.size.w, tb.size.h), (120.0, 88.0));
    assert!(tb.pins.iter().all(|p| p.anchors.len() == 2));
    assert_eq!(node("FRONT").pins.len(), node("X2").pins.len());
}

/// The order of the declarations decides which pin stands for a joined pair; the check must not care.
#[test]
fn a_short_is_found_whatever_the_declaration_order() {
    let parts = [
        "connector P { pins 1 }",
        "connector Y { pins 1 }",
        "connector Z { pins 1 }",
    ];
    let joins = [
        ("cable C1 { #1 end \"in\" -- Y.1 }", "C1.L1", "C1.R1"),
        ("show OTHER : X2", "X2.1", "OTHER.1"),
    ];
    for (join, left, right) in joins {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let decls = order.map(|i| parts[i]).join("\n");
            for nets in [
                format!("net A {{ {left}, P.1 }}\nnet B {{ {right}, Z.1 }}"),
                format!("net A {{ P.1, {left} }}\nnet B {{ Z.1, {right} }}"),
            ] {
                for body in [
                    format!("{decls}\n{join}\n{nets}"),
                    format!("{join}\n{decls}\n{nets}"),
                ] {
                    let c = build(&body);
                    assert_eq!(codes(&c), ["E0111"], "{body}\n{:#?}", c.diagnostics);
                    let m = &c.diagnostics[0].message;
                    assert!(m.contains("`A`") && m.contains("`B`"), "{m}");
                }
            }
        }
    }
}

#[test]
fn a_net_joined_to_two_others_reports_both() {
    let c = build(
        r#"
        connector Z { pins 1..3 }
        cable C1 { #1 X1.A1 -- X1.A2  #2 X1.A3 -- X1.A4 }
        net A { X1.A1, Z.1 }
        net B { X1.A3, Z.2 }
        net C { Z.3, X1.A2, X1.A4 }
        "#,
    );
    assert_eq!(codes(&c), ["E0111", "E0111"], "{:#?}", c.diagnostics);
    assert!(c.diagnostics[0].message.contains("`A`"));
    assert!(c.diagnostics[1].message.contains("`B`"));
}

#[test]
fn both_views_of_a_connector_are_the_same_pins() {
    let c = build(
        r#"
        show OTHER : X2
        net A { X2.1, F1.1 }
        net B { OTHER.1, F1.2 }
        "#,
    );
    assert!(codes(&c).contains(&"E0111"), "{:#?}", c.diagnostics);
    assert_eq!(codes(&build("show S : NOPE")), ["E0102"]);
}

#[test]
fn custom_sheets_rotated_labels_and_cable_options() {
    let c = build(
        r#"
        sheet 1100x850
        wire_labels rotated
        cable C1 [pitch=8, right="3,1,2"] {
          #1 X1.A1 -- F1.1
          #2 X1.A2 -- F1.2 [number=no]
          #3 X1.A3 -- end "x"
        }
        "#,
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.sheet.size_px().w, 1100.0);
    assert_eq!(d.sheet.size_px().h, 850.0);
    assert_eq!(d.sheet.css_name(), "1100px 850px");
    assert!(d.rotated_labels);
    let cable = d.node(d.find_node("C1").unwrap());
    assert_eq!(cable.size.h, 24.0);
    let y = |name: &str| cable.pins[cable.find_pin(name).unwrap().0].anchors[0].pos.y;
    // Declaration order on the left, the listed order on the right.
    assert_eq!([y("L1"), y("L2"), y("L3")], [4.0, 12.0, 20.0]);
    assert_eq!([y("R3"), y("R1"), y("R2")], [4.0, 12.0, 20.0]);
    let NodeKind::Cable { hidden, .. } = &cable.kind else {
        panic!()
    };
    assert_eq!(hidden, &[false, true, false]);
}

#[test]
fn wrong_sheet_and_cable_options_are_reported() {
    for bad in [
        "sheet 50x50",
        "wire_labels upside",
        "cable C1 [pitch=10] { #1 X1.A1 -- F1.1 }",
        r#"cable C1 [right="1,2"] { #1 X1.A1 -- F1.1 }"#,
    ] {
        assert_eq!(codes(&build(bad)), ["E0113"], "{bad}");
    }
}

#[test]
fn fill_columns_places_pins_down_the_columns_without_changing_pin_order() {
    let src = r#"
connector X1 { style pads grid 2x3 pins 1..6 fill columns }
connector X2 { style pads grid 2x3 pins 1..6 }
connector X3 { grid 2x2 pins 1..3 fill columns }
"#;
    let loader = wl_core::loader::MemLoader::new().with("t.wl", src);
    let c = wl_core::compile(
        std::path::Path::new("t.wl"),
        &loader,
        &wl_core::CompileOptions::default(),
    );
    // E0106 still applies to a column-filled grid.
    assert_eq!(codes(&c), ["E0106"], "{:#?}", c.diagnostics);

    let src = r#"
connector X1 { style pads grid 2x3 pins 1..6 fill columns }
connector X2 { style pads grid 2x3 pins 1..6 }
"#;
    let loader = wl_core::loader::MemLoader::new().with("t.wl", src);
    let c = wl_core::compile(
        std::path::Path::new("t.wl"),
        &loader,
        &wl_core::CompileOptions::default(),
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let at = |n: usize, i: usize| {
        let p = d.nodes[n].pins[i].anchors[0].pos;
        (p.x, p.y)
    };
    // Columns first: 1 and 2 share the first column, 1 above 2.
    assert_eq!(at(0, 0).0, at(0, 1).0);
    assert!(at(0, 0).1 < at(0, 1).1);
    assert!(at(0, 2).0 > at(0, 0).0);
    // Rows first (default): 1 and 2 share the first row.
    assert_eq!(at(1, 0).1, at(1, 1).1);
    assert!(at(1, 1).0 > at(1, 0).0);
    // Same cell positions, different pins.
    assert_eq!(at(0, 1), at(1, 3));
    // Pin order, and so IDs, are untouched.
    let names =
        |n: usize| -> Vec<String> { d.nodes[n].pins.iter().map(|p| p.name.to_string()).collect() };
    assert_eq!(names(0), names(1));
}

#[test]
fn notes_wrap_to_width_or_to_the_sheet() {
    let long = "word ".repeat(80);
    let src = format!(
        "sheet 400x300\n\
         note A text {{ \"{long}\" }} at 0,0\n\
         note B boxed [width=120] {{ \"alpha beta gamma delta epsilon\" }} at 0,100\n\
         note C text {{ \"short\" }} at 0,200\n"
    );
    let loader = wl_core::loader::MemLoader::new().with("t.wl", src);
    let c = wl_core::compile(
        std::path::Path::new("t.wl"),
        &loader,
        &wl_core::CompileOptions::default(),
    );
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let note = |id: &str| d.notes.iter().find(|n| n.id.as_str() == id).unwrap();
    // A single long line wraps to the sheet less its margins.
    assert!(note("A").text.lines().count() > 1);
    assert!(note("A").size.w <= 400.0, "{:?}", note("A").size);
    // `width=` fixes the box and wraps inside it.
    assert_eq!(note("B").size.w, 120.0);
    assert!(note("B").text.lines().count() > 1);
    // Short text is untouched.
    assert_eq!(note("C").text, "short");
}

// ── explainer-sheet features ────────────────────────────────────────────────

#[test]
fn a_pair_is_two_wires_and_the_second_follows_the_first() {
    let c = build(
        r#"
        wire X1.A1 -- F1.1 [color=RD, gap=12] pairs X1.A2 -- F1.2 [color=BK]
        wire X1.A3 -- B1.V+
        "#,
    );
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c
        .diagnostics
        .is_empty()
        .then(|| c.diagram.unwrap())
        .unwrap();
    assert_eq!(d.wires.len(), 3);
    assert_eq!(d.wires[0].follow, None);
    assert_eq!(d.wires[1].follow, Some(wl_core::ir::WireIdx(0)));
    // The IDs are the usual ones: a pair adds no names to keep stable.
    assert_eq!(d.wires[0].id.as_str(), "F1.1--X1.A1");
    assert_eq!(d.wires[1].id.as_str(), "F1.2--X1.A2");
    assert_eq!((d.wires[0].gap, d.wires[1].gap), (12.0, 12.0));
    assert_eq!(d.wires[1].color.code(), "BK");
    assert_eq!((d.wires[2].follow, d.wires[2].gap), (None, 0.0));
}

#[test]
fn a_gap_needs_a_pair_and_stays_in_range() {
    let c = build("wire X1.A1 -- F1.1 [gap=12]");
    assert_eq!(codes(&c), ["E0113"]);
    let c = build("wire X1.A1 -- F1.1 [gap=40] pairs X1.A2 -- F1.2");
    assert_eq!(codes(&c), ["E0113"]);
    let c = build("wire X1.A1 -- F1.1 pairs end \"x\" -- end \"y\"");
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn a_bus_is_a_named_net_without_wires() {
    let c = build(
        r#"
        bus L1 [color=RD, label="Live"] { B1.V+, B2.V+, B1.OUT }
        wire X1.A1 -- B1.V+
        "#,
    );
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.buses.len(), 1);
    let bus = &d.buses[0];
    assert_eq!((bus.id.as_str(), bus.members.len()), ("bus:L1", 3));
    assert_eq!(bus.dir, wl_core::geom::Dir::Left);
    assert_eq!(bus.label.as_deref(), Some("Live"));
    let net = &d.nets[bus.net.0];
    assert_eq!(net.name.as_deref(), Some("L1"));
    assert_eq!(net.pins.len(), 3);
    // A wire to a bus pin joins that net: no short, and it is part of it.
    assert_eq!(d.wires[0].net, bus.net);
}

#[test]
fn a_bus_in_two_nets_or_facing_two_ways_is_an_error() {
    let c = build("bus L1 { B1.V+, B2.V+ }\nnet GND { B1.V+, B1.0V }");
    assert_eq!(codes(&c), ["E0111"]);
    let c = build("bus L1 { B1.V+ }");
    assert_eq!(codes(&c), ["E0113"]);
    // F1.1 leaves left and F1.2 right.
    let c = build("bus L1 { F1.1, F1.2 }");
    assert_eq!(codes(&c), ["E0113"]);
    let c = build("bus L1 { B1.V+, B1.V+ }");
    assert_eq!(codes(&c), ["E0107"]);
    let c = build("bus L1 { B1.V+, B2.V+ }\nbus L1 { B1.OUT, B2.OUT }");
    assert_eq!(codes(&c), ["E0101"]);
}

#[test]
fn a_legend_lists_the_colours_in_use_or_the_ones_it_names() {
    let c = build(
        r#"
        wire X1.A1 -- F1.1 [color=RD]
        wire X1.A2 -- F1.2 [color=BK]
        wire X1.A3 -- B1.V+ [color=RD/WH]
        bus L [color=RD] { B1.OUT, B2.OUT }
        legend ALL [title="Wires"] { } at 40,40
        legend SOME { BK "Neutral", RD }
        "#,
    );
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let rows = |id: &str| {
        let n = d.notes.iter().find(|n| n.id.as_str() == id).unwrap();
        assert_eq!(n.kind, wl_core::ir::NoteKind::Legend);
        n.legend
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .map(|(c, t)| format!("{}={t}", c.code()))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows("ALL"), ["RD=Red", "BK=Black", "RD/WH=Red-White"]);
    assert_eq!(rows("SOME"), ["BK=Neutral", "RD=Red"]);

    let c = build("legend L { ZZ \"nope\" }");
    assert_eq!(codes(&c), ["E0108"]);
}

#[test]
fn sheet_style_is_read_and_checked() {
    let c = build("sheet A4 landscape [style=blueprint, background=#003366]");
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.style, wl_core::ir::SheetStyle::Blueprint);
    assert_eq!(d.background.unwrap().css(), "#003366");

    let c = build("sheet A4 landscape");
    assert_eq!(c.diagram.unwrap().style, wl_core::ir::SheetStyle::Standard);

    let c = build("sheet A4 landscape [style=neon]");
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn sheet_looks_titles_and_tags_are_read() {
    let c = build(
        r#"
        sheet A4 landscape [background=#d9f1ff]
        wire_crossings hop
        title { title "Solar" style banner fill #1e5fb4 color #fff }
        part F2: fuse [label="Fuse", tag, tag_fill=#fff200]
        part F3: fuse [label="Plain"]
        block BL "Box" [tag_color=#fff]
        note T1 tag [fill=#f26b6b, color=#fff] { "Live" }
        "#,
    );
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    assert_eq!(d.background.unwrap().css(), "#d9f1ff");
    assert!(d.hop);
    let t = d.title.as_ref().unwrap();
    assert!(t.banner);
    assert_eq!(t.fill.unwrap().css(), "#1e5fb4");
    assert_eq!(t.ink.unwrap().css(), "#ffffff");
    let tag_of = |id: &str| match &d.nodes[d.find_node(id).unwrap().0].kind {
        NodeKind::Part(p) => p.tag,
        NodeKind::Block { tag, .. } => *tag,
        _ => unreachable!(),
    };
    assert_eq!(tag_of("F2").unwrap().fill.css(), "#fff200");
    assert!(tag_of("F3").is_none());
    assert!(
        tag_of("BL").is_some(),
        "a tag colour alone turns the pill on"
    );
    let n = d.notes.iter().find(|n| n.id.as_str() == "T1").unwrap();
    assert_eq!(n.kind, wl_core::ir::NoteKind::Tag);
    assert_eq!(n.tag.unwrap().fill.css(), "#f26b6b");
    // A pill hugs its text.
    assert!(n.size.h <= 24.0 && n.size.w < 80.0, "{:?}", n.size);

    let c = build("sheet A4 [paper=#fff]");
    assert_eq!(codes(&c), ["E0113"]);
    let c = build("wire_crossings bridge");
    assert_eq!(codes(&c), ["E0113"]);
    let c = build("wire X1.A1 -- F1.1 [dot=sideways]");
    assert_eq!(codes(&c), ["E0113"]);
}

#[test]
fn short_hex_colours_are_accepted() {
    assert_eq!(
        wl_core::color::WireColor::parse("#fa0").unwrap().base.css(),
        "#ffaa00"
    );
    assert!(wl_core::color::WireColor::parse("#fa").is_none());
}

/// Messages of the W0205 warnings, without the backquotes.
fn unconnected(c: &Compilation) -> Vec<String> {
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    assert!(c.unconnected.iter().all(|d| d.code == "W0205"));
    c.unconnected
        .iter()
        .map(|d| d.message.replace('`', ""))
        .collect()
}

/// Compiles `body` without the shared header, so every component is in the test.
fn build_alone(body: &str) -> Compilation {
    let loader = MemLoader::new()
        .with("main.wl", body.to_string())
        .with("lib.wlib", "connector PLUG { pins 1..2 }");
    compile(Path::new("main.wl"), &loader, &CompileOptions::default())
}

#[test]
fn unconnected_pins_are_listed_once_for_each_component() {
    let c = build_alone("connector X1 { pins 1..5 }\nconnector X2 { pins 1 }\nwire X1.2 -- X2.1");
    assert_eq!(unconnected(&c), ["X1 has 4 pins with no wire: 1, 3..5"]);
    assert!(c.diagnostics.is_empty(), "only `check` reports them");
    let span = c.unconnected[0].primary_span().unwrap();
    assert_eq!(c.sources.slice(span), "X1");
}

#[test]
fn every_kind_of_connection_counts() {
    let c = build_alone(
        "connector X1 { pins 1..6 }\n\
         partdef p { size 40 x 40 pin A at 0,20 exit left pin B at 20,0 exit up }\n\
         part P1: p\npart P2: p\n\
         block B1 { size 80 x 40 left IN, OPEN }\n\
         wire X1.1 -- end \"24V\"\n\
         net N { X1.2, X1.3 }\n\
         cable C1 { #1 X1.4 -- P1.A #2 X1.5 -- P2.A }\n\
         bus L1 { P1.B, P2.B }\n\
         wire X1.6 -- B1.IN",
    );
    assert_eq!(unconnected(&c), ["B1 has 1 pin with no wire: OPEN"]);
}

#[test]
fn unused_marks_pins_ranges_and_whole_components() {
    let decls = "connector X1 { pins 1..6 }\nconnector X2 { pins 1..9 }\n\
                 module M { connector J { pins 1..3 } port A = J.1 port B = J.2 }\nuse U: M\n";
    let c = build_alone(&format!("{decls}unused X1.1, X1.3..5, X2, U.A"));
    assert_eq!(
        unconnected(&c),
        [
            "X1 has 2 pins with no wire: 2, 6",
            "U has 1 pin with no wire: B"
        ]
    );
    let c = build_alone(&format!("{decls}page \"Two\" {{ unused X1, X2, U }}"));
    assert!(unconnected(&c).is_empty());
}

#[test]
fn unused_reports_unknown_names_and_bad_ranges() {
    let decl = "connector X1 { pins 1..3 }\n";
    for (line, code) in [
        ("unused X9", "E0102"),
        ("unused X1.7", "E0103"),
        ("unused X1.2..5", "E0103"),
        ("unused X1.3..1", "E0105"),
    ] {
        let c = build_alone(&format!("{decl}{line}"));
        assert!(
            codes(&c).iter().all(|k| *k == code),
            "{line}: {:?}",
            codes(&c)
        );
        assert!(c.has_errors(), "{line}");
        assert!(c.unconnected.is_empty(), "{line}");
    }
}

#[test]
fn a_connector_shown_twice_is_wired_through_either_drawing() {
    let c = build_alone(
        "connector X1 { pins 1..3 }\nshow X1B: X1\nwire X1.1 -- end \"a\"\nwire X1B.2 -- end \"b\"",
    );
    assert_eq!(unconnected(&c), ["X1 has 1 pin with no wire: 3"]);
}

#[test]
fn pins_at_one_point_are_one_terminal() {
    let c = build_alone(
        "partdef dot { size 8 x 8 pin l at 4,4 exit left pin r at 4,4 exit right }\n\
         part J1: dot\npart J2: dot\nwire J1.r -- end \"a\"",
    );
    assert_eq!(unconnected(&c), ["J2 has 1 pin with no wire: l"]);
}

#[test]
fn a_library_connector_is_reported_where_it_is_used() {
    let c = build_alone("import \"lib.wlib\"\nuse X5: PLUG");
    assert_eq!(unconnected(&c), ["X5 has 2 pins with no wire: 1, 2"]);
    assert_eq!(
        c.sources.slice(c.unconnected[0].primary_span().unwrap()),
        "X5"
    );
}
