//! `.layout.json` merge behaviour (docs/design.md §5.2).

use std::path::Path;

use wl_core::geom::Point;
use wl_core::ir::{Diagram, ElemId};
use wl_core::loader::MemLoader;
use wl_core::{CompileOptions, compile};
use wl_layout::{LabelPos, LayoutFile, Pos, Source, WireRoute, resolve, to_layout_file};

const BASE: &str = r#"
partdef fuse { size 60 x 20 pin 1 at 0,10 exit left pin 2 at 60,10 exit right }
connector X1 "ECU" { grid 2x3 pins A1..A3, B1..B3 exit right }
connector X2 "Harness" { pins 1..4 exit left }
part F1: fuse
wire X1.A1 -- F1.1 [color=RD]
wire X1.A2 -- X2.1 [color=BU]
wire X1.A3 -- X2.2 [color=VT]
net GND [color=BK] { X1.B1, X2.3, F1.2 }
note N1 info { "Ελληνικά & English" }
"#;

fn diagram(src: &str) -> Diagram {
    let loader = MemLoader::new().with("d.wl", src);
    let c = compile(Path::new("d.wl"), &loader, &CompileOptions::default());
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    c.diagram.unwrap()
}

fn id(s: &str) -> ElemId {
    ElemId::new(s)
}

#[test]
fn auto_layout_is_deterministic_and_orthogonal() {
    let d = diagram(BASE);
    let (a, _) = resolve(&d, None);
    let (b, _) = resolve(&d, None);
    for (x, y) in a.wires.iter().zip(&b.wires) {
        assert_eq!(x.points, y.points);
        assert!(
            x.points
                .windows(2)
                .all(|w| w[0].x == w[1].x || w[0].y == w[1].y),
            "{:?}",
            x.points
        );
    }
    // X2 (exit left) is placed right of X1 (exit right).
    let x1 = a.node_pos(d.find_node("X1").unwrap());
    let x2 = a.node_pos(d.find_node("X2").unwrap());
    assert!(x2.x > x1.x);
    // Parallel X1→X2 wires get distinct lanes.
    let lanes: Vec<f64> = d
        .wires
        .iter()
        .zip(&a.wires)
        .filter(|(w, _)| w.id.as_str().starts_with("X1.A2") || w.id.as_str().starts_with("X1.A3"))
        .map(|(_, r)| r.lane)
        .collect();
    assert_eq!(lanes.len(), 2);
    assert_ne!(lanes[0], lanes[1]);
}

#[test]
fn save_and_reload_reproduces_the_layout_exactly() {
    let d = diagram(BASE);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    // User moves X2 and hand-routes one wire.
    file.nodes.insert(id("X2"), Pos { x: 900.0, y: 400.0 });
    file.wires.insert(
        id("X1.A2--X2.1"),
        WireRoute {
            ends: ["X1.A2".into(), "X2.1".into()],
            bends: vec![[700.0, 0.0], [700.0, 0.0]],
        },
    );
    let json = file.to_json();

    let (s1, r1) = resolve(&d, Some(&LayoutFile::from_json(&json).unwrap()));
    assert!(
        r1.new.is_empty() && r1.stale.is_empty() && r1.rerouted.is_empty(),
        "{r1:?}"
    );
    let wire = d
        .wires
        .iter()
        .position(|w| w.id.as_str() == "X1.A2--X2.1")
        .unwrap();
    assert_eq!(
        s1.wires[wire].source,
        Source::Adjusted,
        "bends re-snapped to the moved pin"
    );

    // Saving that state and loading it again changes nothing.
    let again = to_layout_file(&d, &s1);
    let (s2, _) = resolve(&d, Some(&again));
    assert_eq!(s2.wires[wire].source, Source::Saved);
    for (a, b) in s1.nodes.iter().zip(&s2.nodes) {
        assert_eq!(a.pos, b.pos);
    }
    for (a, b) in s1.wires.iter().zip(&s2.wires) {
        assert_eq!(a.points, b.points);
    }
    assert_eq!(again, to_layout_file(&d, &s2));
}

#[test]
fn adding_a_wire_keeps_saved_routes_and_places_new_parts_clear() {
    let d = diagram(BASE);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    file.wires.insert(
        id("X1.A3--X2.2"),
        WireRoute {
            ends: ["X1.A3".into(), "X2.2".into()],
            bends: vec![[640.0, 0.0], [640.0, 0.0]],
        },
    );
    file.nodes.insert(id("GONE"), Pos { x: 0.0, y: 0.0 });

    let d2 = diagram(&format!("{BASE}\npart F2: fuse\nwire X1.B2 -- F2.1\n"));
    let (s, report) = resolve(&d2, Some(&file));
    assert_eq!(report.new, [id("F2")]);
    assert_eq!(report.stale, [id("GONE")]);

    let kept = d2
        .wires
        .iter()
        .position(|w| w.id.as_str() == "X1.A3--X2.2")
        .unwrap();
    assert!(s.wires[kept].manual.is_some());
    assert!(
        s.wires[kept].points.iter().any(|p| p.x == 640.0),
        "user channel preserved"
    );

    // Every saved node kept its position; the new part overlaps none of them.
    for (n, placed) in d2.nodes.iter().zip(&s.nodes) {
        if let Some(p) = file.nodes.get(&n.id) {
            assert_eq!(placed.pos, Point::new(p.x, p.y), "{}", n.id);
        }
    }
    let f2 = d2.find_node("F2").unwrap();
    let f2_rect = wl_layout::place::node_rect(&d2, f2, s.node_pos(f2));
    for (i, n) in d2.nodes.iter().enumerate() {
        if n.id.as_str() != "F2" && !n.is_splice() {
            let r = wl_layout::place::node_rect(&d2, wl_core::ir::NodeIdx(i), s.nodes[i].pos);
            assert!(!r.intersects(&f2_rect), "F2 overlaps {}", n.id);
        }
    }
}

#[test]
fn route_is_dropped_when_its_ends_change() {
    let d = diagram(BASE);
    let mut file = LayoutFile::default();
    file.wires.insert(
        id("X1.A2--X2.1"),
        WireRoute {
            ends: ["X1.A2".into(), "X2.4".into()],
            bends: vec![[700.0, 0.0], [700.0, 0.0]],
        },
    );
    let (s, report) = resolve(&d, Some(&file));
    assert_eq!(report.rerouted, [id("X1.A2--X2.1")]);
    let w = d
        .wires
        .iter()
        .position(|w| w.id.as_str() == "X1.A2--X2.1")
        .unwrap();
    assert!(s.wires[w].manual.is_none());
}

#[test]
fn rejects_unknown_schema() {
    assert!(LayoutFile::from_json(r#"{"schema": 2}"#).is_err());
    assert!(LayoutFile::from_json(r#"{"schema": 1}"#).is_ok());
}

const ENDS: &str = r#"
connector X1 "ECU" { pins 1, 2, 3 exit right }
connector X2 "Far" { pins 1, 2, 3 exit left }
wire X1.1 -- end "24V DC" [color=RD]
wire end "GND" -- X2.2
"#;

#[test]
fn free_ends_sit_straight_out_of_their_pin() {
    let d = diagram(ENDS);
    let (state, _) = resolve(&d, None);
    for w in &state.wires {
        assert_eq!(w.points.len(), 2, "one straight segment: {:?}", w.points);
        assert_eq!(w.points[0].y, w.points[1].y);
    }
    // To the right of a pin that exits right, to the left of one that exits left.
    let end = state.node_pos(d.find_node("X1.1/end").unwrap());
    assert!(end.x > state.wires[0].points[0].x);
    let end = state.node_pos(d.find_node("X2.2/end").unwrap());
    assert!(end.x < state.wires[1].points[1].x);
}

#[test]
fn a_saved_free_end_stays_and_a_new_one_follows_its_saved_pin() {
    let d = diagram(ENDS);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    file.nodes
        .insert(id("X1.1/end"), Pos { x: 800.0, y: 640.0 });
    file.nodes.remove(&id("X2.2/end"));
    file.nodes.insert(id("X2"), Pos { x: 600.0, y: 900.0 });

    let (merged, report) = resolve(&d, Some(&file));
    assert_eq!(
        merged.node_pos(d.find_node("X1.1/end").unwrap()),
        Point::new(800.0, 640.0)
    );
    assert_eq!(report.new, [id("X2.2/end")]);
    assert!(report.stale.is_empty());
    assert_eq!(
        merged.wires[1].points.len(),
        2,
        "{:?}",
        merged.wires[1].points
    );
}

const RAIL: &str = r#"
partdef tag { size 40 x 24 pin 1 at 20,24 exit down }
part A: tag at 100,100
part B: tag at 300,100
part C: tag at 500,100
net GND [color=BK] { splice { A.1, end "GND" } splice { B.1 } splice { C.1 } }
"#;

#[test]
fn a_rail_is_one_straight_line_with_its_end_outside() {
    let d = diagram(RAIL);
    let (state, _) = resolve(&d, None);
    let at = |s: &str| state.node_pos(d.find_node(s).unwrap());
    let dots = [at("GND#@A.1"), at("GND#@B.1"), at("GND#@C.1")];
    assert!(dots.iter().all(|p| p.y == dots[0].y), "{dots:?}");
    // Each dot sits under the pin it taps.
    for (dot, x) in dots.iter().zip([120.0, 320.0, 520.0]) {
        assert_eq!(dot.x + 4.0, x);
    }
    assert!(
        at("GND#@A.1/end").x < dots[0].x,
        "the end leaves away from the rail"
    );
    // Saved dots stay put.
    let mut file = to_layout_file(&d, &state);
    file.nodes
        .insert(id("GND#@B.1"), Pos { x: 316.0, y: 400.0 });
    let (merged, _) = resolve(&d, Some(&file));
    assert_eq!(
        merged.node_pos(d.find_node("GND#@B.1").unwrap()),
        Point::new(316.0, 400.0)
    );
}

const PAGES: &str = r#"
sheet A4 landscape
connector X1 { pins 1 } at 100,100
note N1 text { "one" }
page "Two" {
  connector X2 { pins 1 } at 100,100
  connector X3 { pins 1 } at 500,300
  wire X2.1 -- X3.1 via 300,0, 300,0
  note N2 text { "two" }
}
"#;

#[test]
fn positions_in_the_layout_file_count_from_their_page() {
    let d = diagram(PAGES);
    let (state, _) = resolve(&d, None);
    let at = |s: &wl_layout::LayoutState, n: &str| s.node_pos(d.find_node(n).unwrap());
    let top = d.page_top(1);
    assert_eq!(at(&state, "X1"), Point::new(100.0, 100.0));
    assert_eq!(at(&state, "X2"), Point::new(100.0, 100.0 + top));
    assert!(state.notes[1].pos.y > top, "page two's note is on page two");

    let mut file = to_layout_file(&d, &state);
    assert_eq!(
        (file.nodes[&id("X2")].x, file.nodes[&id("X2")].y),
        (100.0, 100.0)
    );
    assert!(
        file.wires[&id("X2.1--X3.1")]
            .bends
            .iter()
            .all(|b| b[1] < top)
    );
    file.nodes.insert(id("X3"), Pos { x: 600.0, y: 200.0 });

    let (merged, report) = resolve(&d, Some(&file));
    assert_eq!(at(&merged, "X3"), Point::new(600.0, 200.0 + top));
    assert!(
        report.new.is_empty() && report.rerouted.is_empty(),
        "{report:?}"
    );
    // Saving again changes nothing.
    assert_eq!(to_layout_file(&d, &merged).nodes, file.nodes);
}

const LABELLED: &str = r#"
partdef fuse { size 60 x 20 pin 1 at 0,10 exit left pin 2 at 60,10 exit right }
connector X1 "ECU" { grid 2x3 pins A1..A3, B1..B3 exit right }
part F1: fuse
wire X1.A1 -- F1.1 [label="RD", label_at="0.25,0.75"]
wire X1.A2 -- F1.2 [label="BU"]
"#;

#[test]
fn saved_label_positions_beat_the_script_and_survive_rerouting() {
    let d = diagram(LABELLED);
    let mut file = LayoutFile::default();
    file.label_pos.insert(
        id("F1.1--X1.A1"),
        vec![
            None,
            Some(LabelPos {
                at: 0.4,
                flip: true,
            }),
        ],
    );
    // Survives the JSON round trip, and old files without the field still load.
    let json = file.to_json();
    assert!(json.contains("\"label_pos\""));
    assert!(!LayoutFile::default().to_json().contains("label_pos"));
    let file = LayoutFile::from_json(&json).unwrap();
    assert!(
        LayoutFile::from_json(r#"{ "schema": 1 }"#)
            .unwrap()
            .label_pos
            .is_empty()
    );

    let (state, report) = resolve(&d, Some(&file));
    assert!(report.stale.is_empty(), "{report:?}");
    let i = d
        .wires
        .iter()
        .position(|w| w.id.as_str() == "F1.1--X1.A1")
        .unwrap();
    assert_eq!(state.wires[i].labels, file.label_pos[&id("F1.1--X1.A1")]);

    // Saving the state again keeps the positions.
    assert_eq!(to_layout_file(&d, &state).label_pos, file.label_pos);

    // Moving a part changes the route, not the fraction the label is saved at.
    let mut moved = file.clone();
    moved.nodes.insert(id("F1"), Pos { x: 700.0, y: 500.0 });
    let (state2, _) = resolve(&d, Some(&moved));
    assert_ne!(state.wires[i].points, state2.wires[i].points);
    assert_eq!(state2.wires[i].labels, state.wires[i].labels);
}

#[test]
fn a_saved_label_for_a_missing_wire_is_stale() {
    let d = diagram(LABELLED);
    let mut file = LayoutFile::default();
    file.label_pos.insert(
        id("GONE--X.1"),
        vec![Some(LabelPos {
            at: 0.5,
            flip: false,
        })],
    );
    let (_, report) = resolve(&d, Some(&file));
    assert_eq!(report.stale, [id("GONE--X.1")]);
}

#[test]
fn old_position_based_splice_ids_are_read_as_stable_ones() {
    let d = diagram(RAIL);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    // A file saved before splice IDs were stable.
    let p = file.nodes.remove(&id("GND#@B.1")).unwrap();
    file.nodes.insert(id("GND#2"), Pos { x: 316.0, y: 400.0 });
    let _ = p;
    let (merged, report) = resolve(&d, Some(&file));
    assert_eq!(
        merged.node_pos(d.find_node("GND#@B.1").unwrap()),
        Point::new(316.0, 400.0)
    );
    assert!(report.stale.is_empty(), "{:?}", report.stale);
}

#[test]
fn inserting_a_splice_keeps_the_saved_position_of_the_others() {
    let d = diagram(RAIL);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    file.nodes
        .insert(id("GND#@C.1"), Pos { x: 516.0, y: 480.0 });
    let with_new = RAIL
        .replace("splice { B.1 }", "splice { B.1 } splice { D.1 }")
        .replace(
            "part C: tag at 500,100",
            "part C: tag at 500,100\npart D: tag at 700,100",
        );
    let d2 = diagram(&with_new);
    let (merged, report) = resolve(&d2, Some(&file));
    assert_eq!(
        merged.node_pos(d2.find_node("GND#@C.1").unwrap()),
        Point::new(516.0, 480.0)
    );
    assert!(report.stale.is_empty(), "{:?}", report.stale);
}

#[test]
fn layout_status_lists_orphans_unplaced_and_shadowed() {
    let d = diagram(BASE);
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    file.nodes.remove(&id("X2"));
    file.nodes.insert(id("GONE"), Pos { x: 8.0, y: 8.0 });
    let s = wl_layout::layout_status(&d, &file);
    assert_eq!(s.orphaned.len(), 1);
    assert_eq!(s.orphaned[0].id, id("GONE"));
    assert!(s.unplaced.contains(&id("X2")));
    assert!(!s.is_clean());

    let src = BASE.replace("part F1: fuse", "part F1: fuse at 400,400");
    let d2 = diagram(&src);
    let mut file = to_layout_file(&d2, &resolve(&d2, None).0);
    file.nodes.insert(id("F1"), Pos { x: 200.0, y: 8.0 });
    let s = wl_layout::layout_status(&d2, &file);
    assert_eq!(s.shadowed.len(), 1, "{:?}", s.shadowed);
    assert!(s.shadowed[0].contains("F1"));
}
