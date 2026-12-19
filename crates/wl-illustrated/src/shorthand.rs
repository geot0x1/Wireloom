//! Small, line-oriented forms that expand to existing Wireloom declarations.
use super::*;
use art::{dot, line, rect, text};

fn mapping(left: &str, right: &str, colors: &str) -> Result<String, String> {
    let parse = |endpoint: &str| -> Result<(String, Vec<String>), String> {
        let (id, ports) = endpoint.split_once('[').ok_or("expected ID[pin,...]")?;
        let ports = ports.strip_suffix(']').ok_or("unclosed pin list")?;
        Ok((
            id.trim().into(),
            ports.split(',').map(|s| s.trim().into()).collect(),
        ))
    };
    let (a, ap) = parse(left)?;
    let (b, bp) = parse(right)?;
    let colors: Vec<_> = colors.split(',').map(str::trim).collect();
    if ap.len() != bp.len() || (colors.len() != 1 && colors.len() != ap.len()) {
        return Err("connect pin and colour counts must match".into());
    }
    let mut s = String::new();
    for (i, (x, y)) in ap.iter().zip(bp).enumerate() {
        let c = colors.get(i).unwrap_or(&colors[0]);
        s += &format!("wire {a}.{x} -- {b}.{y}");
        if !c.is_empty() {
            s += &format!(" [color={c}]")
        }
        s.push('\n')
    }
    Ok(s)
}
fn connect(l: &str) -> Result<String, String> {
    let (a, b) = l
        .split_once("--")
        .ok_or("expected connect A[...] -- B[...]")?;
    let (b, c) = b.split_once(" colors ").unwrap_or((b, ""));
    mapping(a.trim(), b.trim(), c)
}

fn distribute(l: &str) -> Result<String, String> {
    let mut args = l.split_whitespace();
    let (Some(side), Some(w), Some(h)) = (args.next(), args.next(), args.next()) else {
        return Err("expected distribute SIDE WIDTH HEIGHT PIN,...".into());
    };
    let w = dimension(w)?;
    let h = dimension(h)?;
    let names = args.collect::<String>();
    let pins: Vec<_> = names.split(',').collect();
    let mut out = String::new();
    for (i, pin) in pins.iter().enumerate() {
        let step = |n: i32| {
            ((n as f64 * (i + 1) as f64 / (pins.len() + 1) as f64 / 4.).round() as i32) * 4
        };
        let (x, y) = match side {
            "up" => (step(w), 0),
            "down" => (step(w), h),
            "left" => (0, step(h)),
            "right" => (w, step(h)),
            _ => return Err("expected up, down, left or right".into()),
        };
        out += &format!("pin {pin} at {x},{y} exit {side}\n");
    }
    Ok(out)
}
fn dimension(s: &str) -> Result<i32, String> {
    s.parse()
        .ok()
        .filter(|v| (1..=100000).contains(v))
        .ok_or_else(|| format!("invalid dimension {s}"))
}

fn primitive(l: &str) -> Result<String, String> {
    let tokens = l.split_whitespace().collect::<Vec<_>>();
    let n = |s: &str| {
        s.parse::<i32>()
            .map_err(|_| format!("expected number, got {s}"))
    };
    let xy = |s: &str| -> Result<(i32, i32), String> {
        let (a, b) = s.split_once(',').ok_or("expected x,y")?;
        Ok((n(a)?, n(b)?))
    };
    let paint = |s: &str| -> Result<String, String> {
        if valid_color(s) || s.bytes().all(|c| c.is_ascii_alphanumeric()) {
            Ok(s.into())
        } else if let Some(id) = s
            .strip_prefix('@')
            .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            Ok(format!("url(#{id})"))
        } else {
            Err(format!("invalid paint {s}"))
        }
    };
    match tokens.as_slice() {
        ["circle", at, "radius", r, "fill", c] => {
            let (x, y) = xy(at)?;
            Ok(dot(x, y, dimension(r)?, &paint(c)?))
        }
        ["rect", at, "size", size, "fill", c] => {
            let (x, y) = xy(at)?;
            let (w, h) = xy(size)?;
            Ok(rect(x, y, w, h, 0, &paint(c)?))
        }
        ["line", a, "to", b, "color", c, "width", w] => {
            Ok(line(xy(a)?, xy(b)?, dimension(w)?, &paint(c)?))
        }
        ["text", at, size, c, words @ ..] => {
            let (x, y) = xy(at)?;
            Ok(text(
                x,
                y,
                words.join(" ").trim_matches('"'),
                dimension(size)?,
                &paint(c)?,
            ))
        }
        ["ellipse", at, radii, c] => {
            let (x, y) = xy(at)?;
            let (rx, ry) = xy(radii)?;
            Ok(format!(
                r#"<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" fill="{}"/>"#,
                paint(c)?
            ))
        }
        ["polygon" | "path", c, coords @ ..] => {
            let shape = tokens[0];
            let attr = if shape == "path" { "d" } else { "points" };
            Ok(format!(
                r#"<{shape} {attr}="{}" fill="{}"/>"#,
                esc(coords.join(" ").trim_matches('"')),
                paint(c)?
            ))
        }
        ["arc", a, b, r, c, w] => {
            let (x, y) = xy(a)?;
            let (u, v) = xy(b)?;
            let r = dimension(r)?;
            Ok(format!(
                r#"<path d="M{x} {y} A{r} {r} 0 0 1 {u} {v}" fill="none" stroke="{}" stroke-width="{}"/>"#,
                paint(c)?,
                dimension(w)?
            ))
        }
        ["group", at, angle] => {
            let (x, y) = xy(at)?;
            Ok(format!(
                r#"<g transform="translate({x} {y}) rotate({})">"#,
                n(angle)?
            ))
        }
        ["mirror", "x"] => Ok("<g transform=\"scale(-1 1)\">".into()),
        ["mirror", "y"] => Ok("<g transform=\"scale(1 -1)\">".into()),
        ["end"] => Ok("</g>".into()),
        ["gradient", id, a, b] => Ok(format!(
            r#"<linearGradient id="{}"><stop stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>"#,
            esc(id),
            paint(a)?,
            paint(b)?
        )),
        _ => Err(format!("invalid artwork command: {l}")),
    }
}
fn signature(s: &str) -> Result<(&str, Vec<&str>), String> {
    let (name, args) = s
        .trim_end_matches('{')
        .trim()
        .split_once('(')
        .ok_or("expected name(parameters)")?;
    let args = args
        .strip_suffix(')')
        .ok_or("missing closing parenthesis")?;
    Ok((name, args.split(',').map(str::trim).collect()))
}

type Lines<'a> = dyn Iterator<Item = (usize, (&'a str, &'a str))> + 'a;

fn block_option<'a>(lines: &mut Lines<'a>, kind: &str) -> Result<&'a str, String> {
    lines
        .next()
        .map(|(_, (_, code))| code)
        .ok_or_else(|| format!("unterminated {kind}"))
}
fn board_block(header: &str, lines: &mut Lines<'_>) -> Result<String, String> {
    let mut result = String::new();
    let mut found = false;
    loop {
        let option = block_option(lines, "board")?;
        if option == "}" {
            break;
        }
        if option.is_empty() || option == "view top" {
            continue;
        }
        let (k, v) = option
            .split_once(' ')
            .ok_or("expected board property and value")?;
        match k {
            "source" => {
                result += &format!("board {} {}\n", header.trim(), v);
                found = true
            }
            "style" => result += &format!("board_options view={v}\n"),
            "silkscreen" => result += &format!("board_options silk={v}\n"),
            "scale" | "gap" | "tracks" => result += &format!("board_options {k}={v}\n"),
            _ => return Err(format!("unsupported board property {option}")),
        }
    }
    if !found {
        return Err("board requires a source".into());
    }

    Ok(result)
}
fn connect_block(header: &str, lines: &mut Lines<'_>) -> Result<String, String> {
    let mut result = String::new();
    let (a, b) = header.split_once("--").ok_or("expected connect A -- B")?;
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut colors = "";
    loop {
        let option = block_option(lines, "connect")?;
        if option == "}" {
            break;
        }
        if let Some(map) = option.strip_prefix("map ") {
            for pair in map.split(',') {
                let (x, y) = pair.split_once(':').ok_or("expected map pin:pin")?;
                left.push(x);
                right.push(y);
            }
        } else if let Some(c) = option.strip_prefix("colors ") {
            colors = c
        } else if !option.is_empty() {
            return Err(format!("unknown connect option {option}"));
        }
    }
    if left.is_empty() {
        return Err("connect block needs a map".into());
    }
    result += &mapping(
        &format!("{}[{}]", a.trim(), left.join(",")),
        &format!("{}[{}]", b.trim(), right.join(",")),
        colors,
    )?;

    Ok(result)
}
fn artwork_block(header: &str, lines: &mut Lines<'_>, p: &mut Project) -> Result<String, String> {
    let mut result = String::new();
    let fields = header.split_whitespace().collect::<Vec<_>>();
    let [name, w, "x", h, "{"] = fields.as_slice() else {
        return Err("expected artwork NAME WIDTH x HEIGHT {".into());
    };
    let (w, h) = (dimension(w)?, dimension(h)?);
    let mut body = String::new();
    let mut pins = String::new();
    let mut depth = 0;
    loop {
        let command = block_option(lines, "artwork")?;
        if command == "}" {
            break;
        }
        if command.is_empty() || command.starts_with("//") {
            continue;
        }
        if let Some(kind) = command.strip_prefix("icon ") {
            body += &art::group(w / 2, h / 2, 0., &art::icon(kind)?);
        } else if let Some(rest) = command.strip_prefix("pins ") {
            let (side, list) = rest.split_once(' ').ok_or("expected pins SIDE PIN,...")?;
            pins += &distribute(&format!("{side} {w} {h} {list}"))?;
        } else {
            let shape = primitive(command)?;
            if shape.starts_with("<g ") {
                depth += 1
            } else if shape == "</g>" {
                depth -= 1
            }
            if depth < 0 {
                return Err("unmatched artwork end".into());
            }
            body += &shape;
        }
    }
    if depth != 0 {
        return Err("unclosed artwork group".into());
    }
    p.svg(name, w, h, body);
    result += &format!("partdef {name} {{ svg \"__wl_{name}.svg\" size {w} x {h} {pins} }}\n");

    Ok(result)
}

type Templates<'a> = HashMap<&'a str, (Vec<&'a str>, String)>;

fn instantiate(call: &str, templates: &Templates<'_>, p: &mut Project) -> Result<String, String> {
    let (name, values) = signature(call)?;
    let (params, body) = templates
        .get(name)
        .ok_or_else(|| format!("unknown template {name}"))?;
    if params.len() != values.len() {
        return Err(format!("wrong argument count for {name}"));
    }
    let mut generated = body.clone();
    for (param, value) in params.iter().zip(values) {
        generated = generated.replace(&format!("@{{{param}}}"), value)
    }
    if wl_syntax::source_lines(&generated).any(|(_, l)| l.starts_with("instantiate ")) {
        return Err("nested template calls are unsupported".into());
    }

    Ok(expand(&generated, p, &[])?.0)
}

fn declaration<'a>(
    line: &'a str,
    code: &'a str,
    lines: &mut Lines<'a>,
    templates: &mut Templates<'a>,
    p: &mut Project,
) -> Result<String, String> {
    if let Some(header) = code.strip_prefix("template ") {
        let (name, params) = signature(header)?;
        let mut body = String::new();
        loop {
            let (_, (raw, command)) = lines.next().ok_or("template missing endtemplate")?;
            if command == "endtemplate" {
                break;
            }
            body.push_str(raw);
            body.push('\n');
        }
        templates.insert(name, (params, body));
        return Ok(String::new());
    }
    match code.split_once(' ') {
        Some(("board", header)) if header.ends_with('{') => {
            board_block(header.trim_end_matches('{'), lines)
        }
        Some(("connect", header)) if header.ends_with('{') => {
            connect_block(header.trim_end_matches('{'), lines)
        }
        Some(("connect", rest)) => connect(rest),
        Some(("distribute", rest)) => distribute(rest),
        Some(("artwork", header)) => artwork_block(header, lines, p),
        Some(("instantiate", call)) => instantiate(call, templates, p),
        _ => Ok(format!("{line}\n")),
    }
}

pub(super) fn expand(
    src: &str,
    p: &mut Project,
    origins: &[usize],
) -> Result<(String, Vec<usize>), String> {
    let mut lines = wl_syntax::source_lines(src).enumerate();
    let mut templates = HashMap::new();
    let mut result = String::new();
    let mut locations = Vec::new();
    while let Some((i, (raw, code))) = lines.next() {
        let number = origins.get(i).copied().unwrap_or(i + 1);
        let text = declaration(raw, code, &mut lines, &mut templates, p)
            .map_err(|e| format!("{number}: {e}"))?;
        locations.extend(text.lines().map(|_| number));
        result += &text;
    }
    Ok((result, locations))
}
