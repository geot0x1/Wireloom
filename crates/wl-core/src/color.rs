//! Wire colours: IEC 60757 codes, `BASE/STRIPE` combinations and `#rrggbb`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Color {
    Bk,
    Bn,
    Rd,
    Og,
    Ye,
    Gn,
    Bu,
    Vt,
    Gy,
    Wh,
    Pk,
    Tq,
    Rgb(u8, u8, u8),
}

/// Language of the colour names written by `wire_labels colour`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    El,
    En,
}

/// IEC 60757 codes with their display colours.
const CODES: &[(&str, Color, &str)] = &[
    ("BK", Color::Bk, "#1c1c1c"),
    ("BN", Color::Bn, "#8b4a1c"),
    ("RD", Color::Rd, "#d62828"),
    ("OG", Color::Og, "#f38b00"),
    ("YE", Color::Ye, "#f2cf1d"),
    ("GN", Color::Gn, "#2a9d3a"),
    ("BU", Color::Bu, "#1e6fd9"),
    ("VT", Color::Vt, "#8e44ad"),
    ("GY", Color::Gy, "#8d99ae"),
    ("WH", Color::Wh, "#f7f7f7"),
    ("PK", Color::Pk, "#ff8fab"),
    ("TQ", Color::Tq, "#17b3a3"),
];

impl Color {
    fn parse_one(s: &str) -> Option<Color> {
        if let Some(hex) = s.strip_prefix('#') {
            // `#fff` is `#ffffff`.
            if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                let d = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|v| v * 17);
                return Some(Color::Rgb(d(0)?, d(1)?, d(2)?));
            }
            if hex.len() != 6 {
                return None;
            }
            let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            return Some(Color::Rgb(byte(0)?, byte(2)?, byte(4)?));
        }
        let upper = s.to_ascii_uppercase();
        CODES
            .iter()
            .find(|(code, _, _)| *code == upper)
            .map(|(_, c, _)| *c)
    }

    /// The colour's name in capitals; `None` for `#rrggbb`, which has none.
    pub fn name(self, language: Language) -> Option<&'static str> {
        let (el, en) = match self {
            Color::Bk => ("ΜΑΥΡΟ", "BLACK"),
            Color::Bn => ("ΚΑΦΕ", "BROWN"),
            Color::Rd => ("ΚΟΚΚΙΝΟ", "RED"),
            Color::Og => ("ΠΟΡΤΟΚΑΛΙ", "ORANGE"),
            Color::Ye => ("ΚΙΤΡΙΝΟ", "YELLOW"),
            Color::Gn => ("ΠΡΑΣΙΝΟ", "GREEN"),
            Color::Bu => ("ΜΠΛΕ", "BLUE"),
            Color::Vt => ("ΜΩΒ", "VIOLET"),
            Color::Gy => ("ΓΚΡΙ", "GREY"),
            Color::Wh => ("ΑΣΠΡΟ", "WHITE"),
            Color::Pk => ("ΡΟΖ", "PINK"),
            Color::Tq => ("ΤΙΡΚΟΥΑΖ", "TURQUOISE"),
            Color::Rgb(..) => return None,
        };
        Some(match language {
            Language::El => el,
            Language::En => en,
        })
    }

    /// CSS colour used for drawing.
    pub fn css(self) -> String {
        match self {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            c => CODES
                .iter()
                .find(|(_, k, _)| *k == c)
                .map(|(_, _, css)| (*css).to_string())
                .unwrap_or_default(),
        }
    }

    /// The code as written in scripts (`RD`, `#aabbcc`).
    pub fn code(self) -> String {
        match self {
            Color::Rgb(..) => self.css(),
            c => CODES
                .iter()
                .find(|(_, k, _)| *k == c)
                .map(|(code, _, _)| (*code).to_string())
                .unwrap_or_default(),
        }
    }

    /// Dark enough that black lettering on it would not be read.
    pub fn is_dark(self) -> bool {
        let hex = self.css();
        let part = |i: usize| {
            hex.get(i..i + 2)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .unwrap_or(0)
        };
        (part(1) * 299 + part(3) * 587 + part(5) * 114) / 1000 < 140
    }

    /// Light colours get a darker outline so they stay visible on white paper.
    pub fn is_light(self) -> bool {
        matches!(self, Color::Wh | Color::Ye | Color::Pk) || {
            if let Color::Rgb(r, g, b) = self {
                (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000 > 200
            } else {
                false
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WireColor {
    pub base: Color,
    pub stripe: Option<Color>,
}

impl Default for WireColor {
    fn default() -> Self {
        WireColor {
            base: Color::Bk,
            stripe: None,
        }
    }
}

impl WireColor {
    /// Parses `RD`, `rd`, `RD/WH`, `GNYE` or `#ff8800`.
    pub fn parse(s: &str) -> Option<WireColor> {
        if s.eq_ignore_ascii_case("GNYE") {
            return Some(WireColor {
                base: Color::Gn,
                stripe: Some(Color::Ye),
            });
        }
        match s.split_once('/') {
            Some((base, stripe)) => Some(WireColor {
                base: Color::parse_one(base)?,
                stripe: Some(Color::parse_one(stripe)?),
            }),
            None => Some(WireColor {
                base: Color::parse_one(s)?,
                stripe: None,
            }),
        }
    }

    /// `ΚΟΚΚΙΝΟ`, or `ΚΟΚΚΙΝΟ-ΑΣΠΡΟ` for a striped wire.
    pub fn name(&self, language: Language) -> Option<String> {
        let base = self.base.name(language)?;
        let Some(stripe) = self.stripe else {
            return Some(base.to_string());
        };
        let stripe = stripe.name(language)?;
        // The protective earth colour is called yellow-green in Greek.
        if language == Language::El && (self.base, self.stripe) == (Color::Gn, Some(Color::Ye)) {
            return Some(format!("{stripe}-{base}"));
        }
        Some(format!("{base}-{stripe}"))
    }

    pub fn code(&self) -> String {
        match self.stripe {
            Some(st) => format!("{}/{}", self.base.code(), st.code()),
            None => self.base.code(),
        }
    }
}

/// Conductor cross-section.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Gauge {
    Mm2(f64),
    Awg(u32),
}

impl Gauge {
    /// Parses `0.75`, `0.75mm2`, `18AWG`.
    pub fn parse(s: &str) -> Option<Gauge> {
        let lower = s.to_ascii_lowercase();
        if let Some(n) = lower.strip_suffix("awg") {
            return n.trim().parse().ok().map(Gauge::Awg);
        }
        let n = lower
            .strip_suffix("mm2")
            .or_else(|| lower.strip_suffix("mm²"))
            .unwrap_or(&lower);
        n.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| *v > 0.0)
            .map(Gauge::Mm2)
    }
}

impl std::fmt::Display for Gauge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Gauge::Mm2(v) => write!(f, "{v} mm²"),
            Gauge::Awg(n) => write!(f, "{n} AWG"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colours() {
        assert_eq!(
            WireColor::parse("rd"),
            Some(WireColor {
                base: Color::Rd,
                stripe: None
            })
        );
        assert_eq!(
            WireColor::parse("RD/WH"),
            Some(WireColor {
                base: Color::Rd,
                stripe: Some(Color::Wh)
            })
        );
        assert_eq!(WireColor::parse("GNYE").unwrap().code(), "GN/YE");
        assert_eq!(
            WireColor::parse("#FF8800").unwrap().base,
            Color::Rgb(255, 136, 0)
        );
        assert_eq!(WireColor::parse("RED"), None);
        assert_eq!(WireColor::parse("RD/"), None);
    }

    #[test]
    fn names_colours() {
        let name = |s: &str, l| WireColor::parse(s).unwrap().name(l);
        assert_eq!(name("VT", Language::El).as_deref(), Some("ΜΩΒ"));
        assert_eq!(name("RD/WH", Language::En).as_deref(), Some("RED-WHITE"));
        assert_eq!(
            name("GNYE", Language::El).as_deref(),
            Some("ΚΙΤΡΙΝΟ-ΠΡΑΣΙΝΟ")
        );
        assert_eq!(name("#ff8800", Language::El), None);
        assert_eq!(name("RD/#ff8800", Language::En), None);
    }

    #[test]
    fn parses_gauges() {
        assert_eq!(Gauge::parse("0.75"), Some(Gauge::Mm2(0.75)));
        assert_eq!(Gauge::parse("1.5mm2"), Some(Gauge::Mm2(1.5)));
        assert_eq!(Gauge::parse("18AWG"), Some(Gauge::Awg(18)));
        assert_eq!(Gauge::parse("x"), None);
    }
}
