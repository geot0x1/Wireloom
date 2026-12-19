//! Layout-independent wire list of a diagram, its CSV/JSON export and a netlist-level diff.

use std::collections::BTreeMap;

use wl_core::color::Gauge;
use wl_core::ir::{Bus, Diagram, NetIdx, NodeKind, PinRef, Wire};

/// One conductor. `from <= to` so the direction written in the script does not matter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub from: String,
    pub to: String,
    pub color: String,
    pub gauge: String,
    pub label: String,
}

impl Row {
    fn text(&self) -> String {
        let mut s = format!("{} -- {}", self.from, self.to);
        s.push_str(&format!(" [color={}", self.color));
        if !self.gauge.is_empty() {
            s.push_str(&format!(", gauge={}", self.gauge));
        }
        if !self.label.is_empty() {
            s.push_str(&format!(", label={:?}", self.label));
        }
        s.push(']');
        s
    }
}

fn net_end(d: &Diagram, net: NetIdx) -> String {
    let n = &d.nets[net.0];
    format!("net:{}", n.name.as_deref().unwrap_or(n.id.as_str()))
}

fn end_name(d: &Diagram, r: PinRef) -> String {
    match &d.node(r.node).kind {
        // A splice is named by its net, which is stable when IDs of generated nodes are not.
        NodeKind::Splice { net } => net_end(d, *net),
        NodeKind::End { text, .. } => format!("end:{text}"),
        _ => d.pin_path(r),
    }
}

fn gauge_text(g: Gauge) -> String {
    match g {
        Gauge::Mm2(v) => format!("{v}mm2"),
        Gauge::Awg(n) => format!("{n}AWG"),
    }
}

/// The two ends in the order a `Row` keeps them.
fn sorted_ends(a: String, b: String) -> (String, String) {
    if a <= b { (a, b) } else { (b, a) }
}

fn wire_row(d: &Diagram, w: &Wire) -> Row {
    let (from, to) = sorted_ends(end_name(d, w.ends[0]), end_name(d, w.ends[1]));
    Row {
        from,
        to,
        color: w.color.code(),
        gauge: w.gauge.map(gauge_text).unwrap_or_default(),
        label: w.label.clone().unwrap_or_default(),
    }
}

/// One row for each pin the bar feeds, to the net, as the legs of a splice are listed.
fn bus_rows<'a>(d: &'a Diagram, b: &'a Bus) -> impl Iterator<Item = Row> + 'a {
    b.members.iter().map(move |&pin| {
        let (from, to) = sorted_ends(d.pin_path(pin), net_end(d, b.net));
        Row {
            from,
            to,
            color: b.color.code(),
            gauge: String::new(),
            label: b.label.clone().unwrap_or_default(),
        }
    })
}

/// The wire list, buses included, sorted so equal diagrams give equal output.
pub fn rows(d: &Diagram) -> Vec<Row> {
    let mut out: Vec<Row> = d.wires.iter().map(|w| wire_row(d, w)).collect();
    out.extend(d.buses.iter().flat_map(|b| bus_rows(d, b)));
    out.sort();
    out
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn to_csv(rows: &[Row]) -> String {
    let mut s = String::from("from,to,colour,gauge,label\n");
    for r in rows {
        let f = [&r.from, &r.to, &r.color, &r.gauge, &r.label].map(|x| csv_field(x));
        s.push_str(&f.join(","));
        s.push('\n');
    }
    s
}

pub fn to_json(rows: &[Row]) -> String {
    let v: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "from": r.from, "to": r.to, "colour": r.color,
                "gauge": r.gauge, "label": r.label,
            })
        })
        .collect();
    let mut s = serde_json::to_string_pretty(&v).expect("json");
    s.push('\n');
    s
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub added: Vec<Row>,
    pub removed: Vec<Row>,
    /// A wire that kept one end but now goes elsewhere.
    pub rewired: Vec<(Row, Row)>,
    /// Same ends, different colour or gauge (label changes are listed too).
    pub changed: Vec<(Row, Row)>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.rewired.is_empty()
            && self.changed.is_empty()
    }

    pub fn render(&self) -> String {
        let mut s = String::new();
        for r in &self.added {
            s.push_str(&format!("added:   {}\n", r.text()));
        }
        for r in &self.removed {
            s.push_str(&format!("removed: {}\n", r.text()));
        }
        for (a, b) in &self.rewired {
            s.push_str(&format!("rewired: {}\n      -> {}\n", a.text(), b.text()));
        }
        for (a, b) in &self.changed {
            let mut what = Vec::new();
            if a.color != b.color {
                what.push(format!("colour {} -> {}", a.color, b.color));
            }
            if a.gauge != b.gauge {
                what.push(format!("gauge {:?} -> {:?}", a.gauge, b.gauge));
            }
            if a.label != b.label {
                what.push(format!("label {:?} -> {:?}", a.label, b.label));
            }
            s.push_str(&format!(
                "changed: {} -- {}: {}\n",
                a.from,
                a.to,
                what.join(", ")
            ));
        }
        s
    }
}

pub fn diff(old: &[Row], new: &[Row]) -> Diff {
    type Key = (String, String);
    let group = |rows: &[Row]| {
        let mut m: BTreeMap<Key, Vec<Row>> = BTreeMap::new();
        for r in rows {
            m.entry((r.from.clone(), r.to.clone()))
                .or_default()
                .push(r.clone());
        }
        m
    };
    let (mut o, mut n) = (group(old), group(new));
    let mut out = Diff::default();
    let mut gone = Vec::new();
    let mut came = Vec::new();
    for (k, olds) in &mut o {
        let mut news = n.remove(k).unwrap_or_default();
        // Identical rows cancel first, then the rest pair up in order.
        olds.retain(|r| match news.iter().position(|x| x == r) {
            Some(i) => {
                news.remove(i);
                false
            }
            None => true,
        });
        let pairs = olds.len().min(news.len());
        for (a, b) in olds.drain(..pairs).zip(news.drain(..pairs)) {
            out.changed.push((a, b));
        }
        gone.append(olds);
        came.append(&mut news);
    }
    for (_, v) in n {
        came.extend(v);
    }
    // Pair a removed and an added wire sharing exactly one end.
    for a in gone {
        let hit = came.iter().position(|b| {
            let shared = [&a.from, &a.to]
                .iter()
                .filter(|e| **e == &b.from || **e == &b.to)
                .count();
            shared == 1
        });
        match hit {
            Some(i) => out.rewired.push((a, came.remove(i))),
            None => out.removed.push(a),
        }
    }
    out.added = came;
    out.added.sort();
    out.removed.sort();
    out.rewired.sort();
    out.changed.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(a: &str, b: &str, c: &str, g: &str) -> Row {
        Row {
            from: a.into(),
            to: b.into(),
            color: c.into(),
            gauge: g.into(),
            label: String::new(),
        }
    }

    #[test]
    fn diff_classifies() {
        let old = [
            row("A.1", "B.1", "RD", ""),
            row("A.2", "B.2", "BU", ""),
            row("A.3", "B.3", "BK", ""),
            row("A.4", "B.4", "GN", ""),
        ];
        let new = [
            row("A.1", "B.1", "RD", ""),
            row("A.2", "B.2", "BU", "0.5mm2"),
            row("A.3", "B.9", "BK", ""),
            row("C.1", "C.2", "GN", ""),
        ];
        let d = diff(&old, &new);
        assert_eq!(d.changed.len(), 1);
        assert_eq!(d.rewired.len(), 1);
        assert_eq!(d.removed.len(), 1);
        assert_eq!(d.added.len(), 1);
        assert!(diff(&old, &old).is_empty());
    }

    #[test]
    fn csv_quotes() {
        let mut r = row("A.1", "B.1", "RD", "");
        r.label = "a, \"b\"".into();
        assert!(to_csv(&[r]).ends_with("\"a, \"\"b\"\"\"\n"));
    }
}
