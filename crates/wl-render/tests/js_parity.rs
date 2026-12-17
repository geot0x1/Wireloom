//! The viewer re-routes wires in JavaScript while you drag. Its router must agree exactly with
//! `wl-layout`'s, or wires would jump on the first interaction. This runs viewer.js under Node and
//! compares every route. Skipped (with a notice) when `node` is not installed.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use wl_core::loader::MemLoader;
use wl_core::{CompileOptions, compile};
use wl_layout::{LabelPos, LayoutFile, Pos, WireRoute, resolve, to_layout_file};

const SCRIPT: &str = r#"
partdef sensor { size 90 x 60 pin V+ at 0,12 exit left pin OUT at 0,30 exit left pin 0V at 0,48 exit left }
partdef fuse { size 60 x 20 pin 1 at 0,10 exit left pin 2 at 60,10 exit right }
partdef relay { size 60 x 60 pin A1 at 30,0 exit up pin A2 at 30,60 exit down pin 11 at 0,30 exit left pin 14 at 60,30 exit right }
connector X1 "ECU" { grid 2x5 pins A1..A5, B1..B5 exit right }
connector X2 "Plug" { grid 2x3 pins 1..6 exit both view rear }
connector X3 { style face grid 2x2 pins 1..4 view rear side 1 left, 2 up, 3 right key top }
wire X3.1 -- F1.2
wire X3.3 -- K1.11 [label="L", label_at="0.2,0.8"]
wire X3.4 -- B2.0V [label="M", color=BU]
part F1: fuse
part K1: relay
part B1: sensor
part B2: sensor
wire X1.A1 -- F1.1 [color=RD]
wire X1.A3 -- K1.A1
wire X1.B1 -- end "24V DC"
wire W9: end "GND" -- X1.B2
wire K1.A2 -- end "UP"
cable C1 "Cable 2x0.5" { #1 X1.A4 -- B1.V+ [color=BK..RD] #2 X1.A5 -- end "x" }
cable C2 [rotate=90] { #1 X1.B2 -- K1.14 }
block BL "Block" { top "24V DC" left IN }
wire BL."24V DC" -- K1.11 [corner=round, arrow=end]
wire BL.right -- B2.V+ [corner=curve, line=dashed, width=1]
frame FR "Region" { X1, K1, C1 }
frame OUTER [title=bottom, pad=8] { FR, B1 }
note NA boxed [attach=OUTER, leader=dashed] { "outer" } at 900,40
note NB text [attach=K1, leader] { "relay" } at 40,900
net RAIL { splice { F1.1 end "G" } splice { K1.11 } splice { B2.OUT } }
wire K1.A2 -- X2.5
wire K1.14 -- X2.6
wire X1.B4 -- X2.3 [color=BU]
wire X1.B5 -- X2.4 [color=VT]
wire X2.3 -- B1.OUT
wire X2.4 -- B2.OUT
net P24 [color=RD] { X3.2, X2.1, B1.V+, B2.V+ }
net GND [color=BK] { X1.A2, X2.2, B1.0V, B2.0V, X3.4 }
wire_crossings hop
part S3: sensor
part S4: sensor
wire S3.V+ -- S4.V+ [color=RD] pairs S3.OUT -- S4.OUT [color=BK]
part R2: relay
part R3: relay
wire R2.14 -- R3.11 [color=RD, gap=12] pairs R3.A1 -- R2.A2 [color=BK]
part M1: fuse
part M2: fuse
part M3: fuse
bus BUS1 [color=RD, label="L1"] { M1.1, M2.1, M3.1 }
part Q1: relay
part Q2: relay
bus UP { Q1.A1, Q2.A1 }
part H1: fuse at 1200,60
part H2: fuse at 1400,160
part H3: fuse at 1200,120
part H4: fuse at 1500,120
wire H1.2 -- H2.1 [color=BU]
wire H3.2 -- H4.1 [color=GN, corner=round]
"#;

const RUNNER: &str = r#"
const R = require(process.argv[1]);
let input = "";
process.stdin.on("data", (c) => (input += c));
process.stdin.on("end", () => {
  const m = JSON.parse(input);
  const routes = m.wires.map((w) => R.routeWire(m.nodes, w, m.wires).points);
  const hops = m.hop ? R.wireHops(m, routes) : [];
  const out = m.wires.map((w, i) => {
    const points = routes[i];
    const spots = Array.from({ length: (w.labelAt || [0]).length }, (_, k) => R.labelSpot(points, w, k));
    return { points, path: w.r !== undefined ? R.pathData(points, w.r, hops[i]) : "", spots };
  });
  const buses = (m.buses || []).map((b) => {
    const g = R.busGeometry(m.nodes, b);
    return { path: R.busPath(g), joints: g.joints, label: [g.label[0][0], g.label[0][1]], anchor: g.label[1] };
  });
  process.stdout.write(JSON.stringify({ wires: out, buses, frames: R.frameRects(m), leaders: R.leaderEnds(m) }));
});
"#;

fn node_available() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[derive(serde::Deserialize)]
struct JsRoute {
    points: Vec<[f64; 2]>,
    path: String,
    spots: Vec<Option<JsSpot>>,
}

#[derive(serde::Deserialize)]
struct JsSpot {
    x: f64,
    y: f64,
    horizontal: bool,
    flip: bool,
}

#[derive(serde::Deserialize)]
struct JsBus {
    path: String,
    joints: Vec<bool>,
    label: [f64; 2],
    anchor: String,
}

#[derive(serde::Deserialize)]
struct JsOutput {
    wires: Vec<JsRoute>,
    buses: Vec<JsBus>,
    frames: Vec<[f64; 4]>,
    leaders: Vec<[f64; 4]>,
}

fn js_routes(model_json: &str) -> JsOutput {
    let viewer = Path::new(env!("CARGO_MANIFEST_DIR")).join("viewer/viewer.js");
    let mut child = Command::new("node")
        .args(["-e", RUNNER, viewer.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn node");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(model_json.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("node output is JSON")
}

fn assert_parity(d: &wl_core::ir::Diagram, saved: Option<&LayoutFile>) {
    let (state, _) = resolve(d, saved);
    let js = js_routes(&wl_render::model_json(d, &state, "t.layout.json"));
    let frames: Vec<[f64; 4]> = wl_render::decor::frame_rects(d, &state)
        .iter()
        .map(|r| [r.x, r.y, r.w, r.h])
        .collect();
    assert_eq!(frames, js.frames);
    let leaders: Vec<[f64; 4]> = wl_render::decor::leader_ends(d, &state)
        .iter()
        .map(|(_, [a, b])| [a.x, a.y, b.x, b.y])
        .collect();
    assert_eq!(leaders.len(), 2);
    for (a, b) in leaders.iter().flatten().zip(js.leaders.iter().flatten()) {
        assert!((a - b).abs() < 1e-6, "{leaders:?} {:?}", js.leaders);
    }
    assert_eq!(js.buses.len(), d.buses.len());
    for (i, j) in js.buses.iter().enumerate() {
        let g = wl_layout::bus_geometry(d, &state, i);
        assert_eq!(wl_render::svg::bus_path(&g), j.path, "bus {i}");
        assert_eq!(g.label.0.x, j.label[0]);
        assert_eq!(g.label.0.y, j.label[1]);
        assert_eq!(g.label.1, j.anchor);
        let joints: Vec<bool> = g.drops.iter().map(|d| g.joints.contains(&d[1])).collect();
        assert_eq!(joints, j.joints, "bus {i} joints");
    }
    let hops = wl_render::decor::wire_hops(d, &state);
    let js = js.wires;
    assert_eq!(js.len(), d.wires.len());
    for (i, ((w, r), j)) in d.wires.iter().zip(&state.wires).zip(&js).enumerate() {
        let rust: Vec<[f64; 2]> = r.points.iter().map(|p| [p.x, p.y]).collect();
        assert_eq!(
            rust, j.points,
            "route of `{}` differs between Rust and JS",
            w.id
        );
        let hops = if d.hop { hops[i].as_slice() } else { &[] };
        let path = wl_render::svg::wire_path(d, w, &r.points, hops).unwrap_or_default();
        assert_eq!(
            path, j.path,
            "rounding of `{}` differs between Rust and JS",
            w.id
        );
        // Where the labels go, including saved positions on either side of the wire.
        let rust_spots = wl_render::svg::wire_label_spots(d, w, r);
        for (k, (p, horizontal, flip, _)) in rust_spots.iter().enumerate() {
            let s = j.spots[k].as_ref().expect("JS places the label too");
            assert!(
                (s.x - p.x).abs() < 1e-9 && (s.y - p.y).abs() < 1e-9,
                "label {k} of `{}` differs between Rust and JS",
                w.id
            );
            assert_eq!((s.horizontal, s.flip), (*horizontal, *flip), "`{}`", w.id);
        }
    }
}

#[test]
fn rust_and_js_routers_agree() {
    if !node_available() {
        eprintln!("skipping js_parity: `node` not found");
        return;
    }
    let loader = MemLoader::new().with("t.wl", SCRIPT);
    let c = compile(Path::new("t.wl"), &loader, &CompileOptions::default());
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();

    // Automatic layout.
    assert_parity(&d, None);

    // Moved nodes (anchors of X2 switch sides) plus hand-drawn routes that must be re-snapped.
    let (state, _) = resolve(&d, None);
    let mut file = to_layout_file(&d, &state);
    let x2 = file.nodes.get_mut(&wl_core::ir::ElemId::new("X2")).unwrap();
    *x2 = Pos {
        x: x2.x - 500.0,
        y: x2.y + 230.0,
    };
    file.nodes
        .insert(wl_core::ir::ElemId::new("K1"), Pos { x: 900.0, y: 700.0 });
    file.wires.insert(
        wl_core::ir::ElemId::new("X1.B4--X2.3"),
        WireRoute {
            ends: ["X1.B4".into(), "X2.3".into()],
            bends: vec![[600.0, 0.0], [600.0, 0.0]],
        },
    );
    file.wires.insert(
        wl_core::ir::ElemId::new("F1.1--X1.A1"),
        WireRoute {
            ends: ["X1.A1".into(), "F1.1".into()],
            bends: vec![[300.0, 0.0], [300.0, 40.0], [250.0, 40.0], [250.0, 0.0]],
        },
    );
    assert_parity(&d, Some(&file));

    // Saved label positions: the second label of a `label_at` wire, an automatic one, and one
    // on the far side of a wire; the route of the first changes with the moved nodes.
    file.label_pos.insert(
        wl_core::ir::ElemId::new("K1.11--X3.3"),
        vec![
            None,
            Some(LabelPos {
                at: 0.45,
                flip: true,
            }),
        ],
    );
    file.label_pos.insert(
        wl_core::ir::ElemId::new("B2.0V--X3.4"),
        vec![Some(LabelPos {
            at: 0.6,
            flip: true,
        })],
    );
    assert_parity(&d, Some(&file));
    let (state, _) = resolve(&d, Some(&file));
    let i = d
        .wires
        .iter()
        .position(|w| w.id.as_str() == "B2.0V--X3.4")
        .unwrap();
    let spots = wl_render::svg::wire_label_spots(&d, &d.wires[i], &state.wires[i]);
    assert!(spots.len() == 1 && spots[0].2, "{spots:?}");
}
