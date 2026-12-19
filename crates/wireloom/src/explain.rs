//! Long-form help for every diagnostic code, shown by `wireloom explain <CODE>`.
//!
//! `tests/diagnostics.rs` fails if a code used anywhere in the compiler is missing here, or has no
//! fixture in `tests/fixtures/diag/`.

pub struct Entry {
    pub code: &'static str,
    pub title: &'static str,
    pub text: &'static str,
}

pub fn lookup(code: &str) -> Option<&'static Entry> {
    let code = code.to_ascii_uppercase();
    ENTRIES.iter().find(|e| e.code == code)
}

/// Prefix of `code`: `E` is an error, `W` a warning, `N` a note.
pub fn severity_word(code: &str) -> &'static str {
    match code.as_bytes().first() {
        Some(b'E') => "error",
        Some(b'W') => "warning",
        _ => "note",
    }
}

pub fn render(e: &Entry) -> String {
    format!(
        "{} ({}): {}\n\n{}\n",
        e.code,
        severity_word(e.code),
        e.title,
        e.text.trim()
    )
}

pub const ENTRIES: &[Entry] = &[
    Entry {
        code: "E0001",
        title: "Syntax error",
        text: "The script does not follow the .wl grammar at the marked token.\n\n\
Usual causes: a missing `}` or `\"`, a keyword in the wrong place, or an attribute list `[...]` \
that is not closed. Look at the token the label points to and the line before it.\n\n\
Example:\n  wire X1.1 -- F1.1 [color=RD\n  (the `]` is missing)",
    },
    Entry {
        code: "E0010",
        title: "Expansion error",
        text: "The first pass that expands `let`, `repeat`, `${expr}` and wire ranges failed, so the \
script was never parsed.\n\n\
Usual causes: an undefined `let` name, a bad expression inside `${..}`, or a `repeat` range that \
is not a pair of integers. Run `wireloom expand sheet.wl` to see the script after expansion.\n\n\
Example:\n  part B$q: bulb\n  (`q` is not defined)",
    },
    Entry {
        code: "E0101",
        title: "Duplicate ID",
        text: "Nodes, wires and nets share one ID namespace, and partdefs, modules and pins have \
their own. Two items were given the same name.\n\n\
Fix: rename one of them. The secondary label shows the first definition. Keep the old ID on the \
item that people have already arranged, so the saved layout still finds it.",
    },
    Entry {
        code: "E0102",
        title: "Unknown component in a pin reference",
        text: "A wire, net or bus refers to `ID.pin` but no connector, part or module instance has \
that ID.\n\n\
Fix: check the spelling (the JSON output carries a `suggestion` when a close name exists), or \
declare the component. Inside a module only the module's own pieces are visible.",
    },
    Entry {
        code: "E0103",
        title: "Unknown pin",
        text: "The component exists but has no pin with this name. The label lists the pins it has.\n\n\
Fix: use one of them. Run `wireloom parts <file>` to see the pins of every partdef. The \
`suggestion` in `check --json` is the closest pin by edit distance, preferring the nearest \
number (`B6` suggests `B5`).",
    },
    Entry {
        code: "E0104",
        title: "Unknown partdef",
        text: "`part ID: name` uses a partdef that is neither defined in this file nor imported.\n\n\
Fix: correct the name, add the `import \"lib.wlib\"` line, or pass the folder with `--lib`. \
`wireloom parts` lists what is available.",
    },
    Entry {
        code: "E0105",
        title: "Malformed pin range",
        text: "A range such as `A1..A5` needs the same prefix on both ends, ascending numbers and a \
numeric tail.\n\nValid: `1..6`, `A1..A5`. Invalid: `A1..B5`, `5..1`, `A..C`.",
    },
    Entry {
        code: "E0106",
        title: "Pin count does not match the grid",
        text: "A connector's `grid RxC` has R times C cells, counting `-` holes as empty, and the \
`pins` list must supply exactly that many (holes excluded).\n\n\
Fix: change the grid, or add or remove pins.",
    },
    Entry {
        code: "E0107",
        title: "Duplicate pin",
        text: "The same pin name appears twice in one connector or partdef, so a wire could not say \
which one it means.\n\nFix: rename or remove one.",
    },
    Entry {
        code: "E0108",
        title: "Unknown or malformed colour",
        text: "Wire colours are `BK BN RD OG YE GN BU VT GY WH PK TQ`, `GNYE`, a stripe such as \
`RD/WH`, or `#rrggbb`.\n\nFix: use one of those forms.",
    },
    Entry {
        code: "E0109",
        title: "Import or SVG file not found",
        text: "An `import` or `svg` path could not be read. Imports are looked up beside the \
importing file, then in each `--lib` folder, then `$WIRELOOM_LIB`, then `./lib`. SVG paths are \
relative to the file that names them.\n\nFix: check the path or add `--lib <dir>`.",
    },
    Entry {
        code: "E0110",
        title: "Net with fewer than 2 members",
        text: "A net or `splice` joins pins; with one member (or none) there is nothing to join.\n\n\
Fix: add the other pin, or delete the net.",
    },
    Entry {
        code: "E0111",
        title: "Short circuit",
        text: "One pin was put in two differently named nets, or a wire joins two named nets. That \
would connect them electrically.\n\nFix: remove the wire or pin from one net. If the join is \
intended, merge the nets into one name.",
    },
    Entry {
        code: "E0112",
        title: "Item not allowed in a library file",
        text: "A `.wlib` library may contain `import`, `partdef`, `connector` and `module` only. Sheets, parts, \
wires and the like belong in the script.\n\nFix: move the item into the `.wl` file.",
    },
    Entry {
        code: "E0113",
        title: "Invalid attribute, property or value",
        text: "An attribute, property or value is unknown for this item, out of range, or of the \
wrong kind (a bus with fewer than 2 pins, a wire with no real pin, a width outside 0.5 to 24, \
and so on). The message names the problem and the allowed choices.\n\nFix: use one of the \
listed names or values; docs/authoring.md has a table of the items and their attributes.",
    },
    Entry {
        code: "E0114",
        title: "Unknown module",
        text: "`use ID: name` names a module that is not defined or imported.\n\n\
Fix: correct the name (a `suggestion` is given for a close one), or `import` the library.",
    },
    Entry {
        code: "E0115",
        title: "A module uses itself",
        text: "A module placed itself, directly or through other modules, which would nest forever.\n\n\
Fix: break the cycle.",
    },
    Entry {
        code: "E0116",
        title: "A wire or frame spans two pages",
        text: "Wires and frames live on one sheet. Their ends or members are on different `page` \
blocks.\n\nFix: put both ends on the same page, or end the wire with `end \"label\"` on each page.",
    },
    Entry {
        code: "W0201",
        title: "Pin anchor outside the partdef box",
        text: "A `pin ... at x,y` lies outside the part's `size`, so wires would start in empty \
space.\n\nFix: move the pin inside, or enlarge `size`.",
    },
    Entry {
        code: "W0202",
        title: "Duplicate wire or repeated pin",
        text: "Two wires join the same two pins, or one pin is listed twice in a net. The second is \
redundant.\n\nFix: remove it.",
    },
    Entry {
        code: "W0203",
        title: "Position off the 4 px grid",
        text: "A partdef pin, `at` or `via` is not a multiple of 4 px, so wires to it cannot run \
straight.\n\nFix: round it to a multiple of 4.",
    },
    Entry {
        code: "W0204",
        title: "Legend with nothing to list",
        text: "A `legend` with an empty body lists the colours of the wires on its sheet, and there \
are none.\n\nFix: add wires with colours, give the legend entries, or remove it.",
    },
    Entry {
        code: "W0205",
        title: "Pins with no wire",
        text: "A connector, part, block or module instance has pins that no wire, net, cable or bus \
reaches. Only `check` reports this, once for each component. For a module instance it looks at the \
ports.\n\n\
Fix: add the missing wire. If the pins are meant to stay open, list them:\n  \
unused X1.3, X1.5..8\n  unused U1   (every pin of U1)",
    },
    Entry {
        code: "N0301",
        title: "Saved layout overrides a script position",
        text: "A person arranged this element in the viewer and the saved layout wins over your \
`at`, `via` or `label_at`. Your value has no effect.\n\n\
Leave it. If the element must move, tell the user which one and why. Never edit the \
`.layout.json` file.",
    },
    Entry {
        code: "W0302",
        title: "Build would drop a saved position or route",
        text: "The saved layout holds a position, hand-drawn route or label position for something \
the script no longer has (an ID or a wire end was renamed or removed). Building would lose it. \
With `--deny-layout-loss` this is an error.\n\n\
Fix: keep the old IDs and wire ends. Otherwise tell the user which elements to arrange again \
before you build.",
    },
    Entry {
        code: "W0401",
        title: "Two boxes or labels overlap",
        text: "Two things on the drawn sheet overlap (sizes of text are estimated).\n\n\
Fix: move one with `at`, or a label with `label_at`.",
    },
    Entry {
        code: "W0402",
        title: "A wire runs through a box or a label",
        text: "Fix: move the box, or route the wire with `via`.",
    },
    Entry {
        code: "W0403",
        title: "Something is partly off its sheet",
        text: "Fix: move it, or use a larger `sheet`.",
    },
];
