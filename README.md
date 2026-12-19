# Wireloom

**Write what connects to what. Get an interactive wiring diagram.**

Wireloom compiles a small wiring language (`.wl`) into a single self-contained HTML file. The
file holds a diagram you can drag around, re-route and print. The script keeps the connectivity.
A `.layout.json` sidecar, saved from the viewer, keeps the geometry.

It draws harness drawings, house installation sheets, circuit sketches, block diagrams and
illustrated how-to sheets from the same language.

<p align="center">
  <img src="docs/img/rpi5_weather_station.png" alt="Raspberry Pi 5 weather and security station wiring diagram" width="860">
</p>

## KiCad board wiring

Generate a component-side wiring diagram from a PCB and short device assignments.
The [board wiring guide](docs/board-wiring.md) covers the three views, artwork primitives,
connector mapping and the [ControllerGateway example](examples/controllergateway.wl).

```sh
wireloom inspect board.kicad_pcb --connectors
wireloom init --kicad board.kicad_pcb
wireloom preview board.wl
wireloom build board.wl --format html,svg,png,pdf
```

## Gallery

### Electrical installation: a house panel

Surge protector, meter, isolator and RCCB feed a live bus bar, a neutral bar and an earth bar.
Nine breakers supply nine circuits. Wire colours follow the IEC 60757 codes, and the wire sizes
run along the wires.

<p align="center">
  <img src="docs/img/house_panel.png" alt="House electrical panel" width="860">
</p>

### Illustrated sheet: solar power system

Coloured paper, a banner title, artwork for the parts and a legend. The layout suits an
installer's sheet.

<p align="center">
  <img src="docs/img/solar_system.png" alt="Solar panel wiring diagram" width="760">
</p>

### Simple circuits: lighting and a two-way switch

Small sheets work as well. These two use `theme installer`, which hides IDs and pin names and keeps
only what a person fitting the wires needs.

<p align="center">
  <img src="docs/img/lighting_circuit.png" alt="Lighting circuit" width="400">
  &nbsp;
  <img src="docs/img/two_way_switch.png" alt="Two-way switch wiring" width="440">
</p>

## What it looks like in code

```wl
sheet A4 landscape

title { title "Pump harness"  version "1"  date "2026-01-31" }

partdef sensor {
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
```

## Features

- **Connectors, parts, wires, nets, cables and bus bars.** Colours are IEC codes (`RD`, `BU`,
  `GNYE`, `RD/WH`) or `#rrggbb`.
- **Pin headers and face connectors**, with fill order, cavity numbering and mating or rear view.
- **Reusable libraries** of parts and modules, with SVG artwork.
- **Block diagrams, frames, tables, notes, legends** and multi-page sheets.
- **Looks:** standard or `installer` theme, banner titles, coloured paper, name tags, wire hops,
  rotated labels.
- **Checks:** electrical rule checks, pins left without a wire, and warnings about overlaps,
  wires through boxes and items off the sheet.
- **Interactive viewer:** drag parts, drag wire segments, move labels, zoom, print. Everything is
  inline SVG, so the page still prints with JavaScript off.

## Quick start

```sh
cargo run -- build harness.wl --lib <dir>     # → harness.html
cargo run -- check harness.wl --lib <dir>     # validate only
cargo run -- parts harness.wl --lib <dir>     # list the parts you can use
```

1. Open the HTML and rearrange the drawing.
2. Press **Save layout** (Ctrl+S) and put `harness.layout.json` next to the `.wl` file.
3. Rebuild. Your arrangement is kept, and only new or changed connections are placed and routed
   automatically.

The layout file belongs to the people who arrange the sheet: only the viewer writes it, and a saved
position wins over the script's `at`. `check` and `build` say when the script's position has no
effect (N0301) and when a script change would drop part of the arrangement (W0302).
`--deny-layout-loss` makes that an error. See [Who owns the layout](docs/design.md#55-who-owns-the-layout).

`import "std/parts.wlib"` is searched relative to the importing file, then in each `--lib <dir>`,
then in `$WIRELOOM_LIB`, then in `./lib`. See
[Libraries of reusable objects](docs/design.md#221-libraries-of-reusable-objects).

## Documentation

- [docs/authoring.md](docs/authoring.md): how to write a script. Start here.
- [docs/design.md](docs/design.md): the DSL, the IR, the layout schema, the ERC codes and the
  milestones.

## Workspace

| crate | role |
|---|---|
| `wl-syntax` | spans, diagnostics, chumsky parser, AST |
| `wl-core` | IR, imports, lowering, ERC |
| `wl-layout` | `.layout.json`, placement, orthogonal routing, merge |
| `wl-render` | `Backend` trait, SVG writer, HTML backend + `viewer/` (JS/CSS) |
| `wireloom` | CLI (clap + ariadne) |

The viewer's router (`crates/wl-render/viewer/viewer.js`) mirrors
`crates/wl-layout/src/route.rs`. `cargo test` checks that the two agree, which needs Node.js.
