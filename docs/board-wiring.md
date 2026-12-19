# Board wiring in Wireloom

Start with a modern KiCad PCB file. The CLI reads it directly. The board and cards are SVG assets generated in memory, so a project can consist of just the PCB and a short .wl file.

    wireloom inspect controller.kicad_pcb --connectors
    wireloom init --kicad controller.kicad_pcb -o controller.wl
    wireloom check controller.wl --summary
    wireloom preview controller.wl --width 1200
    wireloom build controller.wl --format html,svg,png,pdf --png-width 4096 --pdf-size a3

The starter refuses to overwrite an existing script. Inspect lists pad numbers and nets. Review the starter against the schematic and the fitted assembly. It guesses a cable for known USB and Ethernet footprints and assigns generic, numbered terminals elsewhere.

## Example

    board PCB "controller.kicad_pcb"
    board_title "Pump controller"
    board_options scale=10 gap=96 tracks=subtle silk=show
    palette SIG=#008577, J2.VCC=#ce4937
    interface sensor [1:0V@GND,2:SIG,3:VCC@+24V]
    attach S: pressure_sensor to PCB.J25 "Pressure" using sensor
    attach PSU: dc_supply to PCB.J2 "DC supply" [1:0V,2:VCC]
    attach LAN: ethernet_switch to PCB.J3 "LAN"
    annotate PCB.J1 "SWD"

See [the full ControllerGateway example](../examples/controllergateway.wl). Put it beside the corresponding Rev1 PCB file or change its first line. Paths are relative to the script. Use forward slashes on Windows.

The equivalent expanded board declaration is

    board PCB {
        source "controller.kicad_pcb"
        view top
        style illustrated
        scale 10
        gap 96
        tracks subtle
        silkscreen show
    }

Board scripts automatically size the sheet. Use one board per root script. The wl-illustrated crate processes these declarations after one macro expansion pass. It shares the syntax scanner with the macro expander, so multiline literals and comments cannot start new declarations. Keep extended declarations in the entry script. Imported libraries still use the standard grammar. The CLI exposes the generated declarations through expand. Its generated SVG references exist in memory during compilation.

### Pin order and colours

- Mappings use KiCad pad numbers. A complete mapping is required when you supply one. Missing, unknown and duplicate pads are errors. Omitting the mapping labels each terminal by number.
- An optional @net after a role requires an exact match to the KiCad net name. This catches pin swaps on later boards. It does not check voltage tolerance, isolation, conductor sizing or device ratings.
- The industrial palette is the default. Override roles with comma-separated ROLE=#rrggbb entries. Connector-specific entries such as J2.VCC take precedence. Colours are illustrative.
- A mapped physical connection has endpoints such as `PCB.J25P1` and `S.P1:0V`. The external endpoint includes both the pad number and role. Repeated grounds stay distinct and a role change appears in export and diff even if both wires have the same colour. Unmapped numbered terminals retain their old names. Re-export older mapped wire lists and review any saved routes that reference the previous endpoint IDs. USB and Ethernet use one Cable endpoint for a complete cable. The compiler checks USB and Ethernet device families against recognized footprint names. A USB or Ethernet cable cannot attach to a generic terminal. This is a footprint check, not an electrical rating check.
- The importer uses front footprints and Edge.Cuts, including rectangles, lines, polygon edges and arcs sampled along the circle through start, midpoint and end, including extrema. It reads top copper segments and board-level silkscreen text. Component bodies are stylized from pads and courtyards. Open contours use a rectangular fallback.
- The nearest edge within 16 mm determines placement. Append side left, side right, side up or side down to override. Internal headers and overlapping pad projections can use annotate. Connector discovery uses numbered J, X, CN and P references. An explicit attach can reference another footprint.
- The board scale is pixels per mm from 2 to 50. Positions snap to a four-pixel grid. Increase scale for crowded boards. Gap is 16 to 2000 pixels. Hide copper or text with tracks=hide or silk=hide.
- Override a component by footprint name substring with e.g. footprint_style "IRM90" supply. Supported values include supply, relay, capacitor, resistor, ic, terminal_block and hidden. The first matching rule wins.

### Views and output

    wireloom build controller.wl --view illustrated
    wireloom build controller.wl --view harness -o harness.html
    wireloom build controller.wl --view schematic -o schematic.html
    wireloom arrange controller.wl --optimize

Illustrated draws a component-side view. Harness retains physical connector order with simplified internals. Schematic lays out logical external connections by connector and pin number. Internal PCB circuits and annotation markers do not appear in the schematic. Use board_options view=schematic to persist a view. Both CLI overrides and script settings select filenames by effective view. The illustrated view uses controller.html and controller.layout.json. Harness uses controller.harness.html and controller.harness.layout.json. Schematic uses controller.schematic.html and controller.schematic.layout.json. Existing script-selected layouts may need renaming. Explicit -o and --layout paths still take priority.

Arrange generates a separate .arranged.html without applying saved positions. Optimize reduces gaps and compares two order-preserving packing directions per edge. It scores lateral travel and a bend penalty per conductor, so moving a single lead can be preferable to moving a bundle. This is a placement heuristic. The existing router handles wire paths.

Build defaults to interactive HTML. Use a single format with -o. Native SVG, PDF and PNG also work with ordinary .wl scripts. The PDF contains one canvas, including stacked sheets for a multi-page script. Use --pdf-size a3 or a4 to fit the canvas to paper. PNG output is limited to 64 megapixels. Text metrics depend on available system fonts. Preview writes .preview.png.

## Device library

Use these names as the device type in attach, or draw an icon inside artwork. Related devices share illustrations. Unknown types are rejected. Use terminal for an explicitly generic device. The category selects artwork. Use a mapping for electrical roles.

| Family | Device names |
|---|---|
| Power | dc_supply, ac_supply, battery, transformer, fuse |
| Sensors | pressure_sensor, position_sensor, humidity_sensor, flow_sensor, flowmeter, gauge, pt100, thermistor, electrode, level |
| Controls | button, digital_input, stop_switch, mains_switch, limit_switch, selector, relay_contact |
| Loads | solenoid, relay_coil, motor, pump, valve, rgb_strip, lamp, spotlight, led, indicator |
| Communications | usb, laptop, ethernet_switch, ethernet_device, rs485_device, can_device, uart_adapter, debugger, oscilloscope |
| Components | terminal, resistor, capacitor, diode, transistor |

## Shortcuts for any root script

    sheet 800x500
    artwork Meter 120 x 96 {
        circle 60,42 radius 34 fill white
        line 60,42 to 83,22 color blue width 4
        pins down A,B
    }
    template meter(id,x)
    part @{id}: Meter at @{x},80
    endtemplate
    instantiate meter(M1,80)
    instantiate meter(M2,360)
    connect M1[A,B] -- M2[B,A] colors RD,BU

Template arguments are comma-separated text. Calls cannot nest. Inside an ordinary partdef, distribute down 120 96 A,B produces the same evenly spaced pins for a 120 by 96 body. A compact connection can also be written as

    connect M1 -- M2 {
        map A:B,B:A
        colors RD,BU
    }

A single colour applies to all wires. Pin lists must have equal length. Colours are optional.

### Artwork command examples

    artwork Gauge 160 x 120 {
        gradient panel white #dbe6ef
        rect 0,0 size 160,120 fill @panel
        ellipse 80,60 70,48 white
        group 80,60 0
        icon gauge
        end
        text 80,112 12 black "Pressure"
        pins down GND,SIG,VCC
    }

Other primitives include polygon blue 0,0 30,0 15,20, path red "M0 0 L10 0 L10 10 Z" and arc 10,30 50,30 20 black 2. A group takes a translation and an angle in degrees. Mirror with mirror x or mirror y. Close each transform with end. Use integer coordinates and named SVG colours or six-digit hex values.
