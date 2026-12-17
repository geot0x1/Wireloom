//! Readability warnings (docs/design.md §3, W0401–W0403).

use std::path::Path;

use wl_core::loader::MemLoader;
use wl_core::{CompileOptions, compile};
use wl_layout::resolve;
use wl_render::lint::{OFF_SHEET, OVERLAP, WIRE_THROUGH, lint};

const PARTS: &str = r#"
sheet 800x600
partdef box { size 80 x 40 pin L at 0,20 exit left pin R at 80,20 exit right }
"#;

/// The codes and messages of the warnings for `body`.
fn warnings(body: &str) -> Vec<(&'static str, String)> {
    let loader = MemLoader::new().with("d.wl", format!("{PARTS}{body}"));
    let c = compile(Path::new("d.wl"), &loader, &CompileOptions::default());
    assert!(!c.has_errors(), "{:#?}", c.diagnostics);
    let d = c.diagram.unwrap();
    let (state, _) = resolve(&d, None);
    lint(&d, &state)
        .into_iter()
        .map(|w| (w.code, w.message))
        .collect()
}

fn codes(body: &str) -> Vec<&'static str> {
    warnings(body).into_iter().map(|w| w.0).collect()
}

#[test]
fn a_clear_sheet_has_no_warnings() {
    let found =
        warnings("part A: box at 100,100\npart B: box at 500,100\nwire A.R -- B.L [color=RD]");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn boxes_on_top_of_each_other_are_reported() {
    let found = warnings("part A: box at 100,100\npart B: box at 140,120");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, OVERLAP);
    assert!(found[0].1.contains("`A` overlaps `B`"), "{}", found[0].1);
}

#[test]
fn boxes_that_only_touch_are_not_reported() {
    assert!(codes("part A: box at 100,100\npart B: box at 180,100").is_empty());
}

#[test]
fn a_wire_through_a_part_is_reported() {
    let found = warnings(
        "part A: box at 40,100\npart M: box at 300,100\npart B: box at 600,100\n\
         wire A.R -- B.L [color=RD, label=\"\"]",
    );
    assert!(
        found
            .iter()
            .any(|w| w.0 == WIRE_THROUGH && w.1.contains("runs through `M`")),
        "{found:?}"
    );
}

#[test]
fn a_thing_off_the_sheet_is_reported() {
    assert_eq!(codes("part A: box at 760,100"), [OFF_SHEET]);
}

#[test]
fn a_back_layer_outline_may_lie_under_anything() {
    let found = codes(
        "partdef frame { layer back size 400 x 300 }\npart F: frame at 40,40\n\
         part A: box at 100,100",
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_tag_is_measured_as_the_pill_it_is_drawn_on() {
    // The pill of A's label is wider than its text, so it reaches B, which the bare text would not.
    let plain = "part A: box [label=\"Inverter\"] at 100,100\npart B: box at 100,170";
    assert!(warnings(plain).is_empty());
    let found =
        warnings("part A: box [label=\"Inverter\", tag] at 100,100\npart B: box at 100,150");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].1.contains("the label of `A` overlaps `B`"),
        "{}",
        found[0].1
    );
    // A tag note is a box like any other.
    let found =
        warnings("part A: box at 100,100\nnote T tag [fill=#fff200] { \"Bulb\" } at 120,110");
    assert_eq!(codes_of(&found), [OVERLAP]);
}

fn codes_of(found: &[(&'static str, String)]) -> Vec<&'static str> {
    found.iter().map(|w| w.0).collect()
}

#[test]
fn the_banner_title_takes_the_top_of_every_sheet() {
    let banner = "title { title \"T\" style banner fill #1e5fb4 }\n";
    assert!(warnings(&format!("{banner}part A: box at 100,100")).is_empty());
    let found = warnings(&format!("{banner}part A: box at 100,40"));
    assert_eq!(codes_of(&found), [OVERLAP]);
    assert!(found[0].1.contains("the title banner"), "{}", found[0].1);
    // The ordinary title block sits at the bottom right and leaves the top free.
    assert!(warnings("title { title \"T\" }\npart A: box at 100,40").is_empty());
}

#[test]
fn wires_hop_only_over_wires_of_other_nets() {
    let src = r#"
        sheet 800x600
        partdef box { size 40 x 24 pin L at 0,12 exit left pin R at 40,12 exit right }
        part A: box at 100,100
        part B: box at 300,200
        part C: box at 100,160
        part D: box at 400,160
        wire A.R -- B.L [color=RD]
        wire C.R -- D.L [color=BU]
    "#;
    let hops_of = |script: &str| {
        let loader = MemLoader::new().with("d.wl", script);
        let c = compile(Path::new("d.wl"), &loader, &CompileOptions::default());
        assert!(!c.has_errors(), "{:#?}", c.diagnostics);
        let d = c.diagram.unwrap();
        let (state, _) = resolve(&d, None);
        let hops = wl_render::decor::wire_hops(&d, &state);
        let paths: Vec<Option<String>> = d
            .wires
            .iter()
            .zip(&state.wires)
            .zip(&hops)
            .map(|((w, r), h)| wl_render::svg::wire_path(&d, w, &r.points, h))
            .collect();
        (hops, paths)
    };
    let (hops, paths) = hops_of(src);
    // The Z of the first wire has its channel at x 220; the blue wire at y 172 runs across it.
    assert!(hops[0].iter().all(Vec::is_empty), "vertical runs never hop");
    assert_eq!(
        hops[1].iter().flatten().copied().collect::<Vec<_>>(),
        [220.0]
    );
    assert_eq!(paths, [None, None], "plain sheets keep their polylines");
    let (_, paths) = hops_of(&format!("wire_crossings hop\n{src}"));
    let blue = paths[1].as_ref().expect("a hopping wire is a path");
    assert!(blue.contains("L216,172A4 4 0 0 1 224,172"), "{blue}");
    // Wires of one net cross at a splice, not over each other.
    let (hops, _) = hops_of(&src.replace(
        "wire C.R -- D.L [color=BU]",
        "wire C.R -- D.L [color=RD]\nnet SAME { A.R, C.R }",
    ));
    assert!(hops.iter().flatten().all(Vec::is_empty));
}
