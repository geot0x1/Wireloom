//! Resolve connector compatibility and electrical identity before choosing a view.
use super::{Device, Footprint, Point};
use std::collections::BTreeMap;

pub(super) fn connector_kind(f: &Footprint) -> &'static str {
    let name = f
        .name
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if name.starts_with("USB") || name.contains("_USB_") {
        "usb"
    } else if name.contains("HR915") || name.contains("RJ45") {
        "ethernet_device"
    } else {
        "terminal"
    }
}

pub(super) struct Contact {
    pub pin: String,
    pub role: String,
    pub at: Point,
    pub cable: bool,
    pub pos: i32,
    pub depth: i32,
    endpoint: String,
}

impl Contact {
    fn new(pin: &str, role: &str, at: Point, mapped: bool, cable: bool) -> Self {
        // Including the pad keeps repeated roles distinct. Quotes admit roles such as +24 and L'.
        let endpoint = if mapped {
            format!("\"P{pin}:{role}\"")
        } else {
            format!("P{pin}")
        };
        Self {
            pin: pin.into(),
            role: role.into(),
            at,
            cable,
            endpoint,
            pos: 0,
            depth: 0,
        }
    }
    pub fn endpoint(&self, x: i32, y: i32, exit: &str) -> String {
        format!("pin {} at {x},{y} exit {exit} ", self.endpoint)
    }
    pub fn wire(
        &self,
        board: &str,
        connector: &str,
        device: &str,
        color: &str,
        width: i32,
    ) -> String {
        format!(
            "wire {board}.{connector}P{} -- {device}.{} [color={color}, width={width}]\n",
            self.pin, self.endpoint
        )
    }
}

fn mapping(d: &Device) -> Result<BTreeMap<&str, &str>, String> {
    let mut map = BTreeMap::new();
    if d.mapping.is_empty() {
        return Ok(map);
    }
    for pair in d.mapping.split(',') {
        let (pad, role) = pair.split_once(':').ok_or("expected [1:GND,2:SIG,...]")?;
        if map.insert(pad.trim(), role.trim()).is_some() {
            return Err(format!("duplicate pad {pad}"));
        }
    }
    Ok(map)
}

fn role<'a>(spec: &'a str, pad: &wl_kicad::Pad, reference: &str) -> Result<&'a str, String> {
    let label = if let Some((role, expected)) = spec.split_once('@') {
        if pad.net != expected {
            return Err(format!(
                "{reference}.{} expected net {expected}, found {}",
                pad.number, pad.net
            ));
        }
        role
    } else {
        spec
    };
    if label.is_empty() || label.contains(['"', '\\', '\n', '\r']) {
        return Err(format!("invalid role on {reference}.{}", pad.number));
    }
    Ok(label)
}

pub(super) fn contacts(f: &Footprint, d: &Device) -> Result<Vec<Contact>, String> {
    let r = &f.reference;
    let expected = match d.kind.as_str() {
        "laptop" | "usb" => "usb",
        "ethernet_switch" | "ethernet_device" => "ethernet_device",
        _ => "terminal",
    };
    let actual = connector_kind(f);
    if actual != expected {
        return Err(format!(
            "{r} ({}) is incompatible with {} (requires {expected})",
            f.name, d.kind
        ));
    }
    if expected != "terminal" {
        if !d.mapping.is_empty() {
            return Err(format!("cannot map individual pads on cable {r}"));
        }
        let label = if actual == "usb" { "USB-C" } else { "RJ45" };
        return Ok(vec![Contact::new("Cable", label, f.at, true, true)]);
    }
    let mut map = mapping(d)?;
    let mut pads = vec![];
    for pad in f.pins() {
        let pin = &pad.number;
        if !pin.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'_') {
            return Err(format!("unsupported pad identifier {pin}"));
        }
        let mapped = !d.mapping.is_empty();
        let label = if mapped {
            let spec = map
                .remove(pin.as_str())
                .ok_or_else(|| format!("{r} missing mapping for pad {pin}"))?;
            role(spec, pad, r)?
        } else {
            pin
        };
        pads.push(Contact::new(
            pin,
            label,
            pad.at.transform(f.at, f.angle),
            mapped,
            false,
        ));
    }
    if let Some(key) = map.keys().next() {
        return Err(format!("{r} unknown pad {key}"));
    }
    if pads.is_empty() {
        return Err(format!("{r} has no numbered pads"));
    }
    Ok(pads)
}
