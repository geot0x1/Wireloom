use resvg::{tiny_skia, usvg};
use wl_render::{Backend, HtmlBackend, RenderInput};

#[derive(Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
pub enum Format {
    Html,
    Svg,
    Png,
    Pdf,
}
impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Svg => "svg",
            Self::Png => "png",
            Self::Pdf => "pdf",
        }
    }
}
#[derive(clap::Args)]
pub struct Output {
    #[arg(long, value_enum, value_delimiter = ',', default_value = "html")]
    pub format: Vec<Format>,
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=32768))]
    pub png_width: Option<u32>,
    #[arg(long, value_enum)]
    pub pdf_size: Option<Paper>,
}
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Paper {
    A3,
    A4,
}

fn standalone(input: &RenderInput<'_>) -> String {
    let mut svg = String::new();
    wl_render::svg::write_svg(&mut svg, input.diagram, input.layout);
    let css = include_str!("../../wl-render/viewer/viewer.css");
    let css = css.split("@media print").next().unwrap_or_default();
    let mut styles = css[css.find("/* sheet */").unwrap_or(0)..].to_string();
    for (selector, enabled) in [
        (".style-blueprint {", svg.contains("style-blueprint")),
        (
            ".style-blueprint, .style-dark",
            svg.contains("style-dark") || svg.contains("style-blueprint"),
        ),
        (":root", true),
    ] {
        if !enabled {
            continue;
        }
        let Some((_, tail)) = css.split_once(selector) else {
            continue;
        };
        for declaration in tail
            .trim_start()
            .trim_start_matches('{')
            .split('}')
            .next()
            .unwrap_or_default()
            .split(';')
        {
            if let Some((name, val)) = declaration.trim().split_once(':') {
                if name.starts_with("--") {
                    styles = styles.replace(&format!("var({name})"), val.trim())
                }
            }
        }
    }
    svg.replacen(
        '>',
        &format!("><style><![CDATA[svg {{font-family: Arial, sans-serif}}\n{styles}]]></style>"),
        1,
    )
}

pub fn render(input: &RenderInput<'_>, output: &Output) -> Result<Vec<Vec<u8>>, String> {
    let mut files = Vec::new();
    let mut svg = String::new();
    let mut options = None;
    for format in &output.format {
        if *format == Format::Html {
            let mut buf = Vec::new();
            HtmlBackend
                .render(input, &mut buf)
                .map_err(|e| e.to_string())?;
            files.push(buf);
            continue;
        }
        if svg.is_empty() {
            svg = standalone(input)
        }
        if *format == Format::Svg {
            files.push(svg.as_bytes().to_vec());
            continue;
        }
        let options = options.get_or_insert_with(font_options);
        let bytes = if *format == Format::Pdf {
            pdf(input, &svg, options, output.pdf_size)?
        } else {
            let tree =
                usvg::Tree::from_str(&svg, options).map_err(|e| format!("SVG conversion: {e}"))?;
            png(&tree, output.png_width)?
        };
        files.push(bytes);
    }
    Ok(files)
}

fn font_options() -> usvg::Options<'static> {
    let mut options = usvg::Options {
        font_family: "Arial".into(),
        ..Default::default()
    };
    options.fontdb_mut().load_system_fonts();
    if !options
        .fontdb_mut()
        .faces()
        .any(|f| f.families.iter().any(|(name, _)| name == "Arial"))
    {
        options.font_family = "DejaVu Sans".into();
        options.fontdb_mut().set_sans_serif_family("DejaVu Sans");
    }
    options
}

fn pdf(
    input: &RenderInput<'_>,
    svg: &str,
    options: &usvg::Options<'_>,
    paper: Option<Paper>,
) -> Result<Vec<u8>, String> {
    let mut page = svg2pdf::PageOptions::default();
    let sized;
    let source = if let Some(paper) = paper {
        let bounds = wl_render::svg::drawing_bounds(input.diagram, input.layout);
        let (long, short) = match paper {
            Paper::A3 => (420, 297),
            Paper::A4 => (297, 210),
        };
        let (width, height) = if bounds.w >= bounds.h {
            (long, short)
        } else {
            (short, long)
        };
        page.dpi = 25.4 * 10.;
        sized = svg.replacen(
            "<svg ",
            &format!(r#"<svg width="{}" height="{}" "#, width * 10, height * 10),
            1,
        );
        &sized
    } else {
        svg
    };

    let tree = usvg::Tree::from_str(source, options).map_err(|e| format!("SVG conversion: {e}"))?;
    svg2pdf::to_pdf(&tree, Default::default(), page).map_err(|e| e.to_string())
}

fn png(tree: &usvg::Tree, width: Option<u32>) -> Result<Vec<u8>, String> {
    let size = tree.size();
    let w = width.unwrap_or_else(|| size.width().ceil() as u32);
    let scale = w as f32 / size.width();
    let h = (scale * size.height()).ceil() as u32;
    if u64::from(w) * u64::from(h) > 64_000_000 {
        return Err("PNG exceeds 64 megapixels, reduce --png-width".into());
    }
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("invalid PNG size")?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    pixmap.encode_png().map_err(|e| e.to_string())
}
