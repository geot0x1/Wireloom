//! Compile-time expansion of a `.wl` file, before it is parsed: text in, text out.
//!
//! It lets a script say once what would take many lines, so an author (a person or an agent) writes
//! and reads fewer tokens. The result is plain `.wl`, the same on every run: no clock, no random
//! numbers, no files. `wireloom expand` prints it.
//!
//! - `let NAME = VALUE`: a constant. A VALUE that is arithmetic is a number; anything else is text
//!   that is pasted as written, such as `let LAMP = label_side=left, rotate=180`.
//! - `$NAME` pastes a constant; `${EXPR}` pastes a calculation: `at 80,${68 + 160*i}`. `$$` is a
//!   dollar sign. Text in `//` comments is left alone.
//! - `repeat i in 1..3 [step 2] {` … `}` writes its body once for each value. `repeat n in [A, B]`
//!   goes through a list. The closing `}` stands on its own line. Repeats nest.
//! - `wire X1.1..4 -- S1.A1..A4 [color=RD]` is four wires. A side without a range is repeated; a range may
//!   count down (`S1.4..1`). `$#` in the attributes is the number of the wire, from 1.
//!
//! Calculations: `+ - * / %`, brackets, constants, and `min max abs round floor ceil snap` (`snap`
//! rounds to the 4 px grid). Whole numbers print without a decimal point.
//!
//! A file with none of these comes back unchanged, byte for byte.

use std::collections::HashMap;

/// Where and why an expansion failed. `offset` is a byte offset in the file as written.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpandError {
    pub offset: usize,
    pub len: usize,
    pub message: String,
    pub help: Option<String>,
}

/// Most lines one file may expand to, and most values one `repeat` may go through.
const MAX_LINES: usize = 100_000;
const MAX_REPEAT: usize = 10_000;
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq)]
enum Val {
    Num(f64),
    Text(String),
}

type Scope = HashMap<String, Val>;

#[derive(Clone, Copy)]
struct Line<'a> {
    number: usize,
    off: usize,
    text: &'a str,
}

/// Expands `src`. Without anything to expand the text is returned as it is.
pub fn expand(src: &str) -> Result<String, ExpandError> {
    if !needs_expansion(src) {
        return Ok(src.to_string());
    }
    expand_with_lines(src).map(|(text, _)| text)
}

/// Return the one-based source line for each emitted line, including repeated statements.
pub fn expand_with_lines(src: &str) -> Result<(String, Vec<usize>), ExpandError> {
    let mut lines = Vec::new();
    let mut off = 0;
    for text in src.split_inclusive('\n') {
        lines.push(Line { number: lines.len() + 1, off, text });
        off += text.len();
    }
    let mut out = (String::with_capacity(src.len()), Vec::new());
    let mut scope = Scope::new();
    let mut budget = MAX_LINES;
    run(&lines, &mut scope, &mut out, 0, &mut budget)?;
    Ok(out)
}

/// A quick test, so ordinary files skip the work.
fn needs_expansion(src: &str) -> bool {
    src.contains('$')
        || src.lines().any(|l| {
            let t = l.trim_start();
            starts_word(t, "let") || starts_word(t, "repeat") || (starts_word(t, "wire") && t.contains(".."))
        })
}

fn starts_word(t: &str, w: &str) -> bool {
    t.strip_prefix(w)
        .is_some_and(|r| r.starts_with([' ', '\t']))
}

// ── zones: code, string, comment ────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Code,
    Str,
    Comment,
}

/// The zone of every byte of `line`. `block` says whether the line starts inside a `"""` string.
fn zones(line: &str, block: &mut bool) -> Vec<Zone> {
    let b = line.as_bytes();
    let mut z = vec![Zone::Code; b.len()];
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        if *block {
            z[i] = Zone::Str;
            if b[i..].starts_with(b"\"\"\"") {
                z[i..i + 3].fill(Zone::Str);
                *block = false;
                i += 3;
            } else {
                i += 1;
            }
        } else if in_str {
            z[i] = Zone::Str;
            if b[i] == b'\\' && i + 1 < b.len() {
                z[i + 1] = Zone::Str;
                i += 2;
                continue;
            }
            in_str = b[i] != b'"';
            i += 1;
        } else if b[i..].starts_with(b"//") {
            z[i..].fill(Zone::Comment);
            break;
        } else if b[i..].starts_with(b"\"\"\"") {
            z[i..i + 3].fill(Zone::Str);
            *block = true;
            i += 3;
        } else {
            if b[i] == b'"' {
                z[i] = Zone::Str;
                in_str = true;
            }
            i += 1;
        }
    }
    z
}

/// A declaration may start only outside a multiline literal. Retain the
/// original line alongside its code so consumers can pass text through verbatim.
pub fn source_lines(src: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut block = false;
    src.lines().map(move |line| {
        let literal = block;
        let z = zones(line, &mut block);
        let end = z.iter().position(|&c| c == Zone::Comment).unwrap_or(line.len());
        (line, if literal { "" } else { line[..end].trim() })
    })
}

/// The line without its comment and line end.
fn code_of(line: &str) -> &str {
    let z = zones(line, &mut false);
    let end = z.iter().position(|&c| c == Zone::Comment).unwrap_or(line.len());
    line[..end].trim()
}

/// How many `{` and `}` the line has outside strings and comments.
fn braces(line: &str, block: &mut bool) -> (usize, usize) {
    let z = zones(line, block);
    let (mut open, mut close) = (0, 0);
    for (i, b) in line.bytes().enumerate() {
        if z[i] == Zone::Code {
            match b {
                b'{' => open += 1,
                b'}' => close += 1,
                _ => {}
            }
        }
    }
    (open, close)
}

// ── the main pass ───────────────────────────────────────────────────────────

fn err(l: Line<'_>, message: impl Into<String>, help: Option<&str>) -> ExpandError {
    ExpandError {
        offset: l.off,
        len: l.text.trim_end().len().max(1),
        message: message.into(),
        help: help.map(str::to_string),
    }
}

fn emit(out: &mut (String, Vec<usize>), text: &str, budget: &mut usize, at: Line<'_>) -> Result<(), ExpandError> {
    if *budget == 0 {
        return Err(err(
            at,
            format!("the file expands to more than {MAX_LINES} lines"),
            Some("check the range of a `repeat`"),
        ));
    }
    *budget -= 1;
    out.1.push(at.number);
    out.0.push_str(text);
    Ok(())
}

fn run(
    lines: &[Line<'_>],
    scope: &mut Scope,
    out: &mut (String, Vec<usize>),
    depth: usize,
    budget: &mut usize,
) -> Result<(), ExpandError> {
    let mut block = false;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        let before_block = block;
        let z = zones(l.text, &mut block);
        let text = substitute(l, &z, scope)?;
        let code = code_of(&text);
        let in_string_block = before_block;

        if !in_string_block && starts_word(code, "let") {
            let_stmt(l, code, scope)?;
            if depth == 0 {
                emit(out, "\n", budget, l)?;
            }
        } else if !in_string_block && starts_word(code, "repeat") {
            // The body is taken from the raw lines, so its own `$` meet the loop variable.
            let end = find_close(lines, i, l)?;
            let (name, values) = repeat_header(l, code, scope)?;
            if depth >= MAX_DEPTH {
                return Err(err(l, "repeats are nested too deep", None));
            }
            for v in values {
                let mut inner = scope.clone();
                inner.insert(name.clone(), v);
                run(&lines[i..end], &mut inner, out, depth + 1, budget)?;
            }
            i = end + 1;
        } else if !in_string_block && starts_word(code, "wire") && code.contains("..") {
            let (statement, next, in_block) = whole_wire(lines, i, &text, scope);
            let wires = wire_range(l, &statement)?.unwrap_or_else(|| vec![statement]);
            for line in wires.iter().flat_map(|w| w.split_inclusive('\n')) {
                emit(out, line, budget, l)?;
            }
            (i, block) = (next, in_block);
        } else {
            emit(out, &text, budget, l)?;
        }
        // A last line without a line end is followed by nothing, except inside a `repeat`.
        if depth > 0 && !out.0.ends_with('\n') {
            out.0.push('\n');
        }
    }
    Ok(())
}

/// Index of the line holding the `}` that closes the `repeat` whose header is `lines[from - 1]`.
fn find_close(lines: &[Line<'_>], from: usize, header: Line<'_>) -> Result<usize, ExpandError> {
    if !code_of(header.text).ends_with('{') {
        return Err(err(header, "a `repeat` header ends with `{`", Some("repeat i in 1..3 {")));
    }
    let (mut depth, mut block) = (1usize, false);
    for (j, l) in lines.iter().enumerate().skip(from) {
        let (open, close) = braces(l.text, &mut block);
        depth += open;
        depth = depth.saturating_sub(close);
        if depth == 0 {
            if code_of(l.text) != "}" {
                return Err(err(*l, "the `}` that closes a `repeat` stands on its own line", None));
            }
            return Ok(j);
        }
    }
    Err(err(header, "this `repeat` is never closed", Some("add a `}` line")))
}

// ── let and repeat ──────────────────────────────────────────────────────────

fn let_stmt(l: Line<'_>, code: &str, scope: &mut Scope) -> Result<(), ExpandError> {
    let rest = code["let".len()..].trim_start();
    let (name, value) = rest
        .split_once('=')
        .map(|(n, v)| (n.trim(), v.trim()))
        .filter(|(n, v)| is_ident(n) && !v.is_empty())
        .ok_or_else(|| err(l, "expected `let NAME = value`", Some("let GAP = 40")))?;
    let val = match eval(value, scope) {
        Ok(n) => Val::Num(n),
        Err(_) => Val::Text(value.to_string()),
    };
    scope.insert(name.to_string(), val);
    Ok(())
}

fn repeat_header(l: Line<'_>, code: &str, scope: &Scope) -> Result<(String, Vec<Val>), ExpandError> {
    let usage = "repeat i in 1..3 {   or   repeat n in [A, B, C] {";
    let rest = code["repeat".len()..].trim_start();
    let rest = rest.strip_suffix('{').unwrap_or(rest).trim();
    let (name, spec) = rest
        .split_once(" in ")
        .map(|(n, s)| (n.trim(), s.trim()))
        .filter(|(n, _)| is_ident(n))
        .ok_or_else(|| err(l, "expected `repeat NAME in RANGE {`", Some(usage)))?;
    if let Some(list) = spec.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let items = split_top(list)
            .into_iter()
            .map(|s| match eval(&s, scope) {
                Ok(n) => Val::Num(n),
                Err(_) => Val::Text(s),
            })
            .collect::<Vec<_>>();
        if items.len() > MAX_REPEAT {
            return Err(err(l, "too many values in this `repeat`", None));
        }
        return Ok((name.to_string(), items));
    }
    let (range, step) = match spec.split_once(" step ") {
        Some((r, s)) => (r.trim(), Some(s.trim())),
        None => (spec, None),
    };
    let (a, b) = range
        .split_once("..")
        .ok_or_else(|| err(l, "expected a range such as `1..4`", Some(usage)))?;
    let num = |s: &str| eval(s.trim(), scope).map_err(|m| err(l, m, None));
    let (a, b) = (num(a)?, num(b)?);
    let step = match step {
        Some(s) => num(s)?,
        None if b < a => -1.0,
        None => 1.0,
    };
    if step == 0.0 || (b - a) * step < 0.0 {
        return Err(err(l, "the step of this `repeat` never reaches its end", Some("use a positive step for an ascending range")));
    }
    let count = ((b - a) / step + 1e-9).floor() as usize + 1;
    if count > MAX_REPEAT {
        return Err(err(l, format!("this `repeat` goes through {count} values; the most is {MAX_REPEAT}"), None));
    }
    Ok((
        name.to_string(),
        (0..count).map(|k| Val::Num(a + step * k as f64)).collect(),
    ))
}

/// Splits `a, b, "c, d"` at the commas outside strings and brackets.
fn split_top(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth, mut quoted) = (Vec::new(), String::new(), 0i32, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            '(' | '[' | '{' if !quoted => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' if !quoted => {
                depth -= 1;
                cur.push(c);
            }
            ',' if !quoted && depth == 0 => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|f| f.is_ascii_alphanumeric() || f == '_')
}

// ── $NAME and ${EXPR} ───────────────────────────────────────────────────────

fn substitute(l: Line<'_>, z: &[Zone], scope: &Scope) -> Result<String, ExpandError> {
    let b = l.text.as_bytes();
    if !b.contains(&b'$') {
        return Ok(l.text.to_string());
    }
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'$' || z[i] == Zone::Comment {
            out.push(b[i]);
            i += 1;
            continue;
        }
        match b.get(i + 1) {
            Some(b'$') => {
                out.push(b'$');
                i += 2;
            }
            Some(b'{') => {
                let end = l.text[i..]
                    .find('}')
                    .ok_or_else(|| err(l, "`${` without a closing `}`", None))?
                    + i;
                let inner = l.text[i + 2..end].trim();
                out.extend(value_text(l, inner, scope)?.bytes());
                i = end + 1;
            }
            Some(&c) if c.is_ascii_alphabetic() || c == b'_' => {
                let mut end = i + 1;
                while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                    end += 1;
                }
                out.extend(value_text(l, &l.text[i + 1..end], scope)?.bytes());
                i = end;
            }
            _ => {
                out.push(b'$');
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| err(l, "expansion broke a character", None))
}

/// The text a `$NAME` or `${EXPR}` stands for.
fn value_text(l: Line<'_>, expr: &str, scope: &Scope) -> Result<String, ExpandError> {
    if is_ident(expr) {
        return match scope.get(expr) {
            Some(Val::Text(t)) => Ok(t.clone()),
            Some(Val::Num(n)) => Ok(fmt_num(*n)),
            None => Err(err(
                l,
                format!("`{expr}` is not defined"),
                Some("define it earlier with `let`, or as the variable of a `repeat`"),
            )),
        };
    }
    eval(expr, scope).map(fmt_num).map_err(|m| err(l, m, None))
}

pub(crate) fn fmt_num(n: f64) -> String {
    if (n - n.round()).abs() < 1e-9 {
        format!("{}", n.round() as i64)
    } else {
        let s = format!("{n:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// ── arithmetic ──────────────────────────────────────────────────────────────

fn eval(src: &str, scope: &Scope) -> Result<f64, String> {
    let mut p = Calc {
        s: src.as_bytes(),
        i: 0,
        scope,
    };
    let v = p.expr()?;
    p.skip();
    if p.i != p.s.len() {
        return Err(format!("cannot calculate `{}`", src.trim()));
    }
    Ok(v)
}

struct Calc<'a> {
    s: &'a [u8],
    i: usize,
    scope: &'a Scope,
}

impl Calc<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.skip();
        let hit = self.s.get(self.i) == Some(&c);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn expr(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        loop {
            if self.eat(b'+') {
                v += self.term()?;
            } else if self.eat(b'-') {
                v -= self.term()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat(b'*') {
                v *= self.unary()?;
            } else if self.eat(b'/') {
                let d = self.unary()?;
                if d == 0.0 {
                    return Err("division by zero".into());
                }
                v /= d;
            } else if self.eat(b'%') {
                let d = self.unary()?;
                if d == 0.0 {
                    return Err("division by zero".into());
                }
                v %= d;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f64, String> {
        if self.eat(b'-') {
            return Ok(-self.unary()?);
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<f64, String> {
        self.skip();
        if self.eat(b'(') {
            let v = self.expr()?;
            return if self.eat(b')') { Ok(v) } else { Err("missing `)`".into()) };
        }
        let start = self.i;
        match self.s.get(start) {
            Some(c) if c.is_ascii_digit() || *c == b'.' => {
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                    // `1..4` is a range, not a number: stop before the second dot.
                    if self.s[self.i] == b'.' && self.s.get(self.i + 1) == Some(&b'.') {
                        break;
                    }
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                t.parse().map_err(|_| format!("`{t}` is not a number"))
            }
            Some(c) if c.is_ascii_alphabetic() || *c == b'_' => {
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    self.i += 1;
                }
                let name = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                if self.eat(b'(') {
                    let mut args = vec![self.expr()?];
                    while self.eat(b',') {
                        args.push(self.expr()?);
                    }
                    if !self.eat(b')') {
                        return Err("missing `)`".into());
                    }
                    return call(name, &args);
                }
                match self.scope.get(name) {
                    Some(Val::Num(n)) => Ok(*n),
                    Some(Val::Text(_)) => Err(format!("`{name}` is text, not a number")),
                    None => Err(format!("`{name}` is not defined")),
                }
            }
            _ => Err("expected a number".into()),
        }
    }
}

fn call(name: &str, a: &[f64]) -> Result<f64, String> {
    let one = |f: fn(f64) -> f64| match a {
        [x] => Ok(f(*x)),
        _ => Err(format!("`{name}` takes one value")),
    };
    match name {
        "min" if !a.is_empty() => Ok(a.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" if !a.is_empty() => Ok(a.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        "abs" => one(f64::abs),
        "round" => one(f64::round),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "snap" => one(|x| (x / 4.0).round() * 4.0),
        _ => Err(format!(
            "unknown function `{name}`; there are min, max, abs, round, floor, ceil and snap"
        )),
    }
}

// ── wire ranges ─────────────────────────────────────────────────────────────

/// How far a `wire` statement has been read: whether its next line must belong to it.
#[derive(Clone, Copy, Default)]
struct WireProgress {
    in_block: bool,
    open_brackets: usize,
    /// The last code so far asks for more: a comma, `--`, `via` or `pairs`.
    expects_more: bool,
}

impl WireProgress {
    fn read(&mut self, line: &str) {
        let z = zones(line, &mut self.in_block);
        let mut code = String::new();
        for (i, c) in line.char_indices() {
            match (z[i], c) {
                (Zone::Comment, _) => break,
                (Zone::Code, '[') => self.open_brackets += 1,
                (Zone::Code, ']') => self.open_brackets = self.open_brackets.saturating_sub(1),
                _ => {}
            }
            code.push(c);
        }
        let code = code.trim_end();
        if code.is_empty() {
            return; // an empty line or a comment changes nothing
        }
        let last = code.rsplit([' ', '\t', ']']).next().unwrap_or(code);
        self.expects_more =
            code.ends_with(',') || code.ends_with("--") || matches!(last, "via" | "pairs");
    }

    fn is_open(self) -> bool {
        self.in_block || self.open_brackets > 0 || self.expects_more
    }
}

/// Whether a line of code can only be the rest of a `wire`; no statement starts like this.
fn continues_wire(code: &str) -> bool {
    let word = code
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next();
    code.starts_with(['[', ','])
        || code.starts_with("--")
        || matches!(word, Some("via" | "pairs" | "at"))
}

/// The `wire` statement that starts with `first`, with the lines after it that belong to it. Also
/// gives the index of the line after it, and whether that line starts inside a `"""` string.
fn whole_wire(
    lines: &[Line<'_>],
    from: usize,
    first: &str,
    scope: &Scope,
) -> (String, usize, bool) {
    let mut progress = WireProgress::default();
    progress.read(first);
    let mut statement = first.to_string();
    let (mut next, mut in_block) = (from, progress.in_block);
    // Lines read but not yet known to belong to the wire.
    let mut pending = String::new();
    for (j, l) in lines.iter().enumerate().skip(from) {
        let z = zones(l.text, &mut progress.in_block.clone());
        // A line that fails here is read again, and reported, as a line of its own.
        let Ok(text) = substitute(*l, &z, scope) else {
            break;
        };
        let code = code_of(&text);
        if !progress.is_open() && !code.is_empty() && !continues_wire(code) {
            break;
        }
        progress.read(&text);
        pending.push_str(&text);
        if !progress.is_open() && !code.is_empty() {
            statement.push_str(&pending);
            pending.clear();
            (next, in_block) = (j + 1, progress.in_block);
        }
    }
    (statement, next, in_block)
}

/// `wire A.1..4 -- B.1..4 [attrs]` as one `wire` statement per pair. `None` when no end has a range.
fn wire_range(l: Line<'_>, text: &str) -> Result<Option<Vec<String>>, ExpandError> {
    let body = text.trim_end_matches(['\n', '\r']);
    let indent = &body[..body.len() - body.trim_start().len()];
    let rest = body.trim_start()["wire".len()..].trim_start();
    let Some((left, after)) = rest.split_once(" -- ") else {
        return Ok(None);
    };
    let left = left.trim();
    if left.contains(char::is_whitespace) || left.contains('"') {
        return Ok(None); // `wire ID: a -- b`, or a quoted pin: leave to the parser
    }
    let after = after.trim_start();
    let cut = after.find(|c: char| c.is_whitespace() || c == '[').unwrap_or(after.len());
    let (right, tail) = after.split_at(cut);
    if right.contains('"') || !(left.contains("..") || right.contains("..")) {
        return Ok(None);
    }
    let a = pin_range(l, left)?;
    let b = pin_range(l, right)?;
    let n = match (a.pins.len(), b.pins.len()) {
        (x, y) if x == y => x,
        (1, y) => y,
        (x, 1) => x,
        (x, y) => {
            return Err(err(
                l,
                format!("the two ends have {x} and {y} pins"),
                Some("both ranges need the same length, or one end a single pin"),
            ));
        }
    };
    let pick = |r: &Ends, k: usize| format!("{}.{}", r.node, r.pins[if r.pins.len() == 1 { 0 } else { k }]);
    Ok(Some(
        (0..n)
            .map(|k| {
                let tail = tail.replace("$#", &(k + 1).to_string());
                format!("{indent}wire {} -- {}{tail}\n", pick(&a, k), pick(&b, k))
            })
            .collect(),
    ))
}

struct Ends<'a> {
    node: &'a str,
    pins: Vec<String>,
}

/// Splits `A12` into `("A", 12)`.
fn split_num(s: &str) -> Option<(&str, u32)> {
    let at = s.find(|c: char| c.is_ascii_digit())?;
    s[at..].bytes().all(|b| b.is_ascii_digit()).then_some(())?;
    Some((&s[..at], s[at..].parse().ok()?))
}

/// `X1.A1..A4`, `X1.1..4` and `X1.1..X1.4` give the pins of one end; `X1.3` gives one.
fn pin_range<'a>(l: Line<'_>, end: &'a str) -> Result<Ends<'a>, ExpandError> {
    let bad = |m: &str| err(l, format!("{m} in `{end}`"), Some("write a range as X1.1..4 or X1.A1..A4"));
    let (node, spec) = end.split_once('.').ok_or_else(|| bad("no pin"))?;
    let Some((lo, hi)) = spec.split_once("..") else {
        return Ok(Ends { node, pins: vec![spec.to_string()] });
    };
    let hi = hi.strip_prefix(&format!("{node}.")).unwrap_or(hi);
    let (prefix, from) = split_num(lo).ok_or_else(|| bad("the start is not a number or a name ending in one"))?;
    let to = match split_num(hi) {
        Some((p, n)) if p == prefix => n,
        Some((p, _)) if !p.is_empty() => return Err(bad("the two pin names start differently")),
        _ => hi.parse::<u32>().map_err(|_| bad("the end is not a number"))?,
    };
    let pins: Vec<String> = if from <= to {
        (from..=to).map(|k| format!("{prefix}{k}")).collect()
    } else {
        (to..=from).rev().map(|k| format!("{prefix}{k}")).collect()
    };
    if pins.len() > 1024 {
        return Err(bad("more than 1024 pins"));
    }
    Ok(Ends { node, pins })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(s: &str) -> String {
        expand(s).unwrap_or_else(|e| panic!("{e:?}"))
    }

    #[test]
    fn plain_files_come_back_unchanged() {
        let s = "sheet A4\r\nwire A.1 -- B.1 [color=RD]\r\nnote N text { \"$\" }";
        assert_eq!(ex(s), s);
    }

    #[test]
    fn let_and_calculations() {
        let out = ex("let GAP = 40\nlet Y = GAP * 2 + 8\npart B1: bulb at ${Y + 4},$GAP\n");
        assert_eq!(out, "\n\npart B1: bulb at 92,40\n");
        assert_eq!(ex("let X = 10 / 4\nat ${X}\n"), "\nat 2.5\n");
        assert_eq!(ex("at ${snap(10)} ${max(3, 9)} ${-(2+3)*2}\n$$5 // $nope\n"), "at 12 9 -10\n$5 // $nope\n");
    }

    #[test]
    fn text_values_are_pasted() {
        let out = ex("let LAMP = label_side=left, rotate=180\npart B1: bulb [$LAMP, label=\"x\"]\n");
        assert_eq!(out, "\npart B1: bulb [label_side=left, rotate=180, label=\"x\"]\n");
    }

    #[test]
    fn repeat_counts_nests_and_lists() {
        let out = ex("repeat i in 1..3 {\n  part B$i: bulb at 80,${68+160*(i-1)}\n}\n");
        assert_eq!(
            out,
            "  part B1: bulb at 80,68\n  part B2: bulb at 80,228\n  part B3: bulb at 80,388\n"
        );
        assert_eq!(ex("repeat i in 0..6 step 3 {\nx$i\n}\n"), "x0\nx3\nx6\n");
        assert_eq!(ex("repeat i in 2..1 {\nx$i\n}\n"), "x2\nx1\n");
        assert_eq!(ex("repeat n in [N, \"L 1\"] {\nwire $n\n}\n"), "wire N\nwire \"L 1\"\n");
        let nested = ex("repeat r in 1..2 {\nrepeat c in 1..2 {\ncell ${r*10+c}\n}\n}\n");
        assert_eq!(nested, "cell 11\ncell 12\ncell 21\ncell 22\n");
    }

    #[test]
    fn braces_of_blocks_inside_a_repeat_are_counted() {
        let out = ex("repeat i in 1..2 {\nconnector X$i {\n  pins 1..2\n} at ${i*100},0\n}\n");
        assert_eq!(
            out,
            "connector X1 {\n  pins 1..2\n} at 100,0\nconnector X2 {\n  pins 1..2\n} at 200,0\n"
        );
    }

    #[test]
    fn wire_ranges() {
        let out = ex("wire X1.1..3 -- S1.A1..A3 [color=RD, label=\"L$#\"]\n");
        assert_eq!(
            out,
            "wire X1.1 -- S1.A1 [color=RD, label=\"L1\"]\nwire X1.2 -- S1.A2 [color=RD, label=\"L2\"]\nwire X1.3 -- S1.A3 [color=RD, label=\"L3\"]\n"
        );
        assert_eq!(ex("wire X1.1..X1.2 -- S1.2..1\n"), "wire X1.1 -- S1.2\nwire X1.2 -- S1.1\n");
        assert_eq!(ex("wire X1.1..2 -- G.GND\n"), "wire X1.1 -- G.GND\nwire X1.2 -- G.GND\n");
        assert_eq!(ex("wire X1.1 -- S1.2 [color=RD]\nwire A.1..2 -- B.1..2\n"), "wire X1.1 -- S1.2 [color=RD]\nwire A.1 -- B.1\nwire A.2 -- B.2\n");
    }

    #[test]
    fn a_wire_range_may_go_on_over_several_lines() {
        // Attributes on the next line belong to every wire, as they do for a single wire.
        assert_eq!(
            ex("wire A.1..2 -- B.1..2\n  [color=RD]\nnote N\n"),
            "wire A.1 -- B.1\n  [color=RD]\nwire A.2 -- B.2\n  [color=RD]\nnote N\n"
        );
        // A bracket over several lines, with `$#` and a constant in it.
        assert_eq!(
            ex("let C = RD\nwire A.1..2 -- B.1..2 [color=$C,\n  label=\"L$#]\"]\n"),
            "\nwire A.1 -- B.1 [color=RD,\n  label=\"L1]\"]\nwire A.2 -- B.2 [color=RD,\n  label=\"L2]\"]\n"
        );
        // `pairs` and `via`, after a comment and an empty line, and no line end at the end.
        assert_eq!(
            ex("wire A.1..2 -- G.1 // x\n\n  pairs A.5 -- B.5\n  via 8,8,\n    8,16"),
            concat!(
                "wire A.1 -- G.1 // x\n\n  pairs A.5 -- B.5\n  via 8,8,\n    8,16\n",
                "wire A.2 -- G.1 // x\n\n  pairs A.5 -- B.5\n  via 8,8,\n    8,16\n"
            )
        );
        // Inside a `repeat` the body ends the wire.
        assert_eq!(
            ex("repeat i in 1..2 {\nwire A$i.1..1 -- B.1\n[color=RD]\n}\n"),
            "wire A1.1 -- B.1\n[color=RD]\nwire A2.1 -- B.1\n[color=RD]\n"
        );
    }

    #[test]
    fn a_wire_range_leaves_the_next_statement_alone() {
        assert_eq!(
            ex("wire A.1..2 -- B.1..2\n// next\npart via1: bulb\n"),
            "wire A.1 -- B.1\nwire A.2 -- B.2\n// next\npart via1: bulb\n"
        );
        // A bracket that never closes is for the parser to report; the rest is not copied.
        assert_eq!(
            ex("wire A.1..2 -- B.1..2 [color=RD\npart P: bulb\n"),
            "wire A.1 -- B.1 [color=RD\nwire A.2 -- B.2 [color=RD\npart P: bulb\n"
        );
        // Looking for the rest of the wire does not trip over the variable of a later `repeat`.
        assert_eq!(
            ex("wire A.1..1 -- B.1 [color=RD\nrepeat i in 1..2 {\npart P$i: bulb\n}\n"),
            "wire A.1 -- B.1 [color=RD\npart P1: bulb\npart P2: bulb\n"
        );
        let e = expand("wire A.1..1 -- B.1\n  [color=$q]\n").unwrap_err();
        assert_eq!((e.offset, e.message.as_str()), (19, "`q` is not defined"));
    }

    #[test]
    fn mistakes_name_the_line() {
        let e = expand("sheet A4\npart B$q: bulb\n").unwrap_err();
        assert_eq!((e.offset, e.message.as_str()), (9, "`q` is not defined"));
        assert!(expand("repeat i in 1..3 {\nx\n").is_err());
        assert!(expand("wire A.1..3 -- B.1..2\n").is_err());
        assert!(expand("repeat i in 1..99999 {\nx\n}\n").is_err());
        assert!(expand("let A = 1\nx ${A / 0}\n").is_err());
    }

    #[test]
    fn expansion_is_the_same_every_time() {
        let s = "let N = 4\nrepeat i in 1..N {\nwire A.$i -- B.$i\n}\n";
        assert_eq!(ex(s), ex(s));
    }
}
