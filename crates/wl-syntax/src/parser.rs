//! Parser for `.wl` files (grammar: docs/design.md §2.2), built with chumsky.
//!
//! The parser works directly on `&str`. Every lexeme parser eats the whitespace and comments that
//! follow it, so spans never include trailing trivia.

use chumsky::prelude::*;

use crate::ast::*;
use crate::diag::Diagnostic;
use crate::span::{FileId, Span, Spanned};

type Ex<'a> = extra::Err<Rich<'a, char>>;

/// Parses one source file. On a syntax error the item list is `None` and the diagnostics say why.
pub fn parse(file: FileId, src: &str) -> (Option<File>, Vec<Diagnostic>) {
    let (items, errors) = file_parser(file).parse(src).into_output_errors();
    let diags = errors
        .iter()
        .map(|e| syntax_diagnostic(file, src, e))
        .collect();
    (items.map(|items| File { items }), diags)
}

fn syntax_diagnostic(file: FileId, src: &str, e: &Rich<'_, char>) -> Diagnostic {
    let span = Span::new(file, e.span().start, e.span().end.max(e.span().start));
    let found = match e.found() {
        Some(c) => format!("`{}`", c.escape_debug()),
        None => "end of file".to_string(),
    };
    let mut expected: Vec<String> = e.expected().map(|p| p.to_string()).collect();
    expected.sort();
    expected.dedup();
    let label = match expected.len() {
        0 => format!("unexpected {found}"),
        1 => format!("expected {}", expected[0]),
        _ => format!("expected one of {}", expected.join(", ")),
    };
    // Make a zero-width span at end of file visible.
    let span = if span.start == span.end && span.end >= src.len() && !src.is_empty() {
        Span::new(file, src.len() - 1, src.len())
    } else {
        span
    };
    Diagnostic::error("E0001", format!("syntax error: unexpected {found}"))
        .with_primary(span, label)
}

fn sp(file: FileId, s: SimpleSpan) -> Span {
    Span::new(file, s.start, s.end)
}

// ── trivia & lexemes ────────────────────────────────────────────────────────

fn ws<'a>() -> impl Parser<'a, &'a str, (), Ex<'a>> + Clone {
    let comment = just("//").then(none_of("\n").repeated()).ignored();
    choice((text::whitespace().at_least(1).ignored(), comment))
        .repeated()
        .ignored()
}

/// A keyword, returning its span.
fn kw<'a>(file: FileId, k: &'static str) -> impl Parser<'a, &'a str, Span, Ex<'a>> + Clone {
    text::ascii::keyword(k)
        .map_with(move |_, e| sp(file, e.span()))
        .then_ignore(ws())
}

/// A punctuation symbol, returning its span.
fn sym<'a>(file: FileId, s: &'static str) -> impl Parser<'a, &'a str, Span, Ex<'a>> + Clone {
    // Match the whole symbol as one unit so a mismatch is reported at its start as "expected `--`"
    // rather than at its second character.
    let n = s.chars().count();
    any()
        .repeated()
        .exactly(n)
        .to_slice()
        .filter(move |t: &&str| *t == s)
        .map_with(move |_, e| sp(file, e.span()))
        .labelled(s)
        .then_ignore(ws())
}

fn ident_raw<'a>(file: FileId) -> impl Parser<'a, &'a str, Ident, Ex<'a>> + Clone {
    text::ascii::ident()
        .map_with(move |s: &str, e| Spanned::new(s.to_string(), sp(file, e.span())))
        .labelled("identifier")
}

fn ident<'a>(file: FileId) -> impl Parser<'a, &'a str, Ident, Ex<'a>> + Clone {
    ident_raw(file).then_ignore(ws())
}

fn plain_string<'a>() -> impl Parser<'a, &'a str, String, Ex<'a>> + Clone {
    let escape = just('\\').ignore_then(choice((
        just('\\'),
        just('"'),
        just('n').to('\n'),
        just('t').to('\t'),
    )));
    none_of("\\\"\n")
        .or(escape)
        .repeated()
        .collect::<String>()
        .delimited_by(just('"'), just('"'))
}

fn string_raw<'a>(file: FileId) -> impl Parser<'a, &'a str, Spanned<String>, Ex<'a>> + Clone {
    let triple = just("\"\"\"")
        .ignore_then(any().and_is(just("\"\"\"").not()).repeated().to_slice())
        .then_ignore(just("\"\"\""))
        .map(dedent);
    choice((triple, plain_string()))
        .map_with(move |s, e| Spanned::new(s, sp(file, e.span())))
        .labelled("string")
}

fn string<'a>(file: FileId) -> impl Parser<'a, &'a str, Spanned<String>, Ex<'a>> + Clone {
    string_raw(file).then_ignore(ws())
}

fn number<'a>(file: FileId) -> impl Parser<'a, &'a str, Spanned<f64>, Ex<'a>> + Clone {
    just('-')
        .or_not()
        .then(text::digits(10))
        .then(just('.').then(text::digits(10)).or_not())
        .to_slice()
        .map_with(move |s: &str, e| {
            Spanned::new(s.parse::<f64>().unwrap_or(0.0), sp(file, e.span()))
        })
        .labelled("number")
        .then_ignore(ws())
}

fn uint<'a>(file: FileId) -> impl Parser<'a, &'a str, Spanned<u32>, Ex<'a>> + Clone {
    text::int(10)
        .try_map(move |s: &str, span| {
            s.parse::<u32>()
                .map(|n| Spanned::new(n, sp(file, span)))
                .map_err(|_| Rich::custom(span, "number too large"))
        })
        .labelled("integer")
        .then_ignore(ws())
}

/// A definition name, optionally qualified by an import alias: `belt` or `bk.belt`.
fn def_name<'a>(file: FileId) -> impl Parser<'a, &'a str, Ident, Ex<'a>> + Clone {
    ident_raw(file)
        .separated_by(just('.'))
        .at_least(1)
        .collect::<Vec<_>>()
        .map(|parts| {
            let span = parts[0].span.to(parts[parts.len() - 1].span);
            let name: Vec<&str> = parts.iter().map(|p| p.node.as_str()).collect();
            Spanned::new(name.join("."), span)
        })
        .then_ignore(ws())
}

fn point<'a>(file: FileId) -> impl Parser<'a, &'a str, (At, Span), Ex<'a>> + Clone {
    number(file)
        .then_ignore(sym(file, ","))
        .then(number(file))
        .map(|(x, y)| {
            (
                At {
                    x: x.node,
                    y: y.node,
                },
                x.span.to(y.span),
            )
        })
}

fn opt_at<'a>(file: FileId) -> impl Parser<'a, &'a str, Option<(At, Span)>, Ex<'a>> + Clone {
    kw(file, "at").ignore_then(point(file)).or_not()
}

/// Pin name: `[A-Za-z0-9_+]+` or a quoted string. No trailing whitespace consumed.
fn pin_name_raw<'a>(file: FileId) -> impl Parser<'a, &'a str, PinName, Ex<'a>> + Clone {
    let bare = any()
        .filter(|c: &char| c.is_ascii_alphanumeric() || *c == '_' || *c == '+')
        .repeated()
        .at_least(1)
        .to_slice()
        .map(str::to_string);
    choice((bare, plain_string()))
        .map_with(move |s, e| Spanned::new(s, sp(file, e.span())))
        .labelled("pin name")
}

fn pin_name<'a>(file: FileId) -> impl Parser<'a, &'a str, PinName, Ex<'a>> + Clone {
    pin_name_raw(file).then_ignore(ws())
}

/// `ID.PIN` with no whitespace around the dot.
fn pin_ref<'a>(file: FileId) -> impl Parser<'a, &'a str, PinRef, Ex<'a>> + Clone {
    ident_raw(file)
        .then_ignore(just('.'))
        .then(pin_name_raw(file))
        .map(|(node, pin)| {
            let span = node.span.to(pin.span);
            PinRef { node, pin, span }
        })
        .labelled("pin reference (e.g. X1.A3)")
        .then_ignore(ws())
}

/// Attribute or title value: a string or a bare word such as `RD/WH`, `1.0`, `#ff8800`.
fn value<'a>(file: FileId) -> impl Parser<'a, &'a str, Value, Ex<'a>> + Clone {
    let bare = any()
        .filter(|c: &char| c.is_ascii_alphanumeric() || "_+#./-".contains(*c))
        .repeated()
        .at_least(1)
        .to_slice()
        .map_with(move |s: &str, e| Value {
            text: s.to_string(),
            quoted: false,
            span: sp(file, e.span()),
        });
    let quoted = string_raw(file).map(|s| Value {
        text: s.node,
        quoted: true,
        span: s.span,
    });
    choice((quoted, bare)).labelled("value").then_ignore(ws())
}

fn attrs<'a>(file: FileId) -> impl Parser<'a, &'a str, Vec<Attr>, Ex<'a>> + Clone {
    ident(file)
        .then(sym(file, "=").ignore_then(value(file)).or_not())
        .map(|(key, value)| {
            let value = value.unwrap_or_else(|| Value {
                text: "true".to_string(),
                quoted: false,
                span: key.span,
            });
            Attr { key, value }
        })
        .separated_by(sym(file, ","))
        .allow_trailing()
        .collect::<Vec<_>>()
        .delimited_by(sym(file, "["), sym(file, "]"))
}

fn opt_attrs<'a>(file: FileId) -> impl Parser<'a, &'a str, Vec<Attr>, Ex<'a>> + Clone {
    attrs(file).or_not().map(Option::unwrap_or_default)
}

// ── items ───────────────────────────────────────────────────────────────────

fn file_parser<'a>(file: FileId) -> impl Parser<'a, &'a str, Vec<Item>, Ex<'a>> {
    ws().ignore_then(item(file).repeated().collect::<Vec<_>>())
        .then_ignore(end())
}

fn item<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let import = kw(file, "import")
        .ignore_then(string(file))
        .then(kw(file, "as").ignore_then(ident(file)).or_not())
        .map(|(path, alias)| Item::Import { path, alias });

    // `sheet 1100x850` is kept as a size name; lowering reads the numbers.
    let custom = kw(file, "sheet")
        .then(number(file))
        .then_ignore(sym(file, "x"))
        .then(number(file))
        .then(opt_attrs(file))
        .map(|(((k, w), h), attrs)| Item::Sheet {
            size: Spanned::new(format!("{}x{}", w.node, h.node), w.span.to(h.span)),
            orientation: None,
            attrs,
            span: k.to(h.span),
        });

    let sheet = kw(file, "sheet")
        .then(ident(file))
        .then(ident(file).or_not())
        .then(opt_attrs(file))
        .map(|(((k, size), orientation), attrs)| {
            let end = orientation.as_ref().map_or(size.span, |o| o.span);
            Item::Sheet {
                size,
                orientation,
                attrs,
                span: k.to(end),
            }
        });

    let view = kw(file, "connector_view")
        .then(ident(file))
        .map(|(k, view)| Item::ConnectorView {
            span: k.to(view.span),
            view,
        });

    let theme = kw(file, "theme")
        .then(ident(file))
        .map(|(k, name)| Item::Theme {
            span: k.to(name.span),
            name,
        });

    // Only `colour` takes a second word, so that the next item is never eaten.
    let colour = choice((kw(file, "colour"), kw(file, "color")))
        .then(ident(file))
        .map(|(span, language)| (Spanned::new("colour".to_string(), span), Some(language)));
    let wire_labels = kw(file, "wire_labels")
        .then(choice((colour, ident(file).map(|what| (what, None)))))
        .map(|(k, (what, language))| Item::WireLabels {
            span: k.to(language.as_ref().map_or(what.span, |l| l.span)),
            what,
            language,
        });

    let wire_crossings = kw(file, "wire_crossings")
        .then(ident(file))
        .map(|(k, mode)| Item::WireCrossings {
            span: k.to(mode.span),
            mode,
        });

    let title = kw(file, "title")
        .then(
            ident(file)
                .then(value(file))
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|(k, (entries, close))| {
            Item::Title(TitleDecl {
                entries,
                span: k.to(close),
            })
        });

    choice((
        import,
        custom,
        sheet,
        view,
        theme,
        wire_labels,
        wire_crossings,
        title,
        connector(file),
        partdef(file),
        module(file),
        use_item(file),
        part(file),
        wire(file).boxed(),
        net(file),
        cable(file),
        block(file),
        image(file),
        frame(file),
        table(file),
        show(file),
        page(file),
        note(file),
        bus(file).boxed(),
        legend(file).boxed(),
        unused(file).boxed(),
    ))
    .labelled("item (import, sheet, theme, wire_labels, wire_crossings, title, connector, partdef, module, use, part, wire, net, cable, block, image, frame, table, show, page, note, bus, legend, unused)")
    .boxed()
}

fn use_item<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "use")
        .then(ident(file))
        .then_ignore(sym(file, ":"))
        .then(def_name(file))
        .then(opt_at(file))
        .map(|(((k, id), module), at)| {
            let end = at.map_or(module.span, |a| a.1);
            Item::Use(UseDecl {
                span: k.to(end),
                id,
                module,
                at: at.map(|a| a.0),
            })
        })
}

fn module<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let port = kw(file, "port")
        .then(pin_name(file))
        .then_ignore(sym(file, "="))
        .then(pin_ref(file))
        .map(|((k, name), pin)| {
            Item::Port(PortDecl {
                span: k.to(pin.span),
                name,
                pin,
            })
        });
    let body = choice((
        connector(file),
        use_item(file),
        part(file),
        wire(file),
        net(file),
        cable(file),
        block(file),
        image(file),
        frame(file),
        table(file),
        show(file),
        note(file),
        port,
    ))
    .labelled("module item (connector, part, use, wire, net, cable, block, image, frame, table, show, note, port)")
    .boxed();

    kw(file, "module")
        .then(ident(file))
        .then(
            body.repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|((k, name), (items, close))| {
            Item::Module(ModuleDecl {
                name,
                items,
                span: k.to(close),
            })
        })
}

fn connector<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let grid = kw(file, "grid")
        .then(uint(file))
        .then_ignore(sym(file, "x"))
        .then(uint(file))
        .map(|((k, rows), cols)| ConnectorEntry::Grid {
            span: k.to(cols.span),
            rows,
            cols,
        });

    let pin_item = choice((
        sym(file, "-").map(PinItem::Hole),
        pin_name(file)
            .then(sym(file, "..").ignore_then(pin_name(file)).or_not())
            .map(|(from, to)| match to {
                Some(to) => PinItem::Range {
                    span: from.span.to(to.span),
                    from,
                    to,
                },
                None => PinItem::Single(from),
            }),
    ));
    let pins = kw(file, "pins").ignore_then(
        pin_item
            .separated_by(sym(file, ","))
            .at_least(1)
            .collect::<Vec<_>>()
            .map(ConnectorEntry::Pins),
    );
    let fill = kw(file, "fill")
        .ignore_then(ident(file))
        .map(ConnectorEntry::Fill);
    let exit = kw(file, "exit")
        .ignore_then(ident(file))
        .map(ConnectorEntry::Exit);
    let view = kw(file, "view")
        .ignore_then(ident(file))
        .map(ConnectorEntry::View);
    let labels = kw(file, "label").ignore_then(
        pin_name(file)
            .then(string(file))
            .separated_by(sym(file, ","))
            .at_least(1)
            .collect::<Vec<_>>()
            .map(ConnectorEntry::Labels),
    );
    let style = kw(file, "style")
        .ignore_then(ident(file))
        .map(ConnectorEntry::Style);
    let shell = kw(file, "shell")
        .ignore_then(ident(file))
        .map(ConnectorEntry::Shell);
    let cell = kw(file, "cell")
        .then(number(file))
        .then_ignore(sym(file, "x"))
        .then(number(file))
        .map(|((k, w), h)| ConnectorEntry::Cell {
            span: k.to(h.span),
            w,
            h,
        });
    let sides = kw(file, "side").ignore_then(
        pin_name(file)
            .then(ident(file))
            .separated_by(sym(file, ","))
            .at_least(1)
            .collect::<Vec<_>>()
            .map(ConnectorEntry::Sides),
    );
    let key = kw(file, "key")
        .ignore_then(ident(file))
        .map(ConnectorEntry::Key);
    let label_side = kw(file, "labels")
        .ignore_then(ident(file))
        .map(ConnectorEntry::LabelSide);
    let entry = choice((
        grid, pins, fill, exit, view, labels, style, shell, cell, sides, key, label_side,
    ))
    .labelled(
        "connector entry (grid, pins, fill, exit, view, label, labels, style, shell, cell, side, key)",
    );

    kw(file, "connector")
        .then(ident(file))
        .then(string(file).or_not())
        .then(
            entry
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .then(opt_at(file))
        .map(|((((k, id), name), (entries, close)), at)| {
            Item::Connector(ConnectorDecl {
                id,
                name,
                entries,
                at: at.map(|a| a.0),
                span: k.to(at.map_or(close, |a| a.1)),
            })
        })
}

fn partdef<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let svg = kw(file, "svg")
        .ignore_then(string(file))
        .map(PartDefEntry::Svg);
    let layer = kw(file, "layer")
        .ignore_then(ident(file))
        .map(PartDefEntry::Layer);
    let size = kw(file, "size")
        .then(number(file))
        .then_ignore(sym(file, "x"))
        .then(number(file))
        .map(|((k, w), h)| PartDefEntry::Size {
            span: k.to(h.span),
            w,
            h,
        });
    let pin = kw(file, "pin")
        .then(pin_name(file))
        .then_ignore(kw(file, "at"))
        .then(number(file))
        .then_ignore(sym(file, ","))
        .then(number(file))
        .then_ignore(kw(file, "exit"))
        .then(ident(file))
        .map(|((((k, name), x), y), exit)| PartDefEntry::Pin {
            span: k.to(exit.span),
            name,
            x,
            y,
            exit,
        });
    let entry = choice((svg, layer, size, pin)).labelled("partdef entry (svg, layer, size, pin)");

    kw(file, "partdef")
        .then(ident(file))
        .then(
            entry
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|((k, name), (entries, close))| {
            Item::PartDef(PartDefDecl {
                name,
                entries,
                span: k.to(close),
            })
        })
}

fn part<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "part")
        .then(ident(file))
        .then_ignore(sym(file, ":"))
        .then(def_name(file))
        .then(opt_attrs(file))
        .then(opt_at(file))
        .map(|((((k, id), def), attrs), at)| {
            let end = attrs.last().map_or(def.span, |a| a.value.span);
            Item::Part(PartDecl {
                span: k.to(at.map_or(end, |a| a.1)),
                id,
                def,
                attrs,
                at: at.map(|a| a.0),
            })
        })
}

/// A pin reference or `end "text" (at X,Y)?`.
fn endpoint<'a>(file: FileId) -> impl Parser<'a, &'a str, (Endpoint, Span), Ex<'a>> + Clone {
    let pin = pin_ref(file).map(|p| {
        let span = p.span;
        (Endpoint::Pin(p), span)
    });
    let end = kw(file, "end")
        .then(string(file))
        .then(opt_at(file))
        .map(|((k, text), at)| {
            let span = k.to(at.map_or(text.span, |a| a.1));
            let decl = EndDecl {
                text,
                at: at.map(|a| a.0),
                span,
            };
            (Endpoint::End(decl), span)
        });
    choice((pin, end))
}

fn wire<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "wire")
        .then(ident(file).then_ignore(sym(file, ":")).or_not())
        .then(endpoint(file))
        .then_ignore(sym(file, "--"))
        .then(endpoint(file))
        .then(opt_attrs(file))
        .then(
            kw(file, "pairs")
                .ignore_then(endpoint(file))
                .then_ignore(sym(file, "--"))
                .then(endpoint(file))
                .then(opt_attrs(file))
                .or_not(),
        )
        .then(
            kw(file, "via")
                .ignore_then(
                    point(file)
                        .separated_by(sym(file, ","))
                        .at_least(1)
                        .collect::<Vec<_>>(),
                )
                .or_not()
                .map(Option::unwrap_or_default),
        )
        .map(|((((((k, id), from), to), attrs), pair), via)| {
            let end = attrs.last().map_or(to.1, |a| a.value.span);
            let pair = pair.map(|((from, to), attrs)| {
                Box::new(PairDecl {
                    span: from.1.to(attrs.last().map_or(to.1, |a| a.value.span)),
                    from: from.0,
                    to: to.0,
                    attrs,
                })
            });
            let end = pair.as_ref().map_or(end, |p| p.span);
            Item::Wire(WireDecl {
                span: k.to(via.last().map_or(end, |v| v.1)),
                id,
                from: from.0,
                to: to.0,
                attrs,
                via: via.into_iter().map(|v| v.0).collect(),
                pair,
            })
        })
}

fn net<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let member = endpoint(file)
        .then(opt_attrs(file))
        .then_ignore(sym(file, ",").or_not())
        .map(|((pin, _), attrs)| NetMember { pin, attrs });

    let splice = kw(file, "splice")
        .then(ident(file).or_not())
        .then(
            member
                .clone()
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|((k, name), (members, close))| SpliceDecl {
            name,
            members,
            span: k.to(close),
        });

    #[derive(Clone)]
    enum Entry {
        Member(NetMember),
        Splice(SpliceDecl),
    }
    let entry = choice((member.map(Entry::Member), splice.map(Entry::Splice)));

    kw(file, "net")
        .then(choice((string(file), ident(file))).labelled("net name"))
        .then(opt_attrs(file))
        .then(
            entry
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|(((k, name), attrs), (entries, close))| {
            let (mut members, mut splices) = (Vec::new(), Vec::new());
            for e in entries {
                match e {
                    Entry::Member(m) => members.push(m),
                    Entry::Splice(s) => splices.push(s),
                }
            }
            Item::Net(NetDecl {
                name,
                attrs,
                members,
                splices,
                span: k.to(close),
            })
        })
}

fn bus<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "bus")
        .then(choice((string(file), ident(file))).labelled("bus name"))
        .then(opt_attrs(file))
        .then(
            pin_ref(file)
                .then_ignore(sym(file, ",").or_not())
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|(((k, name), attrs), (members, close))| {
            Item::Bus(BusDecl {
                name,
                attrs,
                members,
                span: k.to(close),
            })
        })
}

fn unused<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let pins = just('.')
        .ignore_then(pin_name_raw(file))
        .then(just("..").ignore_then(pin_name_raw(file)).or_not());
    let target = ident_raw(file)
        .then(pins.or_not())
        .then_ignore(ws())
        .map(|(node, pins)| {
            let end = pins.as_ref().map_or(node.span, |(first, last)| {
                last.as_ref().map_or(first.span, |l| l.span)
            });
            UnusedTarget {
                span: node.span.to(end),
                node,
                pins,
            }
        });
    kw(file, "unused")
        .then(
            target
                .separated_by(sym(file, ","))
                .at_least(1)
                .collect::<Vec<_>>(),
        )
        .map(|(k, targets)| {
            Item::Unused(UnusedDecl {
                span: k.to(targets[targets.len() - 1].span),
                targets,
            })
        })
}

fn legend<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let entry = value(file)
        .then(string(file).or_not())
        .then_ignore(sym(file, ",").or_not());
    kw(file, "legend")
        .then(ident(file))
        .then(opt_attrs(file))
        .then(
            entry
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .then(opt_at(file))
        .map(|((((k, id), attrs), (entries, close)), at)| {
            Item::Legend(LegendDecl {
                id,
                attrs,
                entries,
                at: at.map(|a| a.0),
                span: k.to(at.map_or(close, |a| a.1)),
            })
        })
}

fn cable<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let core = sym(file, "#")
        .ignore_then(uint(file))
        .then(endpoint(file))
        .then_ignore(sym(file, "--"))
        .then(endpoint(file))
        .then(opt_attrs(file))
        .map(|(((number, from), to), attrs)| {
            let end = attrs.last().map_or(to.1, |a| a.value.span);
            CoreDecl {
                span: number.span.to(end),
                number,
                from: from.0,
                to: to.0,
                attrs,
            }
        });

    kw(file, "cable")
        .then(ident(file))
        .then(string(file).or_not())
        .then(opt_attrs(file))
        .then(
            core.repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .then(opt_at(file))
        .map(|(((((k, id), name), attrs), (cores, close)), at)| {
            Item::Cable(CableDecl {
                span: k.to(at.map_or(close, |a| a.1)),
                id,
                name,
                attrs,
                cores,
                at: at.map(|a| a.0),
            })
        })
}

fn block<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    #[derive(Clone)]
    enum Entry {
        Size(Spanned<f64>, Spanned<f64>),
        Side(Ident, Vec<PinName>),
    }
    let size = kw(file, "size")
        .ignore_then(number(file))
        .then_ignore(sym(file, "x"))
        .then(number(file))
        .map(|(w, h)| Entry::Size(w, h));
    let side = ident(file)
        .then(
            pin_name(file)
                .separated_by(sym(file, ","))
                .at_least(1)
                .collect::<Vec<_>>(),
        )
        .map(|(side, pins)| Entry::Side(side, pins));

    kw(file, "block")
        .then(ident(file))
        .then(string(file).or_not())
        .then(opt_attrs(file))
        .then(
            choice((size, side))
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty())
                .or_not(),
        )
        .then(opt_at(file))
        .map(|(((((k, id), title), attrs), braces), at)| {
            // The braces may be left out when there is nothing to put in them.
            let head = attrs
                .last()
                .map(|a| a.value.span)
                .or(title.as_ref().map(|t| t.span))
                .unwrap_or(id.span);
            let (entries, close) = braces.unwrap_or_else(|| (Vec::new(), head));
            let (mut size, mut sides) = (None, Vec::new());
            for e in entries {
                match e {
                    Entry::Size(w, h) => size = Some((w, h)),
                    Entry::Side(side, pins) => sides.push((side, pins)),
                }
            }
            Item::Block(BlockDecl {
                span: k.to(at.map_or(close, |a| a.1)),
                id,
                title,
                attrs,
                size,
                sides,
                at: at.map(|a| a.0),
            })
        })
}

fn image<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "image")
        .then(ident(file))
        .then(string(file))
        .then(opt_attrs(file))
        .then(opt_at(file))
        .map(|((((k, id), path), attrs), at)| {
            let end = attrs.last().map_or(path.span, |a| a.value.span);
            Item::Image(ImageDecl {
                span: k.to(at.map_or(end, |a| a.1)),
                id,
                path,
                attrs,
                at: at.map(|a| a.0),
            })
        })
}

fn frame<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "frame")
        .then(ident(file))
        .then(string(file).or_not())
        .then(opt_attrs(file))
        .then(
            ident(file)
                .then_ignore(sym(file, ",").or_not())
                .repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|((((k, id), title), attrs), (members, close))| {
            Item::Frame(FrameDecl {
                span: k.to(close),
                id,
                title,
                attrs,
                members,
            })
        })
}

fn table<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let row = string(file)
        .separated_by(sym(file, "|"))
        .at_least(1)
        .collect::<Vec<_>>();
    kw(file, "table")
        .then(ident(file))
        .then(opt_attrs(file))
        .then(
            row.separated_by(sym(file, ";"))
                .allow_trailing()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .then(opt_at(file))
        .map(|((((k, id), attrs), (rows, close)), at)| {
            Item::Table(TableDecl {
                span: k.to(at.map_or(close, |a| a.1)),
                id,
                attrs,
                rows,
                at: at.map(|a| a.0),
            })
        })
}

fn show<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "show")
        .then(ident(file))
        .then_ignore(sym(file, ":"))
        .then(ident(file))
        .then(opt_attrs(file))
        .then(opt_at(file))
        .map(|((((k, id), target), attrs), at)| {
            let end = attrs.last().map_or(target.span, |a| a.value.span);
            Item::Show(ShowDecl {
                span: k.to(at.map_or(end, |a| a.1)),
                id,
                target,
                attrs,
                at: at.map(|a| a.0),
            })
        })
}

fn page<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    let body = choice((
        connector(file),
        use_item(file),
        part(file),
        wire(file).boxed(),
        net(file),
        cable(file),
        block(file),
        image(file),
        frame(file),
        table(file),
        show(file),
        note(file),
        bus(file).boxed(),
        legend(file).boxed(),
        unused(file).boxed(),
    ))
    .labelled("page item (connector, part, use, wire, net, cable, block, image, frame, table, show, note, bus, legend, unused)")
    .boxed();
    kw(file, "page")
        .then(string(file).or_not())
        .then(
            body.repeated()
                .collect::<Vec<_>>()
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .map(|((k, name), (items, close))| {
            Item::Page(PageDecl {
                name,
                items,
                span: k.to(close),
            })
        })
}

fn note<'a>(file: FileId) -> impl Parser<'a, &'a str, Item, Ex<'a>> + Clone {
    kw(file, "note")
        .then(ident(file))
        .then(ident(file))
        .then(opt_attrs(file))
        .then(
            string(file)
                .then(sym(file, "}").labelled("`}`"))
                .delimited_by(sym(file, "{"), empty()),
        )
        .then(opt_at(file))
        .map(|(((((k, id), kind), attrs), (text, close)), at)| {
            Item::Note(NoteDecl {
                id,
                kind,
                attrs,
                text,
                at: at.map(|a| a.0),
                span: k.to(at.map_or(close, |a| a.1)),
            })
        })
}

/// Turns the body of a `"""` string into text: drops a blank first and last line and removes the
/// indentation common to all non-blank lines.
fn dedent(raw: &str) -> String {
    let raw = raw.replace("\r\n", "\n");
    let mut lines: Vec<&str> = raw.split('\n').collect();
    if lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.len() >= indent {
                &l[indent..]
            } else {
                l.trim_start()
            }
        })
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(src: &str) -> Vec<Item> {
        let (file, diags) = parse(FileId(0), src);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
        file.expect("parse produced no output").items
    }

    #[test]
    fn parses_connector_with_ranges_holes_and_labels() {
        let items = parse_ok(
            r#"
            connector X1 "ECU main" {
              grid 2x3
              pins A1..A2, -, B1, "V-", IN4   // trailing comment
              exit right
              view rear
              label A1 "+24V IN", B1 "Γείωση"
            }"#,
        );
        let Item::Connector(c) = &items[0] else {
            panic!("not a connector")
        };
        assert_eq!(c.id.node, "X1");
        assert_eq!(c.name.as_ref().unwrap().node, "ECU main");
        assert_eq!(c.entries.len(), 5);
        let ConnectorEntry::Pins(pins) = &c.entries[1] else {
            panic!()
        };
        assert!(
            matches!(&pins[0], PinItem::Range { from, to, .. } if from.node == "A1" && to.node == "A2")
        );
        assert!(matches!(&pins[1], PinItem::Hole(_)));
        assert!(matches!(&pins[3], PinItem::Single(p) if p.node == "V-"));
        let ConnectorEntry::Labels(l) = &c.entries[4] else {
            panic!()
        };
        assert_eq!(l[1].1.node, "Γείωση");
    }

    #[test]
    fn parses_wires_with_optional_id_and_odd_pin_names() {
        let items = parse_ok(
            "wire X1.A1 -- F1.1 [color=RD/WH, gauge=1.0, label=\"Τροφοδοσία\"]\n\
             wire W7: B1.0V--B2.V+\n",
        );
        let Item::Wire(w) = &items[0] else { panic!() };
        assert!(w.id.is_none());
        assert_eq!(w.attrs[0].value.text, "RD/WH");
        assert_eq!(w.attrs[2].value.text, "Τροφοδοσία");
        let Item::Wire(w) = &items[1] else { panic!() };
        assert_eq!(w.id.as_ref().unwrap().node, "W7");
        let (Endpoint::Pin(from), Endpoint::Pin(to)) = (&w.from, &w.to) else {
            panic!()
        };
        assert_eq!(from.pin.node, "0V");
        assert_eq!(to.pin.node, "V+");
    }

    #[test]
    fn parses_free_wire_ends() {
        let items = parse_ok("wire X1.1 -- end \"24V DC\" at 40,-8 [color=RD]\nwire end.1 -- X1.2");
        let Item::Wire(w) = &items[0] else { panic!() };
        let Endpoint::End(e) = &w.to else { panic!() };
        assert_eq!(e.text.node, "24V DC");
        assert_eq!(e.at, Some(At { x: 40.0, y: -8.0 }));
        assert_eq!(w.attrs.len(), 1);
        // A component may still be called `end`.
        let Item::Wire(w) = &items[1] else { panic!() };
        assert!(matches!(&w.from, Endpoint::Pin(p) if p.node.node == "end"));
    }

    #[test]
    fn parses_cables_and_splice_blocks() {
        let items = parse_ok(
            "cable C1 \"Cable 2x0.5\" [rotate=90] { #1 X1.1 -- end \"A\" [color=BK..RD] #7 X1.2 -- X2.1 } at 40,80\n\
             net G { A.1, splice { B.1 end \"GND\" } splice S { C.1 } }",
        );
        let Item::Cable(c) = &items[0] else { panic!() };
        assert_eq!(c.cores.len(), 2);
        assert_eq!(c.cores[1].number.node, 7);
        assert_eq!(c.cores[0].attrs[0].value.text, "BK..RD");
        assert!(c.at.is_some());
        let Item::Net(n) = &items[1] else { panic!() };
        assert_eq!((n.members.len(), n.splices.len()), (1, 2));
        assert_eq!(n.splices[1].name.as_ref().unwrap().node, "S");
    }

    #[test]
    fn parses_blocks_images_and_flag_attributes() {
        let items = parse_ok(
            "block B \"Battery\" at 0,0\n\
             block P \"PSU\" [corner=round] { size 96 x 64 top \"24V DC\", GND left + } at 8,8\n\
             image D \"drum.png\" [size=520x520]\n\
             note N text [bold, size=14] { \"x\" }",
        );
        let Item::Block(b) = &items[0] else { panic!() };
        assert!(b.sides.is_empty() && b.at.is_some());
        let Item::Block(b) = &items[1] else { panic!() };
        assert_eq!(b.sides.len(), 2);
        assert_eq!(b.sides[0].1[0].node, "24V DC");
        assert_eq!(b.sides[1].1[0].node, "+");
        let Item::Image(i) = &items[2] else { panic!() };
        assert_eq!(i.attrs[0].value.text, "520x520");
        let Item::Note(n) = &items[3] else { panic!() };
        assert_eq!(n.attrs[0].value.text, "true");
    }

    #[test]
    fn parses_frames_and_tables() {
        let items = parse_ok(
            "frame F \"Optional\" [title=bottom] { A, B C }\n\
             table T [header=no] { \"S/N\" | \"Meter\" ; \"\" | \"MK10A\" ; } at 8,8",
        );
        let Item::Frame(f) = &items[0] else { panic!() };
        assert_eq!(f.members.len(), 3);
        let Item::Table(t) = &items[1] else { panic!() };
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[1][1].node, "MK10A");
        assert!(t.at.is_some());
    }

    #[test]
    fn parses_pages_shows_and_shells() {
        let items = parse_ok(
            "connector X { style pads shell box pins 1 }\n\
             page \"Inside\" { show Y : X [view=rear] at 8,8 }",
        );
        let Item::Page(p) = &items[1] else { panic!() };
        assert_eq!(p.name.as_ref().unwrap().node, "Inside");
        assert!(matches!(&p.items[0], Item::Show(s) if s.target.node == "X"));
    }

    #[test]
    fn parses_custom_sheets_and_label_settings() {
        let items = parse_ok(
            "sheet 1100x850\nwire_labels rotated\nwire_labels colour el\nnote n text { \"x\" }",
        );
        assert!(matches!(&items[0], Item::Sheet { size, .. } if size.node == "1100x850"));
        assert!(matches!(&items[1], Item::WireLabels { language: None, .. }));
        assert!(matches!(
            &items[2],
            Item::WireLabels {
                language: Some(_),
                ..
            }
        ));
        assert_eq!(items.len(), 4);
    }

    #[test]
    fn parses_net_note_partdef_and_title() {
        let items = parse_ok(
            r#"
            import "std/parts.wlib"
            sheet A3 landscape
            connector_view mating
            title { title "Τίτλος" version "1.2" page 1/3 }
            partdef fuse { svg "fuse.svg" size 60 x 20 pin 1 at 0,10 exit left pin 2 at 60,10 exit right }
            part F1: fuse [label="F1 5A"]
            net "+24V DC" [color=RD] { F1.2, X2.1
              B2.V+ [color=RD/WH] }
            note N1 warning [attach=X1] {
              """
              ΠΡΟΣΟΧΗ: γραμμή 1
                indented line 2
              """
            }"#,
        );
        assert_eq!(items.len(), 8);
        let Item::Net(n) = &items[6] else { panic!() };
        assert_eq!(n.name.node, "+24V DC");
        assert_eq!(n.members.len(), 3);
        assert_eq!(n.members[2].attrs[0].value.text, "RD/WH");
        let Item::Note(n) = &items[7] else { panic!() };
        assert_eq!(n.text.node, "ΠΡΟΣΟΧΗ: γραμμή 1\n  indented line 2");
    }

    #[test]
    fn parses_pairs_buses_legends_and_sheet_looks() {
        let items = parse_ok(
            r#"
            sheet A4 landscape [background=#d9f1ff]
            sheet 1100x850 [background=#fff]
            wire_crossings hop
            wire W1: A.1 -- B.1 [color=RD, gap=12] pairs A.2 -- B.2 [color=BK] via 40,40
            wire A.3 -- end "x"
            bus L1 [color=RD] { M1.IN, M2.IN
              M3.IN }
            legend LG [title="Wires"] { RD "Live", BK, GNYE "Earth" } at 40,80
            legend LG2 { }
            "#,
        );
        assert_eq!(items.len(), 8);
        assert!(matches!(&items[0], Item::Sheet { attrs, .. } if attrs[0].value.text == "#d9f1ff"));
        assert!(
            matches!(&items[1], Item::Sheet { size, attrs, .. } if size.node == "1100x850" && attrs.len() == 1)
        );
        assert!(matches!(&items[2], Item::WireCrossings { mode, .. } if mode.node == "hop"));
        let Item::Wire(w) = &items[3] else { panic!() };
        let pair = w.pair.as_ref().expect("pairs");
        assert_eq!(pair.attrs[0].value.text, "BK");
        assert_eq!(w.via.len(), 1);
        let Item::Wire(w) = &items[4] else { panic!() };
        assert!(w.pair.is_none());
        let Item::Bus(b) = &items[5] else { panic!() };
        assert_eq!((b.name.node.as_str(), b.members.len()), ("L1", 3));
        let Item::Legend(l) = &items[6] else { panic!() };
        assert_eq!(l.entries.len(), 3);
        assert_eq!(l.entries[0].1.as_ref().unwrap().node, "Live");
        assert!(l.entries[1].1.is_none());
        assert_eq!(l.at.unwrap().x, 40.0);
        let Item::Legend(l) = &items[7] else { panic!() };
        assert!(l.entries.is_empty());
    }

    #[test]
    fn reports_located_syntax_error() {
        let src = "wire X1.A1 -> X2.3\n";
        let (_, diags) = parse(FileId(0), src);
        assert_eq!(diags.len(), 1);
        let d = &diags[0];
        assert_eq!(d.code, "E0001");
        let span = d.primary_span().unwrap();
        assert_eq!(span.start, 11, "error should point at `->`");
        assert!(
            d.labels[0].message.contains("--"),
            "{:?}",
            d.labels[0].message
        );
    }
}
