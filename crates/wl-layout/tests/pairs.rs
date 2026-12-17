//! Paired wires run beside each other; a bus is drawn from where its pins are.

use std::path::Path;

use wl_core::geom::Point;
use wl_core::loader::MemLoader;
use wl_core::{CompileOptions, compile};
use wl_layout::{LayoutFile, Pos, bus_geometry, resolve, to_layout_file};

const SCRIPT: &str = r#"
partdef two { size 80 x 40
  pin A at 0,8 exit left  pin B at 0,24 exit left
  pin C at 80,8 exit right pin D at 80,24 exit right
  pin U at 40,0 exit up }
part P: two at 80,80
part Q: two at 480,320
part R: two at 80,320
part S: two at 480,80
wire P.C -- Q.A pairs P.D -- Q.B
wire Q.D -- R.A pairs R.B -- Q.C
bus L1 { P.U, Q.U, S.U }
"#;

fn diagram() -> wl_core::ir::Diagram {
    let loader = MemLoader::new().with("t.wl", SCRIPT);
    let c = compile(Path::new("t.wl"), &loader, &CompileOptions::default());
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    c.diagram.unwrap()
}

fn pts(state: &wl_layout::LayoutState, i: usize) -> Vec<[f64; 2]> {
    state.wires[i].points.iter().map(|p| [p.x, p.y]).collect()
}

#[test]
fn a_pair_keeps_its_gap_through_every_bend() {
    let d = diagram();
    let (state, _) = resolve(&d, None);
    let first = pts(&state, 0);
    let second = pts(&state, 1);
    // The first wire is a Z with its vertical channel at x; the second is 8 px to the left
    // of it (above-left of the first run, as the second pin lies), and nests at the corners.
    assert_eq!(first.len(), 4, "{first:?}");
    assert_eq!(second.len(), 4, "{second:?}");
    let channel = first[1][0];
    assert_eq!(second[1][0], channel - 8.0, "{first:?} {second:?}");
    // A pair is never saved: only the first wire can be a hand-drawn route.
    let file = to_layout_file(&d, &state);
    assert!(file.wires.is_empty());
}

#[test]
fn the_second_wire_may_be_written_from_the_far_end() {
    let d = diagram();
    let (state, _) = resolve(&d, None);
    // Q.D -- R.A pairs R.B -- Q.C: the second starts where the first ends.
    let (first, second) = (pts(&state, 2), pts(&state, 3));
    assert_eq!(first.first().unwrap(), &[560.0, 344.0]);
    assert_eq!(first.last().unwrap(), &[80.0, 328.0]);
    assert_eq!(second.first().unwrap(), &[80.0, 344.0]);
    assert_eq!(second.last().unwrap(), &[560.0, 328.0]);
    assert_eq!(first.len(), second.len(), "{first:?} {second:?}");
    // Run backwards, the second is still beside the first: the same rows of bends, 8 px off.
    let (f, s) = (&first[1..first.len() - 1], &second[1..second.len() - 1]);
    for (a, b) in f.iter().zip(s.iter().rev()) {
        assert!(
            (a[0] - b[0]).abs() == 8.0 || (a[1] - b[1]).abs() == 8.0,
            "{first:?} {second:?}"
        );
    }
}

#[test]
fn a_saved_route_for_a_paired_wire_is_reported_and_ignored() {
    let d = diagram();
    let (state, _) = resolve(&d, None);
    let mut file = LayoutFile::default();
    file.nodes
        .insert(wl_core::ir::ElemId::new("P"), Pos { x: 80.0, y: 80.0 });
    file.wires.insert(
        d.wires[1].id.clone(),
        wl_layout::WireRoute {
            ends: ["P.D".into(), "Q.B".into()],
            bends: vec![[200.0, 0.0], [200.0, 0.0]],
        },
    );
    let (again, report) = resolve(&d, Some(&file));
    assert_eq!(report.rerouted, [d.wires[1].id.clone()]);
    assert_eq!(pts(&again, 1), pts(&state, 1));
    assert!(again.wires[1].manual.is_none());
}

#[test]
fn a_bus_runs_a_rail_over_its_pins() {
    let d = diagram();
    let (state, _) = resolve(&d, None);
    let g = bus_geometry(&d, &state, 0);
    // P.U, Q.U and S.U leave up from their parts' top edges at y 80, 320 and 80; the stub is
    // PIN_STUB long and the rail sits at the highest tip.
    let tip = g.rail[0].y;
    assert_eq!(g.rail[0].y, g.rail[1].y);
    assert!(tip < 80.0, "{tip}");
    assert_eq!(g.rail[0].x, 120.0);
    assert_eq!(g.rail[1].x, 520.0);
    assert_eq!(g.drops.len(), 3);
    assert_eq!(
        g.drops[1],
        [Point::new(520.0, 320.0), Point::new(520.0, tip)]
    );
    // S.U is at x 520, the same column as Q.U; P.U at 120 is the left end.
    assert!(g.joints.is_empty() || g.joints.iter().all(|j| j.x > 120.0 && j.x < 520.0));
}
