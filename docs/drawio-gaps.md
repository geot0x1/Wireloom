# What Wireloom needs to replace draw.io

On 2026-12-16 we scanned every diagram in `workspace/documents`: 59 `.drawio` files (each one page)
and their 73 exported PDFs. This file lists what those diagrams draw that Wireloom cannot draw yet,
how often each thing occurs, and a proposed order for adding them.

The syntax below is a first proposal, to be settled in `design.md` before each feature is built.

## 1. What the diagrams are

| Kind | Files | Examples |
|---|---|---|
| Vehicle installation sheets: BK4000TG, sensors, fuse, antenna, notes | 22 | Drum Spinning (6), brinks, mathios, pyramis, samos, titan, dimos_viannou, TaxiProject, BK4000TG_CE |
| Electrical panel sheets: device in a cabinet, DIN terminals, PSU, opto modules | 13 | ΔΕΗ Ανανεώσιμες (6), ΔΕΔΔΗΕ (7) |
| Cable and internal connection sheets, 2 pages on one canvas | 3 | costa_navarino |
| Pinout sheets: connector faces, wire colour per cavity, LEDs | 6 | canlink_r1, pct_can_bus (2), brinks_obd2, PCT_BK4000TG, CL_CAN_Bus_Sensor |
| Small boards and modules | 9 | air_meter_pico (2), wiznet_rfid (2), myconian, andreas, solar_panel, current_limiter, undervoltage |
| Block and network diagrams | 5 | kleeman (2), bk_psu, brinks_mqtt, titan.drawio |
| Not wiring: flowchart, UML state chart, photo guide | 3 | titan_silo_gateway_flowchart, tital_diagram_uml, Costa_Navarino relay guide |

Every sheet carries the same BK title block: logo, title, date, schematic version, status, page.

## 2. Already covered

- Connectors with face grids, `X` for unused cavities, key tab: all BK4000TG sheets.
- Raster artwork: `partdef … svg "x.png"` takes PNG and JPEG. 53 files use photos;
  there are 58 distinct images, and the BK logo alone is in 48 files.
- Free text, headings, boxed and caution notes, `theme installer`, labels along wires.
- Title block with a logo column (`style side`).

## 3. Missing features, most used first

"Files" counts the drawio files that use the feature.

| # | Feature | Files | Today |
|---|---|---|---|
| 1 | Wire ends with no part: `24V DC`, `GND`, `ΓΕΙΩΣΗ →` | 44 | **done**: `end "text"` (design.md §2.6); the arrow is #7 |
| 2 | Wire colour names written for you (ΚΟΚΚΙΝΟ, ΜΑΥΡΟ …) | 43 | **done**: `wire_labels colour el` (design.md §2.5) |
| 3 | Multi-core cables: grey sheath, cores `#1…#n` at both ends, name `Cable 7x0.5` | 18 | **done**: `cable` (design.md §2.7); no jacket style |
| 4 | Plain boxes with named pins on their edges (PSU, LED, PICO2, opto, control unit) | ~30 | **done**: `block` (design.md §2.9) |
| 5 | Nets with several junction dots along a bus (24V and GND rails) | 19 | **done**: `splice` blocks (design.md §2.8) |
| 6 | Text style: bold, italic, colour, size, rotation, alignment | ~50 | **done** for notes (design.md §2.10); no mixed styles in one note |
| 7 | Wire line style: arrowheads, dashed, rounded corners, curves, width | 20 / 23 / 11 | **done**: `arrow`, `line`, `corner`, `width` (design.md §2.10) |
| 8 | Frames: dashed regions with a title around parts (`Transmitter`, `Optional`) | 18 | **done**: `frame` (design.md §2.11) |
| 9 | Notes with leader lines to a part or region (dashed callouts) | 8 | **done**: `leader` (design.md §2.11) |
| 10 | Rotating and mirroring parts | ~15 | **rotation done**: `rotate=90` (design.md §2.5); no mirroring yet |
| 11 | Title block fields: `status`, customer line, contact text | all | **done**: `status`, `customer` (design.md §2.5). Contact text stays a `note` |
| 12 | Images without pins, placed directly (drum, PCB render, cable cross-section) | ~20 | **done**: `image` (design.md §2.9) |
| 13 | Several sheets in one file, `Page 1/2`, `2/2` | 3 | **done**: `page` blocks (design.md §2.14) |
| 14 | Tables: installer form (S/N, location …), signal list | 5 | **done**: `table` (design.md §2.12) |
| 15 | Pinout colour flags: the wire colour drawn beside each cavity | 2 | **done** by hand: `tag` wires to `end ""` (design.md §2.13) |
| 16 | Terminal blocks: numbered DIN screw terminals, wires above and below | 7 | **done**: `style terminal` (design.md §2.15) |
| 17 | Connector shells and pads: OBD2 D-shape, round header pads (J2), LEDs | 4 | **done**: `style pads`, `shell` (design.md §2.15); LEDs are library parts |
| 18 | The same connector drawn twice (front and back, or loose and in the device) | 4 | **done**: `show` (design.md §2.15) |
| 19 | Sheet sizes Letter and custom | 5 | **done**: `Letter`, `sheet WxH` (design.md §2.5) |
| 20 | Inline wire tags: a coloured pill on the wire with the colour name | 3 | **done**: `tag` (design.md §2.13) |

Symbols are **library work, not compiler work**: fuse (exists), resistor, antenna, signal ground,
protective earth, high-voltage sign, diode, coil, automotive relay (30/85/86/87), battery,
thermostat, cable gland, cloud. They go in `output/libraries/` once rotation (#10) exists.

## 4. Proposed syntax

### 4.1 Free wire ends (#1)

Built. See design.md §2.6.

### 4.2 Colour names (#2)

Built. See design.md §2.5.

### 4.3 Cables (#3)

Built. See design.md §2.7. A thick cable with no sheath block, as in the ΔΕΔΔΗΕ sheets, is not:
it would be `[style=jacket]`.

### 4.4 Boxes with pins (#4)

Built. See design.md §2.9.

### 4.5 Rails with several dots (#5)

Built. See design.md §2.8.

### 4.6 Styles (#6, #7)

Built. See design.md §2.10.

### 4.7 Frames and leaders (#8, #9)

Built. See design.md §2.11.

### 4.8 Other items

Built. See design.md §2.5 and §2.9 to §2.15.

## 5. Order

Steps A to E were built on 2026-12-16. Still open: mirrored parts, a jacket
style for cables, mixed styles within one note, and the library work.

| Step | Contents | Gets us |
|---|---|---|
| A | #1 free ends, #2 colour names, #11 title fields, #10 rotation, #19 sheet sizes | most vehicle sheets without workarounds |
| B | #3 cables, #5 rails | drum spin, titan, costa, samos, solar |
| C | #4 blocks, #6 text style, #7 line styles, #12 images | panel sheets, boards, block diagrams |
| D | #8 frames, #9 leaders, #14 tables, #20 wire tags | brinks control unit, myconian, ΔΕΔΔΗΕ forms |
| E | #13 pages, #15–#18 pinout features | costa (2 pages), pinout sheets |
| Lib | symbols and the 58 photos, taken out of the drawio files | all |

Each step follows the existing rules: Rust and the JS viewer route alike, new elements get stable IDs
in `.layout.json`, and a saved layout keeps working.

## 6. Out of scope

- **Flowcharts and UML state charts** (titan_silo_gateway_flowchart, tital_diagram_uml). They need
  decision diamonds, swimlanes and automatic layered layout, not wiring. Mermaid or draw.io suit
  them better. Decided 2026-12-16.
- **Photo guides** (Costa_Navarino relay per vehicle type): pictures with paragraphs of text. This is
  a document, not a diagram.
- **Dimension drawings** (costa enclosure, 160 mm × 80 mm): in our files these are pictures. They
  stay pictures (#12).
