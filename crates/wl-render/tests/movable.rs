//! The viewer is how a person corrects what the compiler placed badly, so it must stay possible to
//! move every item the compiler positions (docs/design.md §0, "The person has the last word").
//!
//! These tests fail when a new kind of element is drawn without a decision about it. Either make
//! it movable (an entry in the layout file, a drag in `viewer.js`), or list it in `DERIVED_CLASSES`
//! with the reason it needs no position of its own.

use std::path::Path;

use wl_core::ir::Diagram;
use wl_core::loader::MemLoader;
use wl_core::{CompileOptions, compile};
use wl_layout::{LayoutFile, Pos, resolve, to_layout_file};
use wl_render::svg::esc;
use wl_render::{Backend, HtmlBackend, RenderInput, RenderOptions};

const VIEWER_JS: &str = include_str!("../viewer/viewer.js");

/// Classes of elements the person drags. Each is saved in the layout file.
const MOVABLE_CLASSES: &[&str] = &["node", "note"];

/// Elements with a `data-id` that have no position of their own, and where they come from.
const DERIVED_CLASSES: &[(&str, &str)] = &[
    ("wire", "drawn between its pins, follows the parts"),
    ("frame", "drawn around its members, follows them"),
    ("bus", "drawn from its pins, follows them"),
];

const SCRIPT: &str = r#"
sheet A4 landscape
title { title "Movable" version "1" }
partdef relay { size 60 x 60 pin A1 at 32,0 exit up pin A2 at 32,60 exit down pin 11 at 0,32 exit left pin 14 at 60,32 exit right }
connector X1 "ECU" { grid 2x2 pins A1..A2, B1..B2 exit right }
connector X2 { style face grid 2x2 pins 1..4 view rear side 1 left, 2 up, 3 right key top }
part K1: relay
part K2: relay
part K3: relay
wire X1.A1 -- K1.11
wire X1.A2 -- end "24V"
cable C1 "Cable" { #1 X1.B1 -- K2.11 }
block BL "Block" { top IN right OUT }
wire BL.OUT -- K3.11
net RAIL { splice { K1.14 } splice { K2.14 } splice { K3.14 } }
bus UP { K1.A1, K2.A1 }
frame FR "Region" { X1, K1 }
note N1 boxed { "boxed" }
note N2 warning { "careful" }
legend LG [title="Wires"] { }
table T { "A" | "B" ; "1" | "2" }
"#;

struct Tag {
    class: String,
    id: String,
    translate: Option<(f64, f64)>,
}

fn compile_script() -> Diagram {
    let loader = MemLoader::new().with("t.wl", SCRIPT);
    let compiled = compile(Path::new("t.wl"), &loader, &CompileOptions::default());
    assert!(!compiled.has_errors(), "{:#?}", compiled.diagnostics);
    compiled.diagram.unwrap()
}

fn render(d: &Diagram, saved: Option<&LayoutFile>) -> String {
    let (state, _) = resolve(d, saved);
    let opts = RenderOptions {
        layout_file_name: "t.layout.json".into(),
        fallback_title: "t".into(),
    };
    let input = RenderInput {
        diagram: d,
        layout: &state,
        opts: &opts,
    };
    let mut out = Vec::new();
    HtmlBackend.render(&input, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let len = tag[start..].find('"')?;
    Some(tag[start..start + len].to_string())
}

fn parse_translate(value: &str) -> Option<(f64, f64)> {
    let inner = value.strip_prefix("translate(")?.strip_suffix(')')?;
    let (x, y) = inner.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

fn tags_with_data_id(html: &str) -> Vec<Tag> {
    html.match_indices(" data-id=\"")
        .filter_map(|(at, _)| {
            let open = html[..at].rfind('<')?;
            let close = at + html[at..].find('>')?;
            let tag = &html[open..close];
            Some(Tag {
                class: attribute(tag, "class")?,
                id: attribute(tag, "data-id")?,
                translate: attribute(tag, "transform").and_then(|t| parse_translate(&t)),
            })
        })
        .collect()
}

fn first_class(tag: &Tag) -> &str {
    tag.class.split_whitespace().next().unwrap_or("")
}

fn find<'a>(tags: &'a [Tag], class: &str, id: &str) -> &'a Tag {
    tags.iter()
        .find(|t| first_class(t) == class && t.id == esc(id))
        .unwrap_or_else(|| panic!("no `{class}` element drawn for `{id}`"))
}

#[test]
fn every_identified_element_is_movable_or_declared_derived() {
    let d = compile_script();
    for tag in tags_with_data_id(&render(&d, None)) {
        let class = first_class(&tag);
        let known =
            MOVABLE_CLASSES.contains(&class) || DERIVED_CLASSES.iter().any(|(c, _)| *c == class);
        assert!(
            known,
            "`{}` is drawn as a `{class}` element that is neither movable nor declared derived. \
             A person must be able to move whatever the compiler places: add it to the layout file \
             and viewer.js, or list it in DERIVED_CLASSES with the reason.",
            tag.id
        );
    }
}

#[test]
fn every_node_and_note_is_drawn_where_the_saved_layout_puts_it() {
    let d = compile_script();
    let (state, _) = resolve(&d, None);
    let mut saved = to_layout_file(&d, &state);
    let nudge = |p: &mut Pos| {
        p.x += 44.0;
        p.y += 28.0;
    };
    saved.nodes.values_mut().for_each(nudge);
    saved.notes.values_mut().for_each(nudge);

    let tags = tags_with_data_id(&render(&d, Some(&saved)));
    assert!(!saved.nodes.is_empty() && !saved.notes.is_empty());
    for (id, pos) in &saved.nodes {
        let tag = find(&tags, "node", id.as_str());
        assert_eq!(tag.translate, Some((pos.x, pos.y)), "node `{id}`");
    }
    for (id, pos) in &saved.notes {
        let tag = find(&tags, "note", id.as_str());
        assert_eq!(tag.translate, Some((pos.x, pos.y)), "note `{id}`");
    }
}

#[test]
fn the_title_block_is_drawn_where_the_saved_layout_puts_it() {
    let d = compile_script();
    let (state, _) = resolve(&d, None);
    let mut saved = to_layout_file(&d, &state);
    let moved = Pos { x: 628.0, y: 400.0 };
    saved.title_block = Some(moved);

    let html = render(&d, Some(&saved));
    let start = html.find("id=\"wl-title\"").expect("title block is drawn");
    let tag = &html[html[..start].rfind('<').unwrap()..start + html[start..].find('>').unwrap()];
    let at = attribute(tag, "transform").and_then(|t| parse_translate(&t));
    assert_eq!(at, Some((moved.x, moved.y)));
}

#[test]
fn the_viewer_drags_and_saves_every_movable_kind() {
    for class in MOVABLE_CLASSES {
        let selector = format!(".{class}");
        assert!(
            VIEWER_JS.contains(&format!("closest(\"{}, ", selector))
                || VIEWER_JS.contains(&format!(", {selector}")),
            "viewer.js no longer starts a drag on `{selector}`"
        );
    }
    assert!(
        VIEWER_JS.contains(".title-block"),
        "the title block is no longer draggable"
    );
    for key in ["nodes:", "notes:", "title_block"] {
        assert!(
            VIEWER_JS.contains(key),
            "layoutJson() in viewer.js no longer writes `{key}`"
        );
    }
}
