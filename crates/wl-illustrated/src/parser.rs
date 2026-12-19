use super::*;
struct Grammar {
    board: Regex,
    attach: Regex,
    note: Regex,
}
impl Grammar {
    fn new() -> Self {
        let board = Regex::new(r#"^board (\w+)\s+(?:source\s+)?"([^"]+)"$"#).unwrap();
        let attach=Regex::new(r#"^attach (\w+):\s*(\w+)\s+to\s+(\w+)\.(\w+)(?:\s+"([^"]*)")?(?:\s+(?:using (\w+)|\[([^\]]+)\]))?(?:\s+side (up|down|left|right))?$"#).unwrap();
        let note = Regex::new(r#"^(?:annotate|show) (\w+)\.(\w+)\s+(?:as )?"([^"]+)"$"#).unwrap();
        Self {
            board,
            attach,
            note,
        }
    }
}
impl Project {
    fn owner(&self) -> &str {
        self.board.as_ref().map_or("", |(id, _)| id)
    }
    fn attach(&mut self, c: regex::Captures<'_>, line_number: usize) -> Result<(), String> {
        if &c[3] != self.owner() {
            return Err(format!("unknown board {}", &c[3]));
        }
        let kind = c[2].to_string();
        if self.device_lines.insert(c[1].into(), line_number).is_some() {
            return Err(format!("duplicate device ID {}", &c[1]));
        }
        let label = c
            .get(5)
            .map_or_else(|| kind.replace('_', " "), |s| s.as_str().to_string());
        let mapping = if let Some(name) = c.get(6) {
            self.interfaces
                .get(name.as_str())
                .ok_or_else(|| format!("unknown interface {}", name.as_str()))?
                .clone()
        } else {
            c.get(7).map_or("", |s| s.as_str()).into()
        };
        let device = Device {
            id: c[1].into(),
            icon: art::icon(&kind)?,
            line: line_number,
            kind,
            label,
            mapping,
            side: c.get(8).map_or("", |s| s.as_str()).into(),
        };
        if self.attachments.insert(c[4].into(), device).is_some() {
            return Err(format!("duplicate attachment on {}", &c[4]));
        }
        Ok(())
    }
    fn interface(&mut self, rest: &str) -> Result<(), String> {
        let (name, map) = rest
            .split_once(' ')
            .ok_or("expected interface NAME [pad:role,...]")?;
        if self
            .interfaces
            .insert(name.into(), map.trim().trim_matches(['[', ']']).into())
            .is_some()
        {
            return Err(format!("duplicate interface {name}"));
        }
        Ok(())
    }
    fn palette(&mut self, rest: &str) -> Result<(), String> {
        if rest != "industrial" {
            for item in rest.split(',') {
                let (role, color) = item
                    .trim()
                    .split_once('=')
                    .ok_or("expected palette ROLE=#rrggbb")?;
                let (role, color) = (role.trim(), color.trim());
                if !valid_color(color) {
                    return Err(format!("invalid palette colour {color}"));
                }
                self.colors.insert(role.into(), color.into());
            }
        }
        Ok(())
    }
    fn footprint_style(&mut self, rest: &str) -> Result<(), String> {
        let (pattern, style) = rest
            .split_once(' ')
            .ok_or("expected footprint_style PATTERN STYLE")?;
        if !matches!(
            style,
            "hidden" | "relay" | "supply" | "ic" | "capacitor" | "resistor" | "terminal_block"
        ) {
            return Err(format!("unsupported footprint style {style}"));
        }
        self.styles.push((
            pattern.trim_matches('"').trim_matches('*').into(),
            style.into(),
        ));
        Ok(())
    }
    fn board_options(&mut self, rest: &str) -> Result<(), String> {
        for opt in rest.split_whitespace() {
            let (k, v) = opt.split_once('=').ok_or("expected board option=value")?;
            match k {
                "scale" => self.scale = v.parse().map_err(|_| "invalid board scale")?,
                "gap" => self.gap = v.parse().map_err(|_| "invalid board gap")?,
                "tracks" => self.tracks = v != "hide",
                "silk" => self.silk = v != "hide",
                "view" => self.view = <View as clap::ValueEnum>::from_str(v, false)?,
                _ => return Err(format!("unknown board option {k}")),
            }
        }
        Ok(())
    }

    fn directive(&mut self, grammar: &Grammar, l: &str, line: usize) -> Result<bool, String> {
        if matches!(
            l,
            "sheet auto landscape" | "sheet auto" | "theme illustrated"
        ) {
            return Ok(true);
        }
        if let Some(c) = grammar.board.captures(l) {
            if self.board.is_some() {
                return Err("only one board per sheet is supported".into());
            }
            self.board = Some((c[1].into(), c[2].into()));
            self.board_line = line;
            return Ok(true);
        }
        if let Some(c) = grammar.attach.captures(l) {
            self.attach(c, line)?;
            return Ok(true);
        }
        if let Some(c) = grammar.note.captures(l) {
            if &c[1] != self.owner() {
                return Err(format!("unknown board {}", &c[1]));
            }
            self.annotations.insert(c[2].into(), (c[3].into(), line));
            return Ok(true);
        }
        match l.split_once(' ') {
            Some(("board_title", title)) => self.title = title.trim_matches('"').into(),
            Some(("interface", rest)) => self.interface(rest)?,
            Some(("palette", rest)) => self.palette(rest)?,
            Some(("footprint_style", rest)) => self.footprint_style(rest)?,
            Some(("board_options", rest)) => self.board_options(rest)?,
            Some(("board" | "attach", _)) => return Err(format!("invalid board declaration: {l}")),
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn parse(&mut self, src: &str, origins: &[usize]) -> Result<(), String> {
        let grammar = Grammar::new();
        for ((raw, code), &number) in wl_syntax::source_lines(src).zip(origins) {
            if !self
                .directive(&grammar, code, number)
                .map_err(|e| format!("{number}: {e}"))?
            {
                self.source.push_str(raw);
                self.source.push('\n');
                self.lines.push(number);
            }
        }
        Ok(())
    }
}
