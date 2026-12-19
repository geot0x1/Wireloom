use super::*;
pub const DARK: &str = "#152c40";
pub const WHITE: &str = "#ffffff";
pub const STEEL: &str = "#afc3cf";

pub fn rect(x: i32, y: i32, w: i32, h: i32, r: i32, c: &str) -> String {
    format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{c}"/>"#)
}
pub fn dot(x: i32, y: i32, r: i32, c: &str) -> String {
    format!(r#"<circle cx="{x}" cy="{y}" r="{r}" fill="{c}"/>"#)
}
pub fn text(x: i32, y: i32, t: &str, z: i32, c: &str) -> String {
    format!(
        r#"<text x="{x}" y="{y}" text-anchor="middle" font-family="Arial, DejaVu Sans, sans-serif" font-size="{z}" font-weight="700" fill="{c}">{}</text>"#,
        esc(t)
    )
}
pub fn group(x: i32, y: i32, r: f64, s: &str) -> String {
    format!(r#"<g transform="translate({x} {y}) rotate({r})">{s}</g>"#)
}
pub fn line((x, y): (i32, i32), (u, v): (i32, i32), w: i32, c: &str) -> String {
    format!(r#"<path d="M{x} {y}L{u} {v}" stroke="{c}" stroke-width="{w}"/>"#)
}
pub fn icon(kind: &str) -> Result<String, String> {
    if kind == "terminal" {
        return Ok(terminal_icon());
    }
    Ok(match kind {
        "pressure_sensor" | "position_sensor" | "flow_sensor" | "humidity_sensor" | "flowmeter"
        | "gauge" => include_str!("icons/gauge.svg"),
        "usb" | "laptop" | "debugger" | "uart_adapter" | "oscilloscope" => {
            include_str!("icons/laptop.svg")
        }
        "ethernet_switch" | "ethernet_device" | "rs485_device" | "can_device" => {
            include_str!("icons/network.svg")
        }
        "pt100" | "thermistor" => include_str!("icons/probe.svg"),
        "electrode" | "level" => include_str!("icons/electrode.svg"),
        "rgb_strip" => include_str!("icons/rgb.svg"),
        "relay_coil" | "solenoid" | "valve" | "transformer" => include_str!("icons/coil.svg"),
        "digital_input" | "stop_switch" | "mains_switch" | "button" | "limit_switch"
        | "selector" => include_str!("icons/button.svg"),
        "lamp" | "spotlight" | "led" | "indicator" => include_str!("icons/lamp.svg"),
        "dc_supply" => include_str!("icons/supply.svg"),
        "motor" | "pump" | "ac_supply" => {
            return Ok(dot(0, 0, 42, DARK)
                + &text(
                    0,
                    13,
                    match kind {
                        "motor" => "M",
                        "pump" => "P",
                        _ => "~",
                    },
                    40,
                    WHITE,
                ));
        }
        "relay_contact" => {
            return Ok(line((-40, 18), (27, -18), 7, DARK)
                + &dot(-40, 18, 8, DARK)
                + &dot(40, 18, 8, DARK));
        }
        "battery" | "capacitor" => {
            return Ok(rect(-25, -36, 8, 72, 1, DARK) + &rect(17, -30, 8, 60, 1, DARK));
        }
        "resistor" | "fuse" => {
            return Ok(line((-55, 0), (55, 0), 5, DARK)
                + &rect(-35, -15, 70, 30, 4, DARK)
                + &rect(-30, -10, 60, 20, 2, STEEL));
        }
        "diode" => {
            return Ok(line((-50, 0), (50, 0), 5, DARK)
                + r##"<path d="M-25 -26L20 0L-25 26Z" fill="#152c40"/>"##
                + &rect(20, -26, 5, 52, 1, DARK));
        }
        "transistor" => return Ok(dot(0, 0, 39, DARK) + &text(0, 12, "Q", 36, WHITE)),
        _ => {
            return Err(format!(
                "unknown device type {kind}; use terminal for a generic device"
            ));
        }
    }
    .into())
}
fn terminal_icon() -> String {
    rect(-50, -22, 100, 44, 6, "#379866") + &dot(-24, 0, 13, STEEL) + &dot(24, 0, 13, STEEL)
}

pub fn board(p: &Project, b: &Board, w: i32, h: i32) -> String {
    let scale = p.scale;
    let xy = |v: Point| {
        (
            ((v.x - b.origin.x) * scale).round() as i32,
            ((v.y - b.origin.y) * scale).round() as i32,
        )
    };
    if p.view == View::Schematic {
        return String::new();
    }
    let fill = if p.view == View::Harness {
        "#d9e5ed"
    } else {
        "#14634f"
    };
    let mut s = outline(b.edges.iter().map(|(a, z)| (xy(*a), xy(*z))), fill)
        .unwrap_or_else(|| rect(0, 0, w, h, 16, DARK) + &rect(4, 4, w - 8, h - 8, 12, fill));
    if p.view == View::Harness {
        s += &text(w / 2, h / 2, &p.title, 44, DARK);
        return s;
    }
    if p.tracks {
        for &(a, z, width) in &b.tracks {
            s += &line(xy(a), xy(z), (width * scale).max(1.) as i32, "#24735e")
        }
    }
    if p.silk {
        for (at, r, label) in &b.silk {
            let (x, y) = xy(*at);
            for (i, t) in label.lines().enumerate() {
                s += &group(x, y, *r, &text(0, i as i32 * 15, t, 13, "#efe6ac"))
            }
        }
    }
    for f in &b.footprints {
        let (x, y) = xy(f.at);
        s += &group(x, y, f.angle, &component(p, f));
    }
    s
}
fn component(p: &Project, f: &Footprint) -> String {
    let sc = |v: f64| (v * p.scale).round() as i32;
    let name = f.name.as_str();
    let mut s = String::new();
    for pad in &f.pads {
        let (w, h) = (sc(pad.size.x), sc(pad.size.y));
        s += &group(
            sc(pad.at.x),
            sc(pad.at.y),
            pad.angle - f.angle,
            &rect(-w / 2, -h / 2, w, h, 1, STEEL),
        );
    }
    let r = &f.reference;
    let style = p
        .styles
        .iter()
        .find(|(pat, _)| name.contains(pat))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    if style == "hidden" {
        return String::new();
    }
    if name.contains("MountingHole") {
        return dot(0, 0, sc(2.8), STEEL) + &dot(0, 0, sc(2.2), "#edf3f7");
    }
    if style == "capacitor"
        || name.contains("Radial")
        || name.contains("CP_Elec")
        || r.starts_with("BT")
    {
        return round_component(f, p.scale);
    }
    if style == "terminal_block" || (f.connector() && connection::connector_kind(f) == "terminal") {
        for pad in f.pins() {
            s += &dot(sc(pad.at.x), sc(pad.at.y), 5, "#fbd26f")
        }
        return s;
    }
    package(f, p.scale, style, s)
}

fn round_component(f: &Footprint, scale: f64) -> String {
    let sc = |v: f64| (v * scale).round() as i32;
    let r = &f.reference;
    let name = f.name.as_str();
    let x = if r.starts_with("BT") {
        0
    } else {
        sc(f.pads.iter().map(|p| p.at.x).sum::<f64>() / f.pads.len().max(1) as f64)
    };
    let radius = if r.starts_with("BT") {
        sc(10.)
    } else if name.contains("D18.") {
        sc(9.)
    } else {
        f.courtyard.map(|(a, b)| sc((b.y - a.y) / 2.)).unwrap_or(40)
    };
    dot(x, 0, radius, DARK) + &dot(x, 0, (radius - 4).max(1), STEEL) + &text(x, 9, "+", 28, DARK)
}

fn package_style<'a>(f: &'a Footprint, style: &str, w: i32) -> (&'static str, &'a str) {
    let r = &f.reference;
    let name = f.name.as_str();
    if style == "resistor" {
        ("#182930", "")
    } else if style == "ic" {
        (DARK, r.as_str())
    } else if r.starts_with("PS") || style == "supply" {
        ("#243841", name.split(':').next_back().unwrap_or(r))
    } else if r.starts_with("REL") || style == "relay" {
        ("#2771a0", r.as_str())
    } else if f.connector() {
        (STEEL, if name.contains("USB") { "USB" } else { "RJ45" })
    } else if r.starts_with('F') {
        ("#8099ae", r.as_str())
    } else if r.starts_with('C') {
        ("#bd9969", "")
    } else if r.starts_with('U') && w > 60 {
        (DARK, r.as_str())
    } else {
        ("#182930", "")
    }
}

fn package(f: &Footprint, scale: f64, style: &str, mut s: String) -> String {
    let sc = |v: f64| (v * scale).round() as i32;
    let r = &f.reference;
    let Some((a, b)) = f.courtyard else { return s };
    let (w, h) = (sc(b.x - a.x) - 6, sc(b.y - a.y) - 6);
    if w < 3 || h < 3 {
        return s;
    }
    let (x, y) = (sc(a.x) + 3, sc(a.y) + 3);
    let (color, label) = package_style(f, style, w);
    s += &rect(x, y, w, h, 4, color);
    if r.starts_with("SW") {
        s += &dot(x + w / 2, y + h / 2, w.min(h) / 3, "#f0b844")
    }
    if !label.is_empty() {
        let z = (w * 3 / (label.len() as i32 * 2)).min(h / 2).clamp(7, 48);
        let rotation = if f.angle.abs() == 180. || (f.angle.abs() == 90. && h > w) {
            -f.angle
        } else {
            0.
        };
        let z = if rotation.abs() == 90. {
            z.min(h * 3 / (label.len() as i32 * 2))
        } else {
            z
        };
        s += &group(
            x + w / 2,
            y + h / 2,
            rotation,
            &text(
                0,
                z / 3,
                label,
                z,
                if color == STEEL { DARK } else { WHITE },
            ),
        )
    }
    s
}

/// Join unordered Edge.Cuts segments in either direction, including interior cutouts.
fn outline(segments: impl Iterator<Item = ((i32, i32), (i32, i32))>, fill: &str) -> Option<String> {
    use std::fmt::Write;
    let mut neighbours: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (a, b) in segments.filter(|(a, b)| a != b) {
        neighbours.entry(a).or_default().push(b);
        neighbours.entry(b).or_default().push(a);
    }
    if neighbours.is_empty() || neighbours.values().any(|v| v.len() != 2) {
        return None;
    }
    let mut path = String::new();
    while let Some((start, edges)) = neighbours.pop_first() {
        write!(path, "M{} {}", start.0, start.1).ok()?;
        let (mut prev, mut next) = (start, edges[0]);
        while next != start {
            write!(path, "L{} {}", next.0, next.1).ok()?;
            let pair = neighbours.remove(&next)?;
            (prev, next) = (next, if pair[0] == prev { pair[1] } else { pair[0] });
        }
        path.push('Z');
    }
    Some(format!(
        r#"<path d="{path}" fill="{fill}" fill-rule="evenodd" stroke="{DARK}" stroke-width="5"/>"#
    ))
}
