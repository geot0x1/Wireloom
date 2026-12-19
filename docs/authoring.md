# Writing a Wireloom diagram

For a physical PCB view, start with [board wiring](board-wiring.md).
Use `wireloom inspect board.kicad_pcb --connectors` and `wireloom init --kicad board.kicad_pcb`.
For a compact visual check, run `wireloom preview board.wl --width 1200`.


What you need to write a `.wl` file. The full language and the reasons behind it are in
[design.md](design.md); read it only for something this page does not cover.

## Commands

```sh
cargo run -q -- parts sheet.wl --lib <dir>            # partdefs and modules you can use, with pins
cargo run -q -- check sheet.wl --lib <dir>            # errors and warnings, writes nothing
cargo run -q -- check sheet.wl --lib <dir> --boxes    # also where everything ended up
cargo run -q -- build sheet.wl --lib <dir>            # → sheet.html
cargo run -q -- --brief check sheet.wl --lib <dir>    # one line per problem
cargo run -q -- expand sheet.wl                       # the script after let/repeat/ranges
cargo run -q -- check sheet.wl --lib <dir> --json     # diagnostics as JSON on stdout
cargo run -q -- explain E0103                         # what a code means and how to fix it
cargo run -q -- export sheet.wl --format csv|json     # wire list: from, to, colour, gauge, label
cargo run -q -- diff old.wl new.wl                    # connection changes; exit 1 if they differ
```

`check --json` prints one document: `ok`, `counts`, and `diagnostics`, each with `code`,
`severity`, `message`, `span` (file, byte range, line, col), `labels`, `help`, and, for an unknown
component, pin, partdef or module, a `suggestion` (the closest name) with a `fix` that says which
span to replace. Prefer it to parsing the text output. `explain all` lists every code. A new
diagnostic code needs an `explain` entry and a fixture `crates/wireloom/tests/fixtures/diag/<CODE>.wl`,
or `cargo test` fails.

`export` sorts its rows and the two ends of each wire, so equal circuits give equal output. A pin on
a `bus` or a splice is listed as a wire to its net (`M1.IN,net:L1`). `diff`
ignores layout and lists added, removed, rewired (one end kept) and changed (colour, gauge, label)
wires.

Run `check` first. Fix what it reports before you look at the drawing: it finds overlaps, and
`--boxes` lists the position and size of every item, label and wire route, and the `pin N x,y`
of each pad or cavity of a face connector, to line parts up with. `parts` also lists connectors
with their grid, fill order, style and cell size. Use `parts` rather than
opening library files. Do not read the built `.html` or the artwork `.svg` files. A screenshot is
only needed for how the sheet looks, such as wires across artwork.

## A complete sheet

```wl
sheet A4 landscape

title { title "Pump harness"  version "1"  date "2026-01-31" }

partdef sensor {                       // no `svg`: drawn as a plain box
  size 96 x 56
  pin V+  at 0,12 exit left
  pin SIG at 0,28 exit left
  pin GND at 0,44 exit left
}

connector X1 "Device side" {
  grid 1x3
  pins 1, 2, 3
  label 1 "+24V", 2 "SIG", 3 "GND"
  exit right
} at 80,120

part S1: sensor [label="Pressure"] at 560,120

wire X1.1 -- S1.V+  [color=RD, gauge=0.75]
wire X1.2 -- S1.SIG [color=BU]
wire X1.3 -- S1.GND [color=BK]

note N1 warning { "Disconnect the supply first." } at 80,320
```

## Say it once

A first pass expands these before the script is read, so repeated work costs few tokens. See
[design.md §2.18](design.md). `cargo run -q -- expand sheet.wl` shows the result.

```wl
let ROW = 160
repeat i in 1..3 {
  part B$i: bulb [label="Bulb $i"] at 80,${68 + ROW*(i-1)}
  part S$i: switch [label="Switch $i"] at 640,${60 + ROW*(i-1)}
  wire S$i.L1 -- B$i.L [color=RD]
}
wire X1.1..4 -- S1.A1..A4 [color=BU]    // four wires, X1.1--S1.A1 … X1.4--S1.A4
```

- `let NAME = 40` is a number, `let ATTRS = color=RD, label=""` is text; use `$NAME`, or `${expr}`
  for a calculation (`+ - * / %`, brackets, `min max abs round floor ceil snap`).
- `repeat i in 1..3 step 1 {` and `repeat n in [A, B, C] {` end with a `}` on its own line.
- `wire A.1..4 -- B.1..4` makes one wire for each pair; `$#` in its attributes is the wire's number.
- Add `--brief` to `check` or `build` for one line per problem instead of a boxed report.

## Rules

- `at x,y` is the top-left corner in px, from the corner of the sheet. Use multiples of 4.
- Without `at`, items are placed automatically.
- Pins are 16 px apart. Two pins at the same `y` are joined by a straight wire.
- Colours: `BK BN RD OG YE GN BU VT GY WH PK TQ`, `GNYE`, `RD/WH` for a stripe, or `#rrggbb`.
- A `.layout.json` next to the script belongs to the people who arrange the sheet. Never edit it.

## Items

| To draw | Write |
|---|---|
| Connector | `connector X1 "Name" { grid 2x3 pins 1..6 exit left }` |
| Cavity faces only | `style face  cell 32 x 32  side 1 up, 2 down` inside a connector |
| Pad header | `style pads  grid 2x20  pins 1..40  fill columns`: 1 above 2, 3 above 4, … (default `fill rows`) |
| Part | `part F1: fuse [label="1 A", label_side=up] at 40,80` |
| Wire | `wire X1.1 -- F1.1 [color=RD, label="Supply"]` |
| Hand-set route | add `via 200,80, 200,160` (bends alternate direction) |
| Loose end | `wire F1.2 -- end "24V DC" [color=RD]` (add `at x,y` after the text) |
| Shared net | `net GND [color=BK] { X1.3, S1.GND, end "GND" }` |
| Multi-core cable | `cable C1 "4x0.5" { #1 X1.1 -- S1.V+ [color=BN]  #2 X1.2 -- S1.SIG [color=BK] } at 300,100` |
| Text | `note T1 text [size=12, bold] { "…" } at 40,40` |
| Wrapped note | `note N1 boxed [width=240] { "long text …" }`; without `width` it wraps at the sheet edge |
| Box of text | `note N1 boxed { """ … """ }`, also `caution`, `warning`, `info`, `heading` |
| Table | `table T [size=12] { "A" \| "B" ; "1" \| "2" } at 40,400` |
| Block diagram box | `block B "Title" [fill=#cfe6dc] { size 200 x 96  left IN  right OUT }` |
| Frame around items | `frame F "Title" { X1, S1 }` |
| Further sheet | `page "Name" { … }` |
| Coloured paper | `sheet A4 landscape [background=#d9f1ff]` |
| Look of the sheet | `sheet A4 landscape [style=blueprint]`: `standard` (default), `blueprint`, `dark`, `mono` |
| Banner title | `title { title "Solar" style banner fill #1e5fb4 color #fff }` |
| Name tag | `part B1: bulb [label="Bulb 1", tag, tag_fill=#fff200]`, or `note T1 tag [fill=#f26b6b, color=#fff] { "Live" }` |
| Two wires as one cable | `wire A.L -- B.L [color=RD] pairs A.N -- B.N [color=BK]` (`gap=12` on the first) |
| Bus bar over many pins | `bus L1 [color=RD, label="Live"] { M1.IN, M2.IN, M3.IN }` |
| Colour key | `legend LG [title="Wires"] { RD "Live", BK "Neutral" } at 40,400` (empty `{ }` lists the colours used) |
| Bump over crossings | `wire_crossings hop` |
| Dot or arrow on a wire end | `[dot=both]`, `[arrow=end]` |
| Pins meant to have no wire | `unused X1.3, X1.5..8, U1` (an ID alone is every pin) |

## Look of the sheet

- `theme installer` hides IDs, pin names, colour codes and gauges. Wires show only their `label`.
- `sheet ... [style=NAME]` sets how the sheet looks, in colours only: `blueprint` is white lines on
  blue paper, `dark` is light ink on a dark sheet, `mono` is black on white for printing. It is
  separate from `theme`, which sets what text is written; use both together. `background=` still
  sets the paper colour and wins over the style's.
- `wire_labels rotated` writes labels along vertical wires.
- `label_at="0.8"` moves a label along its wire. `label=""` removes it.
- People can drag wire labels along the wires in the viewer, to either side. A label they moved
  overrides your `label_at`, and `check` reports it as N0301. Do not fight it; tell the user.
- `sheet 1100x850` sets a custom size.
- `style pads` with two or more rows and long labels turns them outside the end rows by itself;
  `labels outside` or `labels beside` forces it. Leave 40 px or more above the wired row.

## Illustrated sheets

```wl
sheet 1100x700 [background=#d9f1ff]
wire_crossings hop
title { title "Lighting circuit" style banner fill #1e5fb4 color #fff }
part B1: bulb [label="Bulb 1", tag, tag_fill=#fff200, label_side=up] at 600,200
wire MCB.L -- SW1.IN [color=RD] pairs MCB.N -- SW1.N [color=BK]
bus L1 [color=RD] { MCB1.IN, MCB2.IN, MCB3.IN }
legend LG { } at 40,560
```

- The banner takes the top 56 px of the sheet: put nothing there (W0401).
- A pair is two wires. Route or `via` the first; the second keeps `gap` px (8) beside it and cannot
  be dragged on its own. Put the label on the first.
- A bus needs all its pins to leave the same way (all `up`, say). It follows its pins when they
  move and is not saved in the layout.
- `legend` with an empty body lists the colours of the wires on its sheet; give it `RD "text"`
  entries to say what each means. It is dragged like a note.

## Libraries and artwork

- A partdef pin may exit `up` or `down` as well as `left` or `right`, such as a sensor above a
  header with pins on its bottom edge: `pin SDA at 48,72 exit down`.
- `import "parts.wlib"` is looked up beside the file, then in each `--lib` folder.
- A `partdef` with `svg "x.svg"` and `size W x H` draws that picture. `layer back` puts it under
  the wires, for outlines and backdrops.
- A `module` groups parts and connectors into one object with `port`s; place it with
  `use BK: name at x,y` and wire `BK.port`.

## Pins with no wire

`check` reports W0205 once for each component with pins that nothing reaches. Add the missing wire.
List a pin as `unused` only when you know it is meant to stay open; if you are not sure, ask the
user. Do not add `unused` just to silence the warning.

## Warnings about the drawing

| Code | Meaning | Usual fix |
|---|---|---|
| W0401 | Two boxes or labels overlap | Move one with `at`, or move the label with `label_at` |
| W0402 | A wire runs through a box or a label | Move the box, or route the wire with `via` |
| W0403 | Something is off the sheet | Move it, or use a larger `sheet` |

Sizes of text are estimated, so a finding of a few pixels may look acceptable on screen.
