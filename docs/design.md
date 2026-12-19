# Wireloom — Design

Wireloom compiles a declarative wiring DSL (`.wl`) into interactive electrical wiring and
installation diagrams (automotive/industrial harness style).

The core idea is to keep **electrical connectivity** and **visual geometry** apart:

- The **script** says what exists and what connects to what: connectors, parts, wires, spliced nets,
  notes and the title block.
- The **layout** says where things are drawn. It starts as an automatic layout, is edited by hand in
  the generated HTML, and is saved as a sidecar `<stem>.layout.json`.
- When you recompile with a layout file present, the compiler **merges** it. Your manual placement
  and routes are kept. New or changed connections are placed and routed automatically.

### The person has the last word

The compiler will sometimes put something in the wrong place, and the HTML viewer is where a person
fixes it. This is a core feature, not a convenience. Compiler features, including automation, may
grow freely; the viewer stays a small input surface for people (position and look of items), and the
compiler never needs a person to edit the script or the layout file to fix a placement.

Rules for any change:

1. **Every item the compiler positions is movable.** Connectors, parts, splices, cables, blocks,
   notes, legends, tables and the title block can be dragged and are saved in `.layout.json`
   (§5.1). A new kind of item gets a drag and a layout entry in the same change.
2. **A saved position always wins** over `at`, over automatic placement and over any new
   algorithm (§5.2). Better auto layout only changes what a sheet looks like before a person has
   arranged it.
3. **Derived things need no position of their own**: wires, frames, buses, leader lines and the
   second wire of a pair are drawn from the items they belong to, so they follow when those move.
   Declare each such kind in `DERIVED_CLASSES` in `wl-render/tests/movable.rs`, with the reason.
4. **Known exception:** the banner title (§2.17) is fixed at the top of the sheet.
5. **Keep the viewer thin.** Placement logic, checks and generation go in the compiler; the viewer
   only moves things, re-draws what follows them, and saves. Do not make a sheet depend on viewer
   state that `layoutJson()` does not write.

`wl-render/tests/movable.rs` enforces 1 and 3: it fails when an element is drawn that is neither
movable nor declared derived, when a saved position is not drawn where it says, and when
`viewer.js` stops dragging or saving a movable kind.

Status: Milestone 1 is implemented. Acceptance is covered by tests (§8).

---

## 1. Workspace and module boundaries

```
Wireloom/
├─ Cargo.toml                 # [workspace], shared deps, lints
├─ crates/
│  ├─ wl-syntax/              # SourceMap, Span, Diagnostic, parser (chumsky), AST
│  ├─ wl-core/                # IR types, AST→IR lowering, imports, name resolution, ERC
│  ├─ wl-layout/              # .layout.json schema, merge, initial placement, orthogonal router
│  ├─ wl-render/              # Backend trait, SVG writer, HtmlBackend (+ embedded viewer)
│  └─ wireloom/               # CLI binary (clap): file I/O, ariadne reporting
├─ crates/wl-render/viewer/   # viewer.js + viewer.css, embedded with include_str!
└─ docs/design.md
```

Rules:

- Dependencies run one way: `wl-syntax ← wl-core ← wl-layout ← wl-render ← wireloom`.
- **Only the CLI touches the filesystem.** `wl-core` reads imports and SVG files through a
  `SourceLoader` trait. Tests use an in-memory loader. A future LSP or WASM host can supply its own.
- **ariadne is used only by the CLI.** The library crates produce a neutral
  `Diagnostic { severity, code, message, labels, notes, help }` with byte-offset spans. That leaves
  room for JSON diagnostics or an LSP later.
- The AST never leaves `wl-core`. Layout and render code see only the validated IR, where every
  reference is a typed index that has already been resolved.
- **Rust emits the SVG.** The JS viewer only changes attributes on elements that already exist. So the
  HTML and the future static-SVG backend share one SVG writer, and the page still prints with JS off.

---

## 2. DSL

### 2.1 Conventions

- `{ … }` is a body of `key value` entries. Whitespace and newlines do not matter.
- `[k=v, …]` is a list of inline attributes.
- `X1.A3` is a pin reference.
- `--` is a wire.
- `//` starts a line comment.
- Strings are UTF-8. `"""…"""` is a multi-line string. Its common indentation is removed, along with
  the blank first and last lines.
- Pin names match `[A-Za-z0-9_+]+`, or any quoted string (`S1."V-"`). `B1.0V` is one pin reference,
  not a float.
- Ranges such as `A1..A5`, `IN1..IN4` and `1..6` need the same prefix on both sides and an ascending
  numeric suffix.
- Colours are IEC 60757 codes (`BK BN RD OG YE GN BU VT GY WH PK TQ`), `GNYE`, `BASE/STRIPE`
  combinations such as `RD/WH`, or `#rrggbb`.

### 2.2 Items

```
item      = import | sheet | view | theme | wire_labels | wire_crossings | title | connector | partdef | module | use | part | wire | net | cable | block | image | frame | table | show | page | note | bus | legend | unused
import    = "import" STRING ("as" ID)?
module    = "module" ID "{" (connector | part | use | wire | net | note | port)* "}"
use       = "use" ID ":" NAME ("at" NUM "," NUM)?
port      = "port" PIN "=" pinref                        // only inside a module
sheet     = "sheet" (("Letter"|"A4"|"A3"|"A2"|"A1") ("landscape"|"portrait")? | NUM "x" NUM) attrs?
                                                         // [background=COLOUR, style=standard|blueprint|dark|mono]; §2.17
wire_crossings = "wire_crossings" ("hop"|"plain")        // §2.17
view      = "connector_view" ("mating"|"rear")           // diagram-wide default
theme     = "theme" ("standard"|"installer")
wire_labels = "wire_labels" (("colour"|"color") ("el"|"en") | "rotated")   // §2.5
title     = "title" "{" (KEY value)* "}"                  // title subtitle customer logo style version date page author status
connector = "connector" ID STRING? "{" conn_entry* "}"
conn_entry= "grid" INT "x" INT | "pins" pinlist | "fill" ("rows"|"columns")
          | "exit" ("left"|"right"|"both")
          | "view" ("mating"|"rear") | "label" (PIN STRING) ("," PIN STRING)*
          | "style" ("list"|"face"|"pads"|"terminal")
            | "shell" ("box"|"trapezoid") | "cell" NUM "x" NUM | "side" PIN DIR ("," PIN DIR)*
          | "key" ("top"|"bottom") | "labels" ("auto"|"outside"|"beside")
pinlist   = pinitem ("," pinitem)*        pinitem = PIN (".." PIN)? | "-"
partdef   = "partdef" ID "{" ("svg" STRING | "layer" ("back"|"front") | "size" INT "x" INT
          | "pin" PIN "at" INT "," INT "exit" DIR)* "}"
part      = "part" ID ":" NAME attrs? ("at" NUM "," NUM)?    // NAME = (alias ".")* ID
wire      = "wire" (ID ":")? endpoint "--" endpoint attrs? ("pairs" endpoint "--" endpoint attrs?)?
            ("via" NUM "," NUM ("," NUM "," NUM)*)?       // `pairs`: §2.17
endpoint  = pinref | "end" STRING ("at" NUM "," NUM)?    // at most one side may be `end`
                                                         // connector and note also take "at"
net       = "net" (ID | STRING) attrs? "{" (member* | splice*) "}"
member    = endpoint attrs? ","?
splice    = "splice" ID? "{" member* "}"                      // §2.8
cable     = "cable" ID STRING? attrs? "{" core* "}" ("at" NUM "," NUM)?      // §2.7
core      = "#" INT endpoint "--" endpoint attrs?
block     = "block" ID STRING? attrs? ("{" ("size" NUM "x" NUM | SIDE pin ("," pin)*)* "}")?
            ("at" NUM "," NUM)?                               // SIDE: left right top bottom; §2.9
image     = "image" ID STRING attrs? ("at" NUM "," NUM)?
frame     = "frame" ID STRING? attrs? "{" (ID ","?)* "}"         // §2.11
table     = "table" ID attrs? "{" row (";" row)* ";"? "}" ("at" NUM "," NUM)?
row       = STRING ("|" STRING)*
show      = "show" ID ":" ID attrs? ("at" NUM "," NUM)?        // §2.15
page      = "page" STRING? "{" (connector | part | use | wire | net | cable | block
            | image | frame | table | show | note | bus | legend | unused)* "}"   // §2.14
bus       = "bus" (ID | STRING) attrs? "{" (pinref ","?)* "}"     // §2.17
legend    = "legend" ID attrs? "{" (COLOUR STRING? ","?)* "}" ("at" NUM "," NUM)?   // §2.17
unused    = "unused" target ("," target)*                   // pins meant to have no wire; §3, W0205
target    = ID ("." PIN (".." PIN)?)?                      // an ID alone is every pin, or every port
note      = "note" ID KIND attrs? "{" STRING "}"    // KIND: info warning danger text heading
                                                   //       subheading boxed caution tag
attrs     = "[" KEY ("=" value)? ("," KEY ("=" value)?)* "]"   // KEY alone means KEY=true
pinref    = ID "." PIN
```

**`import "path.wl"`** pulls in a library file. Library files may contain only `import`, `partdef`,
`connector` and `module`. The path is tried first relative to the importing file, then in each `--lib` directory,
then in `$WIRELOOM_LIB`, then in `./lib` if it exists. A file imported more than once is loaded once, and import cycles are
harmless. Paths inside a `partdef` (such as `svg`) are relative to the file that contains it.

### 2.2.1 Libraries of reusable objects

A library is a `.wlib` file kept anywhere, usually outside any one project. Point the compiler at
its folder with `--lib` or `$WIRELOOM_LIB`. It may contain:

| Item | Gives you | Placed with |
|---|---|---|
| `partdef` | one drawn object with pins: a sensor, a fuse, a custom shape | `part B1: belt_sensor` |
| `connector` | a connector; its ID in the library is the object's name | `use X1: bk4000_6pin` |
| `module` | several pieces that belong together: a device, a sensor with its terminals | `use BELT: belt_sensor_assembly` |

```wl
module belt_sensor_assembly {
  part S: belt_sensor [label="Belt Sensor", label_side=above] at 87,0
  part V: tag [text="1", label="24V DC", label_side=left]     at 8,15.5
  wire V.r -- S.pwr [color=RD]
  port SIG = S.sig
}
```

```wl
import "objects.wlib"
use BELT: belt_sensor_assembly at 500,150
wire X1.IN4 -- BELT.SIG [color=VT]
```

- **Ports** are the only pins a diagram can wire to. A library `connector` exposes all its pins.
- **IDs** of a module's pieces are `<use ID>/<ID>`, such as `BELT/S`, so one module can be used many
  times. These are the keys in `.layout.json`.
- **Positions.** `at` inside a module is relative to the module; pieces without it are stacked.
  `at` on a `use` or on any diagram item is a starting position. A saved layout always wins, and one
  saved piece carries the pieces of its instance that the layout does not list.
- **Routes.** `via` gives a wire's bend points, relative like `at`. They must alternate direction as
  a hand-drawn route does, or the wire is routed automatically.
- **Dragging** one piece moves its whole instance. Alt-drag moves the piece alone.
- **Names.** `import "x.wlib" as bk` makes its objects `bk.name`. Two imports may not give one name
  to two different objects.
- `wireloom check objects.wlib` checks a library on its own, including modules nobody uses yet.

### 2.3 Example

```wl
import "std/parts.wlib"

sheet A3 landscape
connector_view mating

title {
  title    "Αντλιοστάσιο Π-3 — Πλεξούδα αισθητήρων"
  subtitle "Pump station P-3 — sensor harness"
  logo     "assets/logo.svg"
  version  "1.2"
  date     "2026-12-16"
  page     "1/3"
}

connector X1 "ECU main connector" {
  grid  2x5
  pins  A1..A5, B1..B5
  exit  right
  label A1 "+24V IN", A2 "GND", B4 "IN4", B5 "IN5"
}

connector X2 "Sensor harness plug" {
  grid  2x3
  pins  1..6
  exit  both          // inline connector: wires on both sides
  view  rear
}

part F1: fuse         [label="F1 5A T"]
part B1: sensor_3wire [label="Πίεση / Pressure PT-101"]
part B2: sensor_3wire [label="Στάθμη / Level LT-201"]

wire X1.A1 -- F1.1   [color=RD, gauge=1.0, label="Τροφοδοσία / Supply 24V"]
wire X1.B4 -- X2.3   [color=BU, label="Σήμα πίεσης / Pressure signal"]
wire X2.3  -- B1.OUT [color=BU]

net "+24V DC" [color=RD, gauge=0.75] {
  F1.2, X2.1, B1.V+
  B2.V+ [color=RD/WH]               // per-leg override
}

note N1 warning [attach=X1] {
  """
  ΠΡΟΣΟΧΗ: Αποσυνδέστε την τροφοδοσία 24V πριν από οποιαδήποτε εργασία.
  WARNING: Disconnect the 24V supply before servicing.
  """
}
```

Library file (`std/parts.wlib`, in a library directory):

```wl
partdef sensor_3wire {
  svg  "sensor_3wire.svg"
  size 90 x 60
  pin V+  at 0,12 exit left
  pin OUT at 0,30 exit left
  pin 0V  at 0,48 exit left
}
```

### 2.4 Connector view

- `view mating` shows the face you see when looking into the connector's mating side.
- `view rear` shows the wire-entry side. Its cavity grid is the **horizontal mirror** of the mating view.
- The diagram-wide default is `connector_view mating`. A single connector can override it with `view`.
- Every connector draws a small caption next to its face grid, either `MATING VIEW` or
  `REAR VIEW · wire side`, so installers never mirror it by mistake.

### 2.5 Installation sheets

These features draw sheets for field installers rather than harness documentation.

- `theme installer` hides IDs, pin names, pin dots, colour codes, gauges and the sheet frame. A wire
  shows only its `label`, upright beside vertical runs.
- `label_at="0.2,0.8"` on a wire writes its label at those fractions of the route length, instead of
  once at the middle of the longest segment.
- `style face` draws a connector as its cavity grid alone. A cavity shows the pin's `label`, or its
  name. `side` chooses the edge a wire leaves from (default: up on the top row, else down). `cell`
  sets the cavity size and `key` draws the latch tab. Only rear views are captioned.
- `fill rows|columns` says how `pins` fills a `grid`. `rows` (default) goes along each row; `columns`
  goes down each column, so a 2x20 header lists `pins 1..40` as odd pins on the top row and even
  pins on the bottom row. Only the cavity a pin sits in changes: pin order, IDs and saved layouts do
  not. E0106 still counts `rows x cols` against the pins listed.
- `wire_labels colour el` (or `en`) labels every wire with the name of its colour, such as
  `ΚΟΚΚΙΝΟ` or `ΚΟΚΚΙΝΟ-ΑΣΠΡΟ`. A written `label` wins, and `label=""` leaves a wire bare. Wires
  with no written colour, or a `#rrggbb` one, have no name.
- `rotate=90|180|270` turns a part clockwise, with its artwork and pins; text stays upright and
  `label_side` still means the side of the sheet. The turned box is rounded up to the 4 px grid.
  Parts cannot be mirrored.
- `customer` in `title` is written under the title and subtitle. `status` (`RELEASE`, `DRAFT`)
  joins the fields.
- `wire_labels rotated` writes labels on vertical runs along the wire, in the installer theme
  too.
- `sheet 1100x850` is a custom size in px, the unit of `at`. It has no orientation.
- Part attributes: `text` is written inside the box, and `label_side` (`left`, `right`, `up`,
  `down`) places the label. `layer back` in a `partdef` draws the part under the wires.
- Note kinds `text`, `heading`, `subheading`, `boxed` and `caution` are free-standing text.
- `style side` in `title` gives the logo a full-height column.

### 2.6 Free wire ends

A wire that leaves the drawing, or goes to something that needs no part, ends in a label:

```wl
wire F1.1   -- end "24V DC" [color=RD]
wire BK.6   -- end "GND"    [color=BK]
wire OPTO.G -- end """
  ΓΕΙΩΣΗ
""" at 120,400
```

- The end is a node with one pin and no box. Without `at` it sits straight out of its pin, 48 px
  past the pin's stub, further along while that would overlap something. In a module, `at` is
  relative to the module; an end without one is not stacked like other pieces.
- It is dragged like a part, and its position is saved under its own ID. Moving the part at the
  other side does not move it.
- The wire leaves the end from the side that faces the pin (not the pin's node).
- ERC: a wire needs at least one real pin (E0113).

### 2.7 Cables

```wl
cable C1 "Cable 4x0.5" {
  #1 BK.3      -- SPIN.SIG [color=GN]
  #2 end "24V" -- SPIN.V+  [color=BK..BN]     // black before the sheath, brown after it
} at 440,400
```

- The sheath is one node: it is dragged, and saved, like a part. `[rotate=90]` turns it.
- Each core is two wires. The first side written runs into the left of the sheath (the top when
  turned 90), the second leaves the right. `#n` is written outside the sheath on both sides.
- `color=A..B` changes the colour across the sheath. `color`, `gauge`, `label` and `label_at` apply
  to both wires otherwise.
- The two wires of a core are one conductor to the electrical checks, so a cable that joins two
  named nets is E0111.
- A core may have `end` on either side, or on both.
- `pitch=8|16|24|32` sets the distance between the cores (16). 8 gives a thin sheath.
- `right="2,1,3"` lists the cores top to bottom on the far side, when they leave the sheath in
  another order than they enter it.
- `number=no` on a core leaves out its `#n`; `numbers=no` on the cable leaves out all of them.

### 2.8 Rails: several splices in a net

A net with plain members has one splice. `splice` blocks give it one for each block, joined in the
order written by trunks in the net's colour:

```wl
net GND [color=BK] {
  splice { BK.6, end "GND" }
  splice { BTN.2 }
  splice tail { S1.GND }
}
```

- Auto layout lines the splices up, across or down, whichever way the members are spread further.
  Each can then be dragged.
- A splice where only two wires meet is drawn without a dot.
- A block may be named. A named splice keeps its saved position when blocks are added before it.
- A net has either plain members or blocks, not both (E0113).
- `net` members may be `end "text"`, with or without blocks.

### 2.9 Blocks and pictures

```wl
block PSU "ΤΡΟΦΟΔΟΤΙΚΟ" { top "24V DC", "220V AC" } at 80,480
block CHG "Battery\nCharger" [corner=round, fill=#dae8fc]
image DRUM "drum.png" [size=520x520] at 600,80

wire PSU."24V DC" -- CHG.left [arrow=end]
```

- A block is a box with its title in the middle and pins along its sides, 16 px apart (further on
  top and bottom when the names are long). It is sized to fit, or by `size W x H`.
- A side that declares no pins has one hidden pin in its middle, named `left`, `right`, `top` or
  `bottom`. That is all a block diagram needs.
- `fill` colours the box, with white lettering on a dark colour. `corner=round` rounds it.
- An image is a picture without pins. It needs `size`; the picture keeps its proportions inside it.
  It takes `layer=back`, `label`, `label_side` and `rotate`. The path is relative to the file.

### 2.10 Line and text styles

On a wire, net, net member or cable core:

| Attribute | Values |
|---|---|
| `arrow` | `none`, `start`, `end`, `both`; heads at the first and second end written |
| `line` | `solid`, `dashed`, `dotted` |
| `corner` | `sharp`, `round` (8 px), `curve` (as round as the segments allow) |
| `width` | 0.5 to 24 px. A wide grey wire draws a jacketed cable |
| `dot` | `none`, `start`, `end`, `both`; a filled dot at the first and second end (§2.17) |

On a note: `bold`, `italic` (`yes` or `no`; the name alone means yes), `size` (6 to 96 px),
`color`, `align` (`left`, `center`, `right`), `rotate` (90, 180, 270) and `width` (at least 40 px).
They apply to the whole note: use two notes for two styles. Text wraps at spaces: to `width`, which
is also the box width, or else to the sheet width less 20 px each side. A word wider than that is
not broken.

### 2.11 Frames and leader lines

```wl
frame TX "Transmitter"               { BOX, DOOR, DS18 }
frame OPT "Optional" [title=bottom, corner=round] { SLIC, FXS }
note N1 boxed [attach=TX, leader=dashed] { "Sealed enclosure" }
```

- A frame is drawn around its members, so it has no position of its own and follows them when
  they are dragged. Members are connectors, parts, blocks, images, cables, notes, tables, module
  instances (all their pieces) and frames declared earlier.
- Auto layout does not keep members together: give them `at`, or drag them, so that nothing else
  falls inside the frame.
- Attributes: `line` (`dashed` by default, `solid`, `dotted`), `fill`, `corner` (`sharp`,
  `round`), `title` (`top`, `bottom`) and `pad` (24 px).
- `leader` (`solid`, `dashed`, `dotted`, or alone for solid) draws a straight line from a note to
  what it is attached to, which may be a frame. It needs `attach`.

### 2.12 Tables

```wl
table FORM [row=40] {
  "S/N" | "Τοποθεσία" | "Μετρητής"    ;
  ""    | ""          | "ATLAS MK10A"
} at 180,48
```

- Columns are as wide as their longest text, or as `widths="80,120,96"` says. Rows are at least
  24 px, or `row` px, for forms that are filled in by hand.
- The first row is a heading unless `header=no`. Cells may be `"""` multi-line strings. `size`
  sets the font size. A short row is padded with empty cells.
- A table is dragged and saved like a note.

### 2.13 Colour tags

`tag` on a wire, net member or cable core writes its label on a pill of the wire's colour, lying
along the wire. With `end ""` this draws the colour flags of a pinout sheet:

```wl
wire XA.CARD -- end "" [color=YE, tag, label="ΚΙΤΡΙΝΟ"]
```

### 2.14 Pages

```wl
connector X1 { pins 1 }              // page 1: everything outside a `page`

page "Εσωτερικές συνδέσεις" {        // page 2
  connector X2 { pins 1 }
}
```

- Each `page` block is one more sheet of the same size, drawn below the one before. Everything
  is in one HTML file and one layout file, and printing puts a sheet on each page.
- `at`, `via` and the positions in `.layout.json` count from the corner of their own sheet.
- IDs are shared by all pages. A wire, net or frame cannot span two pages (E0116): end the wire
  on each with `end "…"`.
- Each sheet has the title block at the same place. Its page field is `k/N`, and the name of a
  `page` replaces the subtitle there. Drag the first sheet's title block to move them all.
- Add new pages after the existing ones, so that saved positions stay with their page.

### 2.15 Terminals, pads, shells and second views

```wl
connector TB  { style terminal  pins 1..8 }          // a screw above and below each number
connector J2  { style pads  shell box  pins 1..5  side 1 down, 2 down  labels auto }
connector OBD { style face  shell trapezoid  grid 2x8  pins 1..16  view mating }
show BACK : OBD [view=rear] at 80,480
```

- `style terminal` draws a terminal strip. A wire takes the screw that faces its other end, and
  a free end goes on the side the other wires do not use (below, if there are none). `cell` sets
  the size of a terminal (40 x 88).
- `style pads` draws round solder pads, square for the first pin, with the label beside each.
  `labels auto|outside|beside` sets where the labels go (default `auto`). `beside` is the label
  level on the side the wire does not use. `outside` turns the labels to read bottom to top and
  puts them beyond the end rows: the top row's above it, the bottom row's below it, just right
  of the wire, so labels cannot overlap whatever their length. `auto` takes `outside` when the
  grid has more than one row and a label is longer than the cell width, else `beside`. Rows
  between the end rows keep `beside`. A wire that leaves on the label's side gets a longer
  straight stub, past the end of its label, before it may bend. W0401 reports pad labels that
  overlap, and `check --boxes` lists them as `pad label`.
- `shell` draws an outline around the cavities of a face style: `box`, or `trapezoid`, which is
  wider at the top.
- `show` draws a connector declared earlier a second time, with its own `view` and `style`.
  Electrically both drawings are the same pins, so wires may go to either.

### 2.16 Stable identifiers

Every placeable or routable element has a stable string `ElemId`. These IDs are the keys in
`.layout.json`, so they must not depend on the order of declarations.

| Element | ID |
|---|---|
| Connector, part, note | its declared ID (`X1`, `F1`, `N1`) |
| Explicit wire | `wire W7: …` → `W7`. Otherwise the two endpoints sorted: `X1.A1--F1.1` |
| Wire with a free end | `W7`, or `<pin>--end`; the second on one pin is `<pin>--end~2` |
| Free wire end | `W7/end`, or `<pin>/end`, `<pin>/end~2`. The text is not part of the ID |
| Net | `net:<name>` |
| Splice | `<net>#<name>`; an unnamed block of several is `<net>#@<first pin, sorted>` (older files keyed `<net>#1`, `#2` are still read) |
| Net leg | `<net>/<member pin>`, e.g. `+24V DC/F1.2` |
| Net trunk | `<net>#1--<net>#2` |
| Cable, block, image, frame, table, `show` | its declared ID |
| The two wires of core 3 | `C1#3a`, `C1#3b`; a free end on one is `C1#3a/end` |
| Free end in a net | `<splice>/end`, `<splice>/end~2` |
| The second wire of a `pairs` | the usual wire ID of its own two ends. It is not saved in `.layout.json` |
| Bus | `bus:<name>`. It is derived from its pins, so it has no entry in `.layout.json` |
| Legend, tag note | its declared ID, saved like a note |

### 2.17 Explainer sheets

Features for illustrated sheets: coloured paper, banner titles, name tags, cable pairs, bus bars,
legends and wire crossings. All are optional, and sheets that do not use them are drawn as before.

**Sheet colour.** `sheet A4 landscape [background=#d9f1ff]` (or `sheet 1100x850 [background=...]`)
paints every sheet. A colour is a code such as `RD`, `#rrggbb` or `#rgb`.

**Banner title.** `title { title "Solar system" subtitle "Overview" style banner fill #1e5fb4
color #fff }` draws a band across the top of each sheet, 56 px high, with the title centred and
the subtitle under it. `version`, `date`, `author` and `page` are written small at its right.
`fill` defaults to blue and the lettering to white or black by the fill, unless `color` says. A
banner replaces the framed title block. It is not dragged, there is no title block position to
keep, and it is checked as a box (W0401) over the top 56 px, so put nothing there. Automatic
placement starts below it.

**Tags.** `tag` writes a label on a filled pill. It applies to a part's `label` (the pill sits where
the label does, `label_side` as usual), a block's title, and a free-standing note:

```wl
part B1: bulb [label="Bulb 1", tag, tag_fill=#fff200]
block INV "Inverter" [tag, tag_fill=#ffcc00]
note T1 tag [fill=#f26b6b, color=#fff] { "Live" } at 560,540
```

- `tag_fill` is the pill's colour (yellow `#fff200` when only `tag` is written) and `tag_color` the
  lettering, which is black or white by the fill otherwise. Writing `tag_fill` or `tag_color` alone
  turns the tag on; `tag=no` turns it off again.
- A tag note takes `fill` and `color` (and `size`, `bold`) and is as large as its text; it is
  dragged and saved like any note.
- A tag counts as the box it is drawn as in W0401 and `check --boxes` (the label of a part is its
  pill).
- The tag of wires (§2.13) is another feature: a pill of the wire's own colour.

**Pairs.** `wire A.1 -- B.1 [color=RD] pairs A.2 -- B.2 [color=BK]` is two wires, the second
running beside the first as one cable. The first is routed as any wire (automatic, `via`, or drawn
in the viewer); the second has no route of its own: it keeps `gap` px (8 unless the first wire says
`[gap=4..24]`) from the first through every bend, on the side its own pin is, and its first and last
runs are its pins' own. Where that cannot fit (the ends exit another way) it is auto-routed.

- Each wire keeps its own `color`, `gauge` and `dot`. The usual single label belongs to the first;
  put `label=` on the second only if it needs one. `corner` and `width` are per wire.
- The second may be written from either end, so `pairs B.2 -- A.2` also works.
- Both are ordinary wires with their ordinary IDs (§2.16), and both count for ERC and the nets. A
  hand-drawn route can be saved only for the first; the second is dragged with it, and one saved
  for it earlier is dropped (W0302).
- Automatic lanes are assigned to the first wire only; leave 8 px beside a pair.

**Buses.** `bus L1 [color=RD, label="Live"] { M1.IN, M2.IN, M3.IN }` feeds many pins from one bar,
drawn as a straight rail across the pins with a short drop to each (a dot where a drop meets the rail
between its ends), instead of one routed wire per pin.

- It is also a named net, so the pins are electrically one net (E0111 against another named net). A
  wire to a bus pin joins the same net.
- Every pin must be able to leave the way the first one does (`up`, `down`, `left` or `right`; E0113
  otherwise). The rail lies across the stub ends on that side, at the furthest tip, and spans the
  pins. The label sits at the start of the rail; `label=""` leaves it out; it is the name by default.
- `color` and `width` (0.5 to 24) are as for a wire. A bus needs at least 2 pins (E0113).
- It is drawn from where its pins are, so it follows them in the viewer and has no position to save.
  Its ID is `bus:<name>` in `check --boxes`, which prints `bus L1 rail x,y -- x,y: n pins`.

**Legends.** `legend LG [title="Wires"] { } at 800,360` lists the colours of the wires drawn on
its sheet (wires and buses), in order of first use, as a line sample with the colour's English name
(`wire_labels colour el` gives Greek; `#rrggbb` has no name, so its code is written). Naming
colours lists exactly those, with the text beside each: `{ RD "Live / Traveler", BK "Neutral", BN }`
(a colour alone is written as its name). The legend is a note: dragged and saved by its ID. W0204
reports a legend that has no wires to list. A legend cannot be a member of a `frame`.

**Wire crossings.** `wire_crossings hop` draws a small bump where a horizontal run crosses the
vertical run of a wire in another net (never at a bend, at a pin or within a few px of another bump,
and not on `corner=curve` wires). The default is `plain`. Wires in `hop` mode are drawn as paths.
The viewer redraws the bumps as parts are dragged.

**Dots and arrows.** `dot=start|end|both` puts a filled dot (9 px, or 3 × `width`) in the wire's
colour at an end, such as a screw terminal. `arrow=` (§2.10) already puts arrowheads on free ends;
with `end "Phase"` the wire runs out of the drawing to its label. A dot gives way to an arrow at the
same end.

---

### 2.18 Expansion: constants, repeats and wire ranges

A first pass turns these into plain `.wl` before the file is parsed, so a script says once what
would take many lines. It is pure text: the same input always gives the same output, with no clock,
random numbers or files. Diagnostics and `--boxes` refer to the expanded text; `wireloom expand`
prints it. A file with none of these is not touched.

```
let GAP = 40                           // a number: arithmetic is worked out
let LAMP = label_side=left, rotate=180 // anything else is text, pasted as written
repeat i in 1..3 {                     // also `1..9 step 2`, `3..1`, and a list: `repeat n in [A, B] {`
  part B$i: bulb [$LAMP, label="Bulb $i"] at 80,${68 + 160*(i-1)}
  wire S$i.L1 -- B$i.L [color=RD]
}                                      // the closing brace stands on its own line
wire X1.1..4 -- S1.A1..A4 [label="D$#"] // four wires; `$#` is 1, 2, 3, 4
```

- `$name` pastes a constant, `${expr}` a calculation, `$$` a dollar sign. `//` comments are left
  alone. A `let` inside a `repeat` is local to it, and a `repeat` can hold a `repeat`.
- Calculations use `+ - * / %`, brackets, constants and `min max abs round floor ceil snap`
  (`snap` rounds to the 4 px grid). Whole numbers print without a decimal point; others with up to
  four decimals.
- A wire range gives one `wire` for each pair of pins. The two ends have the same number of pins, or
  one end is a single pin that every wire shares. A range may count down (`S1.4..1`). Both ends must
  be plain pin names, not quoted ones. Attributes, `via` and `pairs` are copied to every wire, also
  when they stand on the lines after it.
- Limits: 10 000 values for one `repeat`, 8 levels, 100 000 lines in all (E0010).

## 3. Compile-time validation (ERC)

| Code | Check | Severity |
|---|---|---|
| E0001 | Syntax error | error |
| E0101 | Duplicate ID. Nodes, wires and nets share one namespace | error |
| E0102 | Unknown component in a pin reference | error |
| E0103 | Unknown pin, with a "did you mean" suggestion | error |
| E0104 | Unknown `partdef` | error |
| E0105 | Malformed range (prefix mismatch, descending, non-numeric) | error |
| E0106 | Pin count ≠ grid rows × cols (including `-` holes) | error |
| E0107 | Duplicate pin in a connector or partdef | error |
| E0108 | Unknown or malformed colour | error |
| E0010 | Expansion failed: undefined `$name`, bad calculation, unclosed `repeat`, wire ranges of different length (§2.18) | error |
| E0109 | Import or SVG file not found | error |
| E0110 | Net with fewer than 2 members | error |
| E0111 | Short circuit: one pin in two named nets, or a wire joining two named nets | error |
| E0112 | Item not allowed in a library file | error |
| E0113 | Invalid attribute, property or value | error |
| E0114 | Unknown module | error |
| E0115 | A module uses itself | error |
| E0116 | A wire or frame spanning two pages | error |
| W0201 | Pin anchor outside the partdef bounding box | warning |
| W0202 | Duplicate wire between the same two pins, or a pin listed twice in one net | warning |
| W0203 | A partdef pin, `at` or `via` that is off the 4 px grid (§5.6) | warning |
| W0204 | A `legend` with no wire colour to list (§2.17) | warning |
| W0205 | A component has pins that no wire, net, cable or bus reaches and that `unused` does not list | warning, `check` only |
| N0301 | A script position (`at`, `via`, `label_at`) that the saved layout overrides (§5.5) | note |
| W0302 | A saved position, hand-drawn route or label position that the merge drops (§5.5) | warning, error with `--deny-layout-loss` |
| W0401 | Two boxes or labels on the drawn sheet overlap | warning |
| W0402 | A wire runs through a box or a label | warning |
| W0403 | Something is partly off its sheet | warning |

W0205 is reported once for each component, with all its open pins. A module instance is judged by its
ports: what its pieces leave open inside is up to the module's author. A connector and its `show`
copies count as one, and so do the pins of a part drawn at one point, as on a junction dot. Checking
a `.wlib` on its own does not report it. `unused X1.3, X1.5..8, U1` lists the pins meant to stay open;
it is allowed on the sheet and in a `page`, not in a module.

W0401–W0403 look at the sheet as arranged, so they run after the layout merge
(`wl_render::lint`, sharing the renderer's label placement). Text sizes are estimates, and a finding
needs more than 3 px of overlap. `check` lists the first 20; `build` only counts them. Back-layer
parts, knots, joints, frames and the pieces of one module are meant to overlap and are left out.

The CLI renders diagnostics with ariadne at byte-accurate positions. Greek text and other multi-byte
UTF-8 are handled correctly.

---

## 4. Intermediate representation (`wl-core::ir`)

```rust
pub struct ElemId(pub SmolStr);           // stable key, persisted in .layout.json
// Typed u32 indices: NodeIdx, PinIdx, WireIdx, NetIdx, NoteIdx

pub struct Diagram {
    pub sheet: Sheet,
    pub title: Option<TitleBlock>,
    pub nodes: Vec<Node>,                 // connectors, parts, splices
    pub wires: Vec<Wire>,                 // every drawn conductor (explicit wires, net legs, trunks)
    pub nets:  Vec<Net>,
    pub notes: Vec<Note>,
    pub assets: Vec<Asset>,               // part SVGs, logo
}

pub struct Node { id, label, kind: NodeKind, size: Size, pins: Vec<Pin>, span }
pub enum NodeKind { Connector(Connector), Part(Part), Splice { net: NetIdx } }
pub struct Connector { name, grid: Grid, cells: Vec<Option<PinIdx>> /*row-major, mating view*/,
                       exit: ConnectorExit, view: ConnectorView }
pub struct Part { def: SmolStr, symbol: Option<AssetId> }

pub struct Pin { name: SmolStr, label: Option<String>, anchors: Vec<Anchor> }
pub struct Anchor { pos: Point /*node-local*/, dir: Dir, stub: f64 }
pub enum Dir { Left, Right, Up, Down }
pub struct PinRef { node: NodeIdx, pin: PinIdx }

pub struct Wire { id, ends: [PinRef; 2], color: WireColor, gauge: Option<Gauge>,
                  label: Option<String>, net: NetIdx, origin: WireOrigin, span }
pub enum WireOrigin { Explicit, NetLeg, NetTrunk }

pub struct Net { id, name: Option<String>, pins: Vec<PinRef>,
                 splices: Vec<NodeIdx>, wires: Vec<WireIdx>, span: Option<Span> }
pub struct Note { id, kind: NoteKind, text: String, attach: Option<ElemId>, span }
pub struct TitleBlock { title, subtitle, logo: Option<AssetId>, version, date, page, author }
```

**Pins can have several anchors.** A pin may own more than one anchor:

| Pin | Anchors |
|---|---|
| Part pin | one anchor, from its `partdef` |
| Connector pin with `exit left` or `exit right` | one anchor |
| Connector pin with `exit both` | two anchors, one on each side |
| Splice | four anchors, all at its centre |

The router uses one rule to choose an anchor: take the anchor whose direction points most strongly
toward the centre of the node at the other end of the wire, and the first one on a tie. Rust and JS
implement the same rule.

**Splices are modelled for multiple splices per net from the start.** A net holds a *list* of
splice nodes. Each splice is a normal `Node` with one pin `J`. A net leg is a normal `Wire` from a
member pin to a splice. A trunk is a `Wire` from one splice to another. M1 always creates one
splice and only legs. M2 adds syntax for daisy-chained trunks, for example on 24V and GND, without
changing the IR or the layout schema.

**Connectors are drawn as follows:**
- A header showing the ID and name.
- The cavity **face grid**, mirrored for rear view, with the view caption.
- A **pin list**, one row per pin, showing the pin name and its function label. The anchors sit at
  the ends of the rows, so every cavity has its own exit point even when several share a grid row.

---

## 5. Layout (`wl-layout`)

### 5.1 `.layout.json`, schema 1

```json
{
  "schema": 1,
  "nodes": { "X1": { "x": 40, "y": 40 }, "+24V DC#1": { "x": 520, "y": 300 } },
  "wires": { "X1.B4--X2.3": { "ends": ["X1.B4", "X2.3"], "bends": [[300, 120], [300, 180]] } },
  "notes": { "N1": { "x": 40, "y": 600 } },
  "title_block": { "x": 1100, "y": 900 },
  "label_pos": { "X1.B4--X2.3": [ { "at": 0.35, "flip": true }, null ] }
}
```

- `nodes` holds every connector, part and splice.
- `wires` holds **only wires routed by hand**. Wires that are not listed are routed automatically on
  every build.
- `ends` records the endpoints each manual route was drawn for.
- `bends` are the interior bend points. Consecutive points share an x or a y coordinate.
- `label_pos` is optional and holds the wire labels a person dragged along their wire in the viewer.
  The key is the wire ID. The array has one entry per label of that wire, in the order the wire
  writes them (one label, or one per fraction of `label_at`); `null` leaves that label where the
  script or the compiler puts it. `at` is the fraction (0 to 1) of the route length, counted from the
  wire's first end, the same measure as `label_at`. `flip` (omitted when false) writes the label on
  the other side of the wire: below a horizontal run, right of a rotated vertical run, left of an
  upright vertical run (`theme installer`). Files without `label_pos` render exactly as before, and
  a compiler that does not know the field ignores it. Because the fraction is stored, not a point,
  the label stays on the wire when its route changes.

### 5.2 Merge rules

1. **Nodes, notes and title block:** a saved position wins. New elements are first auto-placed as if
   from scratch, then pushed down until they overlap nothing that was saved.
2. **Wires:** a saved route is kept only if both of these hold:
   - Its `ends` still match.
   - Its orientation parity still fits both anchors. The first segment follows the axis of anchor A,
     segments alternate, and the last one must follow the axis of anchor B.

   When kept, the first and last bends are re-snapped to the anchors' stub points. Otherwise the wire
   is auto-routed. Either way it is reported in the `MergeReport`.
3. **Label positions:** a saved `label_pos` entry wins over the script's `label_at` and over the
   automatic spot, one label at a time. Extra entries beyond the wire's labels are ignored. Rust
   (`wire_label_spots` in `svg.rs`) and the viewer (`labelSpot` in `viewer.js`) place labels the
   same way, and `js_parity` checks it.
4. **Stale entries** (IDs no longer in the script) are dropped and counted in the build summary.

### 5.3 Initial placement (M1: deterministic columns, no elkjs)

1. Each connected component starts at its node with the most pins (the first declared on a tie). A
   breadth-first search follows explicit wires until it runs out. Only then does it take one net
   membership edge, from the earliest-discovered node that has one, and go back to following wires.
   This keeps parts in the column their signal wires imply.
2. A neighbour reached through a pin whose anchor faces `left` goes one column to the left. Any other
   direction sends it one column to the right. The first assignment wins.
3. Columns are spaced by the widest node in the column plus a fixed routing gap. Inside a column,
   nodes are stacked in discovery order. Components are stacked vertically.
4. Each splice goes at the barycentre of its members' anchors, snapped to the 10 px grid.

### 5.4 Auto route (implemented identically in Rust and JS)

Each wire leaves its anchor along a short **stub** in the anchor's direction (12 px; 0 for splices).
From stub point `sa` to stub point `sb`:

| Anchor axes | Route |
|---|---|
| H–H, facing each other (Z) | `(mx, sa.y)`, `(mx, sb.y)` with `mx = (sa.x+sb.x)/2 + lane` |
| H–H, facing the same way (C) | as Z, with `mx = max(sa.x, sb.x) + abs(lane)` (`min − abs(lane)` when facing left) |
| V–V (Z / C) | the same rules with x and y swapped |
| H–V | single corner `(sb.x, sa.y)` |
| V–H | single corner `(sa.x, sb.y)` |

`lane` is a per-wire offset that Rust assigns at compile time. Wires of the same shape whose channels
fall in the same 40 px bucket are spread 8 px apart: Z lanes are centred on the channel, C lanes start
12 px out. The viewer keeps each wire's lane when it re-routes.

There is no obstacle avoidance in M1. At M3 we will reconsider compiling `wl-layout` to WASM, so that
one router serves Rust and JS once obstacle avoidance and channel spacing are needed.

### 5.5 Who owns the layout

The `.layout.json` file is the arrangement a person made in the viewer. Only the viewer writes it.
Whoever edits the script, a person or an agent, does not edit the layout file, and a saved position
always wins over the script.

`check` and `build` compare the two (codes in §3):

- **N0301:** an `at`, `via` or `label_at` in the script has no effect, because the saved layout
  places that element, draws that wire by hand or moved that label. Fix it in the viewer, or ask the person who arranged the sheet. `check` lists every one;
  `build` only counts them.
- **W0302:** a saved position, hand-drawn route or label position will be dropped. Either its ID no longer exists,
  for example because a part was renamed or a wire's ends changed, or a hand-drawn route no longer
  fits its pins. Keep the old ID, or tell the person which parts and wires need arranging again.
  `--deny-layout-loss` makes these errors, so nothing is written.

### 5.6 The grid

Everything that wires attach to lies on a 4 px grid (`wl_core::geom::GRID`): every pin's anchor
relative to its node, every node origin, every bend. So two pins can always be joined by a straight
wire, and the viewer snaps drags to the same grid. Pins are 16 px apart, which is 4 steps.

- **Partdefs:** both numbers in `pin … at x,y` must be multiples of 4. Otherwise W0203.
- **Generated connectors:** pin rows, the right edge and the face are placed on the grid.
- **Face connectors** keep the cell size the script gives (for example 29 px). Each cavity's wire
  end is put on the nearest grid point along the edge, and never outside the cell across it.
- **Knots** are 8×8, so their centre is on the grid.
- **Script positions:** `at`, a module's `use … at` and `via` must be on the grid. Otherwise W0203.
- **Saved layouts** made before the grid was 4 px are pulled onto it when loaded.

---

## 6. Rendering (`wl-render`)

```rust
pub struct RenderInput<'a> { pub diagram: &'a Diagram, pub layout: &'a LayoutState,
                             pub opts: &'a RenderOptions }

pub trait Backend {
    fn id(&self) -> &'static str;          // "html" | "svg" | "drawio"
    fn extension(&self) -> &'static str;
    fn render(&self, input: &RenderInput, out: &mut dyn std::io::Write) -> Result<(), RenderError>;
}
```

`HtmlBackend` writes a single self-contained file with no network access. It contains:

- **The SVG.** Every element carries `data-id`. Part illustrations are embedded as
  `data:image/svg+xml` images, which cannot run scripts and whose IDs cannot collide.
- **The model.** `<script type="application/json" id="wl-model">` carries anchors, lanes, manual
  routes and the layout file name.
- **`viewer.css`**, including `@page` and print rules.
- **`viewer.js`**, which provides:
  - Dragging of nodes, notes and the title block, snapped to the 4 px grid (`model.grid`, §5.6).
  - Dragging a wire by its segment at a knot (splice). The segment moves sideways and the knot
    goes with it, so the wire joins the others at another point; every wire on the knot follows.
    The knot can also be dragged by its dot.
  - Wires that follow when you drag. Auto routes are recomputed and manual routes re-snapped.
  - Dragging an interior wire segment perpendicular to itself, which makes that route manual.
  - Double-clicking a wire to reset it to auto.
  - Dragging a wire label. It slides along the route (to the nearest point of the polyline) and sits
    on the side of the wire where the pointer is; the label is highlighted and shows a grab cursor.
    Double-clicking a label puts it back to automatic. It is saved as `label_pos` (§5.1).
  - Paired wires (`pairs`) are routed from the wire they follow and cannot be grabbed; buses are
    drawn again from their pins; with `wire_crossings hop` every wire's bumps are recomputed on each
    move. All three are in `viewer.js` as in `wl-layout` and `decor.rs`, and `js_parity` compares
    them.
  - Zooming with the mouse wheel and panning by dragging the background.
  - Fit-to-view and print.
  - **Save Layout**, which uses `showSaveFilePicker` in Chromium and otherwise downloads the file.
  - A load-time self-check that re-routes every wire in JS and warns in the console if any route
    differs from the one Rust drew.
  - A read-only hook, `window.wireloom = { layoutJson(), routeMismatches }`, for automation.

Wire colours: a dark outline, a base colour and, if present, a dashed stripe in the stripe colour.
The label sits at the midpoint of the longest segment.

---

## 7. CLI

```
wireloom build <input.wl> [--layout <file>] [--out <file>] [--lib <dir>]... [--deny-layout-loss]
wireloom check <input.wl> [--layout <file>] [--lib <dir>]... [--deny-layout-loss] [--boxes]
wireloom parts <input.wl|.wlib> [--lib <dir>]...
wireloom expand <input.wl>
wireloom [--brief] <command> ...
```

- `--layout` defaults to `<stem>.layout.json` next to the input, if that file exists. `check` reads
  it too and reports N0301 and W0302 (§5.5).
- `--deny-layout-loss` turns W0302 into an error.
- `--out` defaults to `<stem>.html`.
- `--boxes` also prints, on stdout, one line for each element, label and wire route: where it ended
  up on its sheet and its size. Entries placed by the saved layout are marked `(saved)`. A connector
  drawn as a face (`style face`, `pads`, `terminal`) is followed by one `  pin NAME x,y` line per
  pin: the place where its wire starts, from the sheet corner, to line parts up with.
- `parts` prints the partdefs, modules and library connectors the input can name, with sizes and
  pins. A connector (library or on the sheet) also shows `[grid RxC, fill columns, style S, cell WxH]`
  as far as it is written or implied. It still lists them when the script itself has errors.
- `expand` prints the script after §2.18 has run, and writes nothing.
- `--brief` (before or after the command) prints each diagnostic as one line,
  `file:line:col: error[E0104] message (label). help: ...`, instead of the boxed report.
- If any errors are found, the exit code is 1 and no output is written.

---

## 8. Milestones

| Milestone | Scope |
|---|---|
| **M0** | Workspace, crate skeletons, CI (fmt, clippy, test). |
| **M1 – vertical slice** | Full parser for the grammar above. `import` libraries. Connectors with face grid, pin list and view caption. Partdefs with SVG. Wires with colour, stripe, gauge and label. Nets with a single splice. Notes. Title block. ERC with ariadne. Column placement. Auto routes with lanes. Layout merge. Interactive HTML with drag, segment editing, pan/zoom, print and Save Layout. `build` and `check`. |
| **M2 – domain depth** | Note leader lines and icons. Logo in the title block. Browser autosave and restore. Splitting and joining wire segments. Unconnected-pin lint. |
| **M3 – layout quality** | Obstacle-avoiding orthogonal router (visibility graph + A* with a bend penalty). Channel spacing. Label collision avoidance. Decide on WASM for a shared router. Polish multiple sheet sizes. |
| **M4 – backends** | Static SVG, draw.io XML, wire/cut list and BOM as CSV. |
| **M5 – developer experience** | `build --watch` with live reload, `wireloom fmt`, multiple pages, LSP. |

M1 acceptance and the tests that cover it:

| Criterion | Covered by |
|---|---|
| 1. Moving nodes and wires, saving, and rebuilding gives an identical layout. | `wl-layout/tests/merge.rs`, and in a real browser through headless Chrome |
| 2. Adding a wire leaves every saved route alone and routes only the new wire. | `merge.rs` and `wireloom/tests/cli.rs` |
| 3. Greek labels survive every stage from the source to the SVG. | parser, ERC and CLI tests |
| 4. A bad pin reference produces a located diagnostic with a suggestion. | `erc.rs` and `cli.rs` |
| Rust and JS routers agree, including moved nodes and hand-drawn routes. | `wl-render/tests/js_parity.rs` (needs Node) |
