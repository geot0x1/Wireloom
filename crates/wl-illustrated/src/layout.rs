use super::*;
use art::*;

pub(super) fn side(b: &Board, f: &Footprint) -> &'static str {
    let x = f.at.x - b.origin.x;
    let y = f.at.y - b.origin.y;
    let (dist, name) = [
        (x, "left"),
        (b.size.x - x, "right"),
        (y, "up"),
        (b.size.y - y, "down"),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .unwrap();
    if dist > 16. { "internal" } else { name }
}
fn snap(v: f64) -> i32 {
    (v / 4.).round() as i32 * 4
}
fn color<'a>(p: &'a Project, role: &str) -> &'a str {
    if let Some(c) = p.colors.get(role) {
        return c;
    }
    match role {
        "GND" | "ISO" | "0V" | "COM" | "-" => "#425667",
        "VCC" | "R" | "+" | "+24" | "24V" | "+24V" => "#ce4937",
        "N" | "B" | "RJ45" | "USB-C" | "2" => "#2466ad",
        "PE" => "#299548",
        "L" | "L'" | "NC" | "1" | "OUT" => "#bf621b",
        "IN" | "D2" => "#7452a8",
        _ => "#008577",
    }
}
use connection::Contact;
struct Port<'a> {
    device: &'a Device,
    reference: &'a str,
    pads: Vec<Contact>,
    mid: i32,
    center: i32,
    length: i32,
}

fn port<'a>(
    p: &Project,
    b: &Board,
    f: &'a Footprint,
    d: &'a Device,
    vertical: bool,
) -> Result<Port<'a>, String> {
    let mut pads = connection::contacts(f, d)?;
    for pad in &mut pads {
        let x = snap((pad.at.x - b.origin.x) * p.scale);
        let y = snap((pad.at.y - b.origin.y) * p.scale);
        (pad.pos, pad.depth) = if vertical { (x, y) } else { (y, x) };
    }
    pads.sort_by_key(|v| v.pos);
    if pads.windows(2).any(|w| w[0].pos == w[1].pos) {
        return Err(format!(
            "{} pads overlap in projection; use a cable device or annotate",
            f.reference
        ));
    }
    let start = pads[0].pos;
    let end = pads.last().unwrap().pos;
    let mid = snap(f64::from(start + end) / 2.);
    let length = (((end - start + 68).max(if vertical { 128 } else { 160 }) + 7) / 8) * 8;
    Ok(Port {
        device: d,
        reference: &f.reference,
        pads,
        mid,
        center: mid,
        length,
    })
}

fn space(ports: &mut [Port<'_>], limit: i32, optimize: bool) -> Result<(), String> {
    ports.sort_by_key(|v| v.mid);
    let gap = if optimize { 8 } else { 12 };
    let mut end = 0;
    for v in ports.iter_mut() {
        v.center = v.mid.max(end + v.length / 2);
        end = v.center + v.length / 2 + gap;
    }
    end = limit;
    for v in ports.iter_mut().rev() {
        v.center = v.center.min(end - v.length / 2);
        end = v.center - v.length / 2 - gap;
    }
    if end < -gap {
        return Err("devices do not fit along edge; increase board_options scale".into());
    }
    if optimize {
        optimize_offsets(ports, limit, gap)
    }
    Ok(())
}
/// Compare both greedy packing orders. A card displaced from its pad row
/// adds horizontal or vertical travel and two bends to each conductor.
fn optimize_offsets(ports: &mut [Port<'_>], limit: i32, gap: i32) {
    let mut end = limit;
    let mut reverse = Vec::with_capacity(ports.len());
    for v in ports.iter().rev() {
        let center = v.mid.min(end - v.length / 2);
        end = center - v.length / 2 - gap;
        reverse.push(center);
    }
    reverse.reverse();
    let mut start = 0;
    for (v, c) in ports.iter().zip(&mut reverse) {
        *c = (*c).max(start + v.length / 2);
        start = *c + v.length / 2 + gap;
    }
    let cost = |v: &Port<'_>, x: i32| {
        let travel = i64::from((v.mid - x).abs());
        (travel + if travel > 0 { 16 } else { 0 }) * v.pads.len() as i64
    };
    let gain: i64 = ports
        .iter()
        .zip(&reverse)
        .map(|(v, &x)| cost(v, v.center) - cost(v, x))
        .sum();
    if gain > 0 {
        for (port, center) in ports.iter_mut().zip(reverse) {
            port.center = center
        }
    }
}

struct Drawing<'a> {
    id: &'a str,
    size: (i32, i32),
    at: (i32, i32),
    gap: i32,
    board: String,
    pins: String,
    wires: String,
}
struct Card<'a> {
    dir: &'a str,
    size: (i32, i32),
    body: String,
    endpoints: String,
    scale: f64,
}
impl Card<'_> {
    fn vertical(&self) -> bool {
        matches!(self.dir, "up" | "down")
    }
    fn before(&self) -> bool {
        matches!(self.dir, "left" | "up")
    }
    fn background(&self, port: &Port<'_>, view: View) -> String {
        let d = port.device;
        let r = port.reference;
        let (cw, ch) = self.size;
        let before = self.before();
        let vertical = self.vertical();
        let accent = match d.kind.as_str() {
            "mains_switch" | "ac_supply" | "spotlight" => "#a53634",
            "solenoid" | "digital_input" => "#7452a8",
            "relay_contact" | "relay_coil" | "stop_switch" => "#b75d1c",
            "laptop" | "ethernet_device" | "ethernet_switch" | "rs485_device" => "#2466ad",
            _ => "#08796e",
        };
        let mut card = rect(0, 0, cw, ch, 14, WHITE);
        let label_size =
            |width: i32| (width * 3 / (d.label.chars().count().max(1) as i32 * 2)).clamp(10, 25);
        if vertical {
            card += &rect(0, if before { 0 } else { ch - 44 }, cw, 44, 10, accent);
            card += &text(cw / 2, if before { 31 } else { ch - 13 }, r, 28, WHITE);
            if view == View::Illustrated {
                card += &group(cw / 2, if before { 105 } else { 137 }, 0., &d.icon)
            } else {
                card += &text(cw / 2, 125, &d.id, 22, accent)
            }
            card += &text(
                cw / 2,
                if before { 184 } else { 74 },
                &d.label,
                label_size(cw - 10),
                DARK,
            );
        } else {
            let left = if before { 0 } else { 100 };
            card += &rect(left, 0, 148, ch, 12, accent);
            card += &text(left + 74, ch / 2 - 9, r, 30, WHITE);
            card += &text(left + 74, ch / 2 + 25, &d.label, label_size(138), WHITE);
        }

        card
    }
    fn place(&self, drawing: &Drawing<'_>, port: &Port<'_>) -> (i32, i32) {
        let (x, y) = drawing.at;
        let (w, h) = drawing.size;
        let gap = drawing.gap;
        let before = self.before();
        let vertical = self.vertical();
        let (cw, ch) = self.size;
        if vertical {
            (
                x + port.center - cw / 2,
                if before { y - gap - ch } else { y + h + gap },
            )
        } else {
            (
                if before { x - gap - cw } else { x + w + gap },
                y + port.center - ch / 2,
            )
        }
    }
}
impl Drawing<'_> {
    fn device(&mut self, p: &mut Project, dir: &str, port: &Port<'_>) {
        let vertical = matches!(dir, "up" | "down");
        let d = port.device;
        let r = port.reference;
        let (cw, ch) = if vertical {
            (port.length, 244)
        } else {
            (248, port.length)
        };
        let pitch = port
            .pads
            .windows(2)
            .map(|p| p[1].pos - p[0].pos)
            .min()
            .unwrap_or(48);
        let terminal_scale = (p.scale / 10.).min(1.).min(f64::from(pitch) / 48.);

        let mut card = Card {
            dir,
            size: (cw, ch),
            body: String::new(),
            endpoints: String::new(),
            scale: terminal_scale,
        };
        card.body = card.background(port, p.view);
        for pad in &port.pads {
            self.contact(p, &mut card, port, pad);
        }
        let before = card.before();
        let offset = if before {
            if d.kind.starts_with("ethernet") {
                132
            } else {
                70
            }
        } else {
            -70
        };
        let depth = port.pads[0].depth + offset;
        let (u, v) = if vertical {
            (port.mid, depth)
        } else {
            (depth, port.mid)
        };
        self.board += &rect(u - 34, v - 16, 68, 32, 7, DARK);
        self.board += &text(u, v + 7, r, 21, WHITE);

        p.wire_lines
            .extend(std::iter::repeat_n(d.line, port.pads.len()));
        p.part(
            &d.id,
            cw,
            ch,
            card.place(self, port),
            card.body,
            &card.endpoints,
        );
    }

    fn contact(&mut self, p: &Project, card: &mut Card<'_>, port: &Port<'_>, pad: &Contact) {
        let (w, h) = self.size;
        let (cw, ch) = card.size;
        let dir = card.dir;
        let vertical = card.vertical();
        let before = card.before();
        let r = port.reference;
        let cable = pad.cable;
        let wire = if cable { 20 } else { 10 };
        let pos = pad.pos;
        let shift = pos - port.mid;
        let role = &pad.role;
        let col = p
            .colors
            .get(&format!("{r}.{role}"))
            .map_or_else(|| color(p, role), String::as_str);
        let (i, j, ei, ej, exit) = match dir {
            "up" => (pos, 0, cw / 2 + shift, ch, "down"),
            "down" => (pos, h, cw / 2 + shift, 0, "up"),
            "left" => (0, pos, cw, ch / 2 + shift, "right"),
            _ => (w, pos, 0, ch / 2 + shift, "left"),
        };
        if vertical {
            card.body += &text(
                ei,
                if before { ch - 17 } else { 30 },
                role,
                (74 / role.chars().count().max(1) as i32).clamp(11, 21),
                col,
            )
        } else {
            card.body += &text(if before { 198 } else { 50 }, ej + 8, role, 21, col)
        }

        self.terminal(card, pad, (i, j), col, p.view);
        let pin = &pad.pin;
        self.pins += &format!("pin {r}P{pin} at {i},{j} exit {dir} ");
        card.endpoints += &pad.endpoint(ei, ej, exit);
        self.wires += &pad.wire(self.id, r, &port.device.id, col, wire);
    }
    fn terminal(
        &mut self,
        card: &Card<'_>,
        pad: &Contact,
        (i, j): (i32, i32),
        col: &str,
        view: View,
    ) {
        let cable = pad.cable;
        let wire = if cable { 20 } else { 10 };
        let pos = pad.pos;
        let vertical = card.vertical();
        let role = &pad.role;
        let (u, v) = if vertical {
            (pos, pad.depth)
        } else {
            (pad.depth, pos)
        };
        self.board += &line(
            (i, j),
            if cable {
                (i + (u - i) / 4, j + (v - j) / 4)
            } else {
                (u, v)
            },
            wire,
            col,
        );
        if cable && view == View::Harness {
            self.board += &rect(u - 34, v - 24, 68, 48, 6, DARK);
            self.board += &text(u, v + 6, role, 16, WHITE);
            self.board += &line((i, j), (u, v), 4, col);
        }
        if !cable {
            let terminal = rect(-23, -38, 46, 76, 4, "#63be80")
                + &dot(0, -10, 18, DARK)
                + &dot(0, -10, 14, STEEL)
                + &line((-8, -2), (8, -18), 4, DARK)
                + &text(0, 32, &pad.pin, 18, DARK);
            let scale = card.scale;
            self.board += &group(
                u,
                v,
                if vertical { 0. } else { 90. },
                &format!(r#"<g transform="scale({scale})">{terminal}</g>"#),
            );
        }
    }
}

fn decorations(p: &mut Project, b: &Board, (width, height): (i32, i32), count: usize) {
    p.source = format!(
        "sheet {width}x{height} [background=#edf3f7]\ntheme installer\n{}",
        p.source
    );
    let heading = match p.view {
        View::Illustrated => "COMPONENT SIDE",
        View::Harness => "HARNESS",
        View::Schematic => "SCHEMATIC",
    };
    let title = rect(0, 0, width - 48, 76, 15, DARK)
        + &text(
            (width - 48) / 2,
            51,
            &format!("{}    /    {heading}", p.title),
            40,
            WHITE,
        );
    p.part("WLTitle", width - 48, 76, (24, 16), title, "");
    let footer = rect(0, 0, width - 48, 68, 14, "#dbe6ef")
        + &text(
            (width - 48) / 2,
            45,
            &format!(
                "{} connectors    /    {} annotations    /    {:.2} x {:.2} mm    /    Illustrative wiring only. Verify ratings and pin assignments before use.",
                count,
                p.annotations.len(),
                b.size.x,
                b.size.y
            ),
            ((width - 48) / 90).clamp(10, 30),
            DARK,
        );
    p.part("WLFooter", width - 48, 68, (24, height - 88), footer, "");
}
pub(super) fn draw(p: &mut Project, b: &Board, id: &str, optimize: bool) -> Result<(), String> {
    if !(2.0..=50.).contains(&p.scale) || !(16..=2000).contains(&p.gap) {
        return Err("scale must be 2..50 and gap 16..2000".into());
    }
    let (w, h) = (snap(b.size.x * p.scale), snap(b.size.y * p.scale));
    let gap = snap(p.gap as f64);
    let x = gap + 272;
    let y = x + 96;
    let mut board = art::board(p, b, w, h);
    let attachments = std::mem::take(&mut p.attachments);
    let mut edges: BTreeMap<&str, Vec<Port>> = BTreeMap::new();
    let find = |r: &str| {
        b.footprints
            .iter()
            .find(|f| f.reference == r)
            .ok_or_else(|| format!("unknown board footprint {r}"))
    };
    for (r, (label, number)) in &p.annotations {
        let f = find(r).map_err(|e| format!("{number}: {e}"))?;
        let i = snap((f.at.x - b.origin.x) * p.scale);
        let j = snap((f.at.y - b.origin.y) * p.scale);
        let width = (label.len() as i32 + r.len() as i32 + 2) * 13;
        board += &rect(i - width / 2, j - 54, width, 32, 8, DARK);
        board += &text(i, j - 31, &format!("{r} {label}"), 19, WHITE);
    }
    for (r, d) in &attachments {
        let f = find(r).map_err(|e| format!("{}: {e}", d.line))?;
        let dir = if d.side.is_empty() {
            side(b, f)
        } else {
            &d.side
        };
        if dir == "internal" {
            return Err(format!(
                "{}: {r} is internal; annotate it or specify side",
                d.line
            ));
        }
        edges.entry(dir).or_default().push(
            port(p, b, f, d, matches!(dir, "up" | "down"))
                .map_err(|e| format!("{}: {e}", d.line))?,
        )
    }
    if p.view == View::Schematic {
        return schematic(p, id, edges.into_values().flatten().collect());
    }
    let width = w + 2 * x;
    let height = h + 2 * y;

    decorations(p, b, (width, height), attachments.len());
    let mut drawing = Drawing {
        id,
        size: (w, h),
        at: (x, y),
        gap,
        board,
        pins: String::new(),
        wires: String::new(),
    };
    for (dir, mut ports) in edges {
        let vertical = matches!(dir, "up" | "down");
        space(&mut ports, if vertical { w } else { h }, optimize)?;
        for port in ports {
            drawing.device(p, dir, &port)
        }
    }
    p.part(id, w, h, (x, y), drawing.board, &drawing.pins);
    p.source += &drawing.wires;
    Ok(())
}

/// A logical connection schedule, with the same node and pin IDs as the physical view.
fn schematic(p: &mut Project, id: &str, mut ports: Vec<Port<'_>>) -> Result<(), String> {
    ports.sort_by_key(|port| (port.reference.len(), port.reference));
    let mut bottom = [76, 76];
    let mut body = String::new();
    let mut pins = String::new();
    let mut wires = String::new();
    for mut port in ports {
        let left = bottom[0] <= bottom[1];
        let index = usize::from(!left);
        let y = bottom[index];
        let h = 56 + port.pads.len() as i32 * 32;
        bottom[index] += h + 24;
        let r = port.reference;
        let d = port.device;
        let (side, exit, edge, x, device_pin) = if left {
            ("left", "right", 0, 28, 352)
        } else {
            ("right", "left", 560, 1180, 0)
        };
        let cx = if left { 132 } else { 428 };
        body += &rect(cx - 128, y, 256, h, 8, "#dbe6ef");
        body += &text(cx, y + 32, r, 24, DARK);
        let mut card = rect(0, 0, 352, h, 10, WHITE)
            + &rect(0, 0, 352, 40, 8, DARK)
            + &text(176, 28, &d.label, 21, WHITE);
        let mut endpoints = String::new();
        port.pads
            .sort_by_key(|pad| (pad.pin.len(), pad.pin.clone()));
        for (i, pad) in port.pads.iter().enumerate() {
            let v = 64 + i as i32 * 32;
            let pin = &pad.pin;
            let role = &pad.role;
            let col = p
                .colors
                .get(&format!("{r}.{role}"))
                .map_or_else(|| color(p, role), String::as_str);
            body += &text(cx, y + v + 6, &format!("{pin}   {role}"), 18, DARK);
            body += &line((edge, y + v), (if left { 38 } else { 522 }, y + v), 4, col);
            card += &text(176, v + 6, role, 18, DARK);
            card += &line((device_pin, v), (if left { 312 } else { 40 }, v), 4, col);
            pins += &format!("pin {r}P{pin} at {edge},{} exit {side} ", y + v);
            endpoints += &pad.endpoint(device_pin, v, exit);
            wires += &pad.wire(id, r, &d.id, col, 4);
        }
        p.wire_lines
            .extend(std::iter::repeat_n(d.line, port.pads.len()));
        p.part(&d.id, 352, h, (x, y + 32), card, &endpoints);
    }
    let h = bottom[0].max(bottom[1]) + 32;
    p.source = format!(
        "sheet 1560x{} [background=#edf3f7]\ntheme installer\n{}",
        h + 64,
        p.source
    );
    let board = rect(0, 0, 560, h, 16, DARK) + &text(280, 46, &p.title, 25, WHITE) + &body;
    p.part(id, 560, h, (500, 32), board, &pins);
    p.source += &wires;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optimization_prefers_moving_the_lighter_bundle() {
        let part = |n: &str, x: i32, count: i32| {
            let pads = (1..=count)
                .map(|i| format!(r#"(pad "{i}" thru_hole rect (at {} 0) (size 2 2))"#, i * 2))
                .collect::<String>();
            format!(
                r#"(footprint "Terminal" (layer "F.Cu") (at {x} 3) (property "Reference" "{n}") {pads})"#
            )
        };
        let board = wl_kicad::parse(&format!(
            r#"(kicad_pcb (gr_rect (start 0 0) (end 100 80) (layer "Edge.Cuts")) {} {})"#,
            part("J1", 30, 1),
            part("J2", 36, 3)
        ))
        .unwrap();
        let device = Device {
            id: "D".into(),
            kind: "terminal".into(),
            icon: String::new(),
            line: 1,
            label: String::new(),
            mapping: String::new(),
            side: String::new(),
        };
        let p = Project {
            scale: 10.,
            ..Default::default()
        };
        let mut ports = board
            .footprints
            .iter()
            .map(|f| port(&p, &board, f, &device, true).unwrap())
            .collect::<Vec<_>>();
        space(&mut ports, 1000, true).unwrap();
        assert_eq!(ports[1].center, ports[1].mid);
        assert!(ports[0].center < ports[0].mid);
        assert!(ports[0].center + ports[0].length / 2 + 8 <= ports[1].center - ports[1].length / 2);
    }
}
