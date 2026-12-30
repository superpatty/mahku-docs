//! The application icon: a white page with a folded corner on a rounded
//! blue-violet square, with a bold geometric M (for Mahku) and two lines of
//! text on the page.
//!
//! The icon is described once, as a list of simple filled shapes on a
//! 256 x 256 canvas. [`svg`] writes it as SVG (the scalable icon installed
//! for the desktop) and [`rgba`] rasterizes it with tiny-skia (the window
//! icon, and the PNG installed next to the SVG). A test checks that the files
//! in `assets/linux/` match this code; regenerate them with
//! `MAHKU_WRITE_ICONS=1 cargo test icon`.
//!
//! The sidebar's mark for files the application cannot open is drawn the
//! same way ([`unsupported_file`]): a grey page with a white cross on it.

use std::fmt::Write as _;
use std::sync::LazyLock;

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Transform,
};

/// The side of the square canvas the shapes are drawn on.
pub const CANVAS: f32 = 256.0;

/// The size of the window icon in pixels.
pub const WINDOW_ICON_SIZE: u32 = 64;

/// The size of the PNG icon installed for the desktop, in pixels.
pub const PNG_SIZE: u32 = 256;

/// iced's primary color (the toolbar buttons), used for the M.
const ACCENT: [u8; 3] = [0x58, 0x65, 0xf2];
/// The background runs from a lighter to a deeper shade of the accent.
const ACCENT_LIGHT: [u8; 3] = [0x6c, 0x78, 0xf7];
const ACCENT_DEEP: [u8; 3] = [0x46, 0x52, 0xde];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];
/// The back of the folded corner.
const FOLD: [u8; 3] = [0xc5, 0xca, 0xfc];
/// The lines of text.
const LINE: [u8; 3] = [0xb3, 0xb9, 0xf9];
/// The page's shadow, drawn translucent.
const SHADOW: [u8; 3] = [0x1a, 0x1f, 0x6e];

/// How a shape is filled.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fill {
    /// One opaque color.
    Solid([u8; 3]),
    /// One color at `opacity` (0 to 1) over the shapes below.
    Translucent([u8; 3], f32),
    /// A vertical gradient from `top` at canvas height `y1` to `bottom` at
    /// `y2`, padded beyond them.
    Vertical {
        y1: f32,
        top: [u8; 3],
        y2: f32,
        bottom: [u8; 3],
    },
}

/// One filled shape of the icon, in canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// A rectangle with rounded corners of radius `r`.
    RoundedRect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        r: f32,
        fill: Fill,
    },
    /// A closed polygon.
    Polygon {
        points: &'static [(f32, f32)],
        fill: Fill,
    },
}

/// A line of text: a fully rounded bar.
const fn line(y: f32, width: f32) -> Shape {
    Shape::RoundedRect {
        x: 78.0,
        y,
        width,
        height: 12.0,
        r: 6.0,
        fill: Fill::Solid(LINE),
    }
}

/// The page, its top-right corner cut off for the fold.
const PAGE: [(f32, f32); 5] = [
    (58.0, 34.0),
    (152.0, 34.0),
    (198.0, 80.0),
    (198.0, 224.0),
    (58.0, 224.0),
];

/// [`PAGE`] moved down by 5, for its shadow.
const PAGE_SHADOW: [(f32, f32); 5] = [
    (58.0, 39.0),
    (152.0, 39.0),
    (198.0, 85.0),
    (198.0, 229.0),
    (58.0, 229.0),
];

/// The M, as one polygon. Its box is x 78 to 178, y 88 to 164. The stems
/// are 24 wide with flat tops 28 wide; the diagonals have a slope of 1.5 and
/// are 24 thick measured square to the stroke (39 / 26 down, 43 / sqrt(3.25)
/// across), so every stroke has the same weight. The V is cut deep: its
/// point reaches the baseline, which keeps the letter open and bold when the
/// icon is small.
const M: [(f32, f32); 12] = [
    (78.0, 164.0),
    (78.0, 88.0),
    (106.0, 88.0),
    (128.0, 121.0),
    (150.0, 88.0),
    (178.0, 88.0),
    (178.0, 164.0),
    (154.0, 164.0),
    (154.0, 125.0),
    (128.0, 164.0),
    (102.0, 125.0),
    (102.0, 164.0),
];

/// The icon, back to front.
const SHAPES: [Shape; 7] = [
    Shape::RoundedRect {
        x: 16.0,
        y: 16.0,
        width: 224.0,
        height: 224.0,
        r: 52.0,
        fill: Fill::Vertical {
            y1: 16.0,
            top: ACCENT_LIGHT,
            y2: 240.0,
            bottom: ACCENT_DEEP,
        },
    },
    Shape::Polygon {
        points: &PAGE_SHADOW,
        fill: Fill::Translucent(SHADOW, 0.25),
    },
    Shape::Polygon {
        points: &PAGE,
        fill: Fill::Solid(WHITE),
    },
    Shape::Polygon {
        points: &[(152.0, 34.0), (152.0, 80.0), (198.0, 80.0)],
        fill: Fill::Solid(FOLD),
    },
    Shape::Polygon {
        points: &M,
        fill: Fill::Solid(ACCENT),
    },
    line(182.0, 100.0),
    line(202.0, 62.0),
];

/// The size the [`unsupported_file`] mark is rasterized at, in pixels: twice
/// the size the sidebar shows it at, so it stays sharp on dense displays.
pub const UNSUPPORTED_SIZE: u32 = 28;

/// The page of the unsupported-file mark: a mid grey that shows on light and
/// dark sidebars alike, and on the highlighted row.
const MARK_PAGE: [u8; 3] = [0x8a, 0x90, 0x9c];
/// The back of its folded corner.
const MARK_FOLD: [u8; 3] = [0xc3, 0xc7, 0xcf];

/// The mark for a file the application cannot open, back to front: a page
/// with a folded corner, and a cross made of two bars of the same width
/// (18 canvas units to either side of their center lines, along the axes).
const UNSUPPORTED_SHAPES: [Shape; 4] = [
    Shape::Polygon {
        points: &[
            (48.0, 16.0),
            (160.0, 16.0),
            (208.0, 64.0),
            (208.0, 240.0),
            (48.0, 240.0),
        ],
        fill: Fill::Solid(MARK_PAGE),
    },
    Shape::Polygon {
        points: &[(160.0, 16.0), (160.0, 64.0), (208.0, 64.0)],
        fill: Fill::Solid(MARK_FOLD),
    },
    Shape::Polygon {
        points: &[
            (101.0, 105.0),
            (173.0, 177.0),
            (155.0, 195.0),
            (83.0, 123.0),
        ],
        fill: Fill::Solid(WHITE),
    },
    Shape::Polygon {
        points: &[
            (155.0, 105.0),
            (173.0, 123.0),
            (101.0, 195.0),
            (83.0, 177.0),
        ],
        fill: Fill::Solid(WHITE),
    },
];

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The SVG fill attributes for `fill`. A gradient is written to `out` first,
/// under an id made from `index`.
fn svg_fill(out: &mut String, index: usize, fill: Fill) -> String {
    match fill {
        Fill::Solid(color) => format!("fill=\"{}\"", hex(color)),
        Fill::Translucent(color, opacity) => {
            format!("fill=\"{}\" fill-opacity=\"{opacity}\"", hex(color))
        }
        Fill::Vertical {
            y1,
            top,
            y2,
            bottom,
        } => {
            // Writing to a String cannot fail.
            let _ = writeln!(
                out,
                "  <defs><linearGradient id=\"fill{index}\" gradientUnits=\"userSpaceOnUse\" \
                 x1=\"0\" y1=\"{y1}\" x2=\"0\" y2=\"{y2}\"><stop offset=\"0\" stop-color=\"{}\"/>\
                 <stop offset=\"1\" stop-color=\"{}\"/></linearGradient></defs>",
                hex(top),
                hex(bottom)
            );
            format!("fill=\"url(#fill{index})\"")
        }
    }
}

/// The icon as an SVG document.
#[must_use]
pub fn svg() -> String {
    let mut out = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"256\" height=\"256\" \
         viewBox=\"0 0 256 256\">\n",
    );
    for (index, shape) in SHAPES.into_iter().enumerate() {
        // Writing to a String cannot fail.
        let _ = match shape {
            Shape::RoundedRect {
                x,
                y,
                width,
                height,
                r,
                fill,
            } => {
                let fill = svg_fill(&mut out, index, fill);
                writeln!(
                    out,
                    "  <rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" rx=\"{r}\" \
                     {fill}/>"
                )
            }
            Shape::Polygon { points, fill } => {
                let fill = svg_fill(&mut out, index, fill);
                let points: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
                writeln!(out, "  <polygon points=\"{}\" {fill}/>", points.join(" "))
            }
        };
    }
    out.push_str("</svg>\n");
    out
}

/// Appends a rounded rectangle to `path`, its corners drawn as cubic
/// approximations of quarter circles.
fn push_rounded_rect(path: &mut PathBuilder, x: f32, y: f32, width: f32, height: f32, r: f32) {
    // Distance of the control points from the corner's ends, for a circle.
    const KAPPA: f32 = 0.552_284_8;
    let k = r * KAPPA;
    let (right, bottom) = (x + width, y + height);
    path.move_to(x + r, y);
    path.line_to(right - r, y);
    path.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    path.line_to(right, bottom - r);
    path.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    path.line_to(x + r, bottom);
    path.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    path.close();
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgba8(r, g, b, 255)
}

/// The tiny-skia shader for `fill`, in canvas coordinates. `None` if
/// tiny-skia rejects the gradient.
fn shader(fill: Fill) -> Option<Shader<'static>> {
    match fill {
        Fill::Solid(rgb) => Some(Shader::SolidColor(color(rgb))),
        Fill::Translucent(rgb, opacity) => {
            let mut color = color(rgb);
            color.apply_opacity(opacity);
            Some(Shader::SolidColor(color))
        }
        Fill::Vertical {
            y1,
            top,
            y2,
            bottom,
        } => LinearGradient::new(
            Point::from_xy(0.0, y1),
            Point::from_xy(0.0, y2),
            vec![
                GradientStop::new(0.0, color(top)),
                GradientStop::new(1.0, color(bottom)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ),
    }
}

/// The icon rasterized at `size` x `size` pixels, as straight (not
/// premultiplied) RGBA bytes, row by row. `None` for a zero size.
#[must_use]
pub fn rgba(size: u32) -> Option<Vec<u8>> {
    rasterize(&SHAPES, size)
}

/// The mark for a file the application cannot open, rasterized like
/// [`rgba`].
#[must_use]
pub fn unsupported_rgba(size: u32) -> Option<Vec<u8>> {
    rasterize(&UNSUPPORTED_SHAPES, size)
}

/// The mark the sidebar shows next to a file the application cannot open,
/// as an image [`UNSUPPORTED_SIZE`] pixels wide and high. `None` if it
/// cannot be built. Drawn once: every call returns the same image, so the
/// renderer keeps one copy of it however many rows show it.
#[must_use]
pub fn unsupported_file() -> Option<iced::widget::image::Handle> {
    static MARK: LazyLock<Option<iced::widget::image::Handle>> = LazyLock::new(|| {
        let pixels = unsupported_rgba(UNSUPPORTED_SIZE)?;
        Some(iced::widget::image::Handle::from_rgba(
            UNSUPPORTED_SIZE,
            UNSUPPORTED_SIZE,
            pixels,
        ))
    });
    MARK.clone()
}

/// `shapes`, drawn back to front on the [`CANVAS`], rasterized at `size` x
/// `size` pixels as straight RGBA bytes. `None` for a zero size.
fn rasterize(shapes: &[Shape], size: u32) -> Option<Vec<u8>> {
    let mut pixmap = Pixmap::new(size, size)?;
    #[allow(clippy::cast_precision_loss, reason = "icon sizes are small")]
    let scale = size as f32 / CANVAS;
    // tiny-skia applies the transform to the shader as well as the path.
    let transform = Transform::from_scale(scale, scale);
    for &shape in shapes {
        let mut path = PathBuilder::new();
        let fill = match shape {
            Shape::RoundedRect {
                x,
                y,
                width,
                height,
                r,
                fill,
            } => {
                push_rounded_rect(&mut path, x, y, width, height, r);
                fill
            }
            Shape::Polygon { points, fill } => {
                let (first, rest) = points.split_first()?;
                path.move_to(first.0, first.1);
                for &(x, y) in rest {
                    path.line_to(x, y);
                }
                path.close();
                fill
            }
        };
        let paint = Paint {
            shader: shader(fill)?,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(&path.finish()?, &paint, FillRule::Winding, transform, None);
    }
    Some(
        pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

/// The window icon, or `None` if it cannot be built.
#[must_use]
pub fn window_icon() -> Option<iced::window::Icon> {
    let pixels = rgba(WINDOW_ICON_SIZE)?;
    iced::window::icon::from_rgba(pixels, WINDOW_ICON_SIZE, WINDOW_ICON_SIZE).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn asset(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/linux")
            .join(name)
    }

    fn pixel(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * size + x) * 4) as usize;
        pixels[at..at + 4].try_into().unwrap()
    }

    /// Asserts that `actual` is within 2 of `expected` in every channel.
    fn assert_near(actual: [u8; 4], expected: [u8; 4], what: &str) {
        let off = actual
            .iter()
            .zip(expected)
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        assert!(off <= 2, "{what}: {actual:?} is not {expected:?}");
    }

    #[test]
    fn the_icon_has_a_transparent_margin_a_page_and_an_m() {
        let size = 128;
        let pixels = rgba(size).unwrap();
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert_eq!(pixel(&pixels, size, 0, 0)[3], 0, "corners are transparent");
        // Pixel (x, y) covers canvas (2x..2x+2, 2y..2y+2).
        let accent = [0x58, 0x65, 0xf2, 255];
        let white = [255, 255, 255, 255];
        for (x, y, expected, what) in [
            (35, 30, white, "page"),
            (45, 64, accent, "M stem"),
            (64, 78, accent, "V point"),
            (64, 52, white, "above the V"),
            (90, 35, [0xc5, 0xca, 0xfc, 255], "fold"),
            (60, 94, [0xb3, 0xb9, 0xf9, 255], "text"),
        ] {
            assert_eq!(pixel(&pixels, size, x, y), expected, "{what}");
        }
        assert_eq!(rgba(0), None);
        // The text lines, built at run time too.
        assert_eq!(SHAPES[5..], [line(182.0, 100.0), line(202.0, 62.0)]);
    }

    #[test]
    fn the_background_is_a_vertical_gradient_and_the_page_casts_a_shadow() {
        let size = 256;
        let pixels = rgba(size).unwrap();
        // Pads beyond the gradient's ends, which are the square's edges;
        // halfway down, beside the page, it is between the two.
        for (x, y, expected, what) in [
            (128, 17, [0x6c, 0x78, 0xf7, 255], "top"),
            (128, 238, [0x46, 0x52, 0xde, 255], "bottom"),
            (30, 128, [0x59, 0x65, 0xeb, 255], "middle"),
        ] {
            assert_near(pixel(&pixels, size, x, y), expected, what);
        }
        // A quarter of SHADOW over the gradient just below the page.
        let below = pixel(&pixels, size, 128, 226);
        let beside = pixel(&pixels, size, 40, 226);
        for channel in 0..3 {
            let mixed =
                (f32::from(beside[channel]) * 0.75 + f32::from(SHADOW[channel]) * 0.25).round();
            assert!(
                (f32::from(below[channel]) - mixed).abs() <= 2.0,
                "shadow {below:?} beside {beside:?}"
            );
        }
        assert_eq!(below[3], 255);
    }

    #[test]
    fn the_window_icon_is_built() {
        let icon = window_icon().expect("window icon");
        let (pixels, size) = icon.into_raw();
        assert_eq!(
            (size.width, size.height),
            (WINDOW_ICON_SIZE, WINDOW_ICON_SIZE)
        );
        assert_eq!(pixels, rgba(WINDOW_ICON_SIZE).unwrap());
    }

    #[test]
    fn the_svg_describes_every_shape() {
        let svg = svg();
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert_eq!(svg.matches("<rect ").count(), 3);
        assert_eq!(svg.matches("<polygon ").count(), 4);
        assert!(svg.contains(
            "<defs><linearGradient id=\"fill0\" gradientUnits=\"userSpaceOnUse\" x1=\"0\" \
             y1=\"16\" x2=\"0\" y2=\"240\"><stop offset=\"0\" stop-color=\"#6c78f7\"/><stop \
             offset=\"1\" stop-color=\"#4652de\"/></linearGradient></defs>"
        ));
        assert!(svg.contains(
            "<rect x=\"16\" y=\"16\" width=\"224\" height=\"224\" rx=\"52\" \
             fill=\"url(#fill0)\"/>"
        ));
        assert!(svg.contains("fill=\"#1a1f6e\" fill-opacity=\"0.25\"/>"));
        assert!(svg.contains("<polygon points=\"152,34 152,80 198,80\" fill=\"#c5cafc\"/>"));
        assert!(svg.contains("128,164 102,125 102,164\" fill=\"#5865f2\"/>"));
        // Self-contained: no links, fonts, text or images.
        for absent in ["href", "<text", "<image", "font", "<style"] {
            assert!(!svg.contains(absent), "the SVG has {absent}");
        }
        assert!(svg.ends_with("</svg>\n"));
    }

    #[test]
    fn the_m_strokes_have_one_weight() {
        // Stem width, and the diagonals' thickness square to the stroke.
        let stem = M[11].0 - M[0].0;
        let thickness = |upper: (f32, f32), lower: (f32, f32), slope: f32| {
            let offset = (lower.1 - slope * lower.0) - (upper.1 - slope * upper.0);
            offset / slope.hypot(1.0)
        };
        let slope = (M[3].1 - M[2].1) / (M[3].0 - M[2].0);
        assert!((thickness(M[2], M[10], slope) - stem).abs() < 0.5);
        assert!((thickness(M[4], M[8], -slope) - stem).abs() < 0.5);
        // The V's edges are parallel, and the M is symmetric.
        assert!(((M[9].1 - M[10].1) / (M[9].0 - M[10].0) - slope).abs() < 1e-6);
        for (left, right) in [(0, 6), (1, 5), (2, 4), (10, 8), (11, 7)] {
            assert_eq!(M[left].1, M[right].1);
            assert_eq!(M[left].0 + M[right].0, 256.0);
        }
    }

    #[test]
    fn the_unsupported_mark_is_a_grey_page_with_a_white_cross() {
        let size = 128;
        let pixels = unsupported_rgba(size).unwrap();
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        // Pixel (x, y) covers canvas (2x..2x+2, 2y..2y+2).
        let page = [0x8a, 0x90, 0x9c, 255];
        let white = [255, 255, 255, 255];
        for (x, y, expected, what) in [
            (0, 0, [0, 0, 0, 0], "outside the page"),
            (100, 12, [0, 0, 0, 0], "the cut corner"),
            (64, 20, page, "page"),
            (30, 110, page, "page, beside the cross"),
            (86, 26, [0xc3, 0xc7, 0xcf, 255], "fold"),
            (64, 75, white, "where the bars cross"),
            (48, 59, white, "one bar"),
            (80, 59, white, "the other bar"),
            (64, 55, page, "between the bars"),
        ] {
            assert_eq!(pixel(&pixels, size, x, y), expected, "{what}");
        }
        assert_eq!(unsupported_rgba(0), None);
        // Not the application icon.
        assert_ne!(pixels, rgba(size).unwrap());
    }

    #[test]
    fn the_unsupported_mark_is_built_once() {
        use iced::widget::image::Handle;

        let mark = unsupported_file().expect("the mark");
        assert_eq!(mark, unsupported_file().unwrap(), "the same image");
        let expected = unsupported_rgba(UNSUPPORTED_SIZE).unwrap();
        assert!(matches!(
            &mark,
            Handle::Rgba { width, height, pixels, .. }
                if (*width, *height) == (UNSUPPORTED_SIZE, UNSUPPORTED_SIZE)
                    && pixels.as_ref() == expected.as_slice()
        ));
    }

    /// The installed icon files match this code. `MAHKU_WRITE_ICONS=1`
    /// writes them first.
    #[test]
    fn icon_assets_are_up_to_date() {
        let png_path = asset("mahku-docs.png");
        if std::env::var_os("MAHKU_WRITE_ICONS").is_some() {
            std::fs::write(asset("mahku-docs.svg"), svg()).unwrap();
            let file = std::fs::File::create(&png_path).unwrap();
            let mut encoder = png::Encoder::new(file, PNG_SIZE, PNG_SIZE);
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&rgba(PNG_SIZE).unwrap()).unwrap();
            writer.finish().unwrap();
        }

        assert_eq!(
            std::fs::read_to_string(asset("mahku-docs.svg")).unwrap(),
            svg(),
            "assets/linux/mahku-docs.svg is stale: run MAHKU_WRITE_ICONS=1 cargo test icon"
        );

        let file = std::fs::File::open(&png_path).unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (PNG_SIZE, PNG_SIZE));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        // Small differences are allowed: rasterizers may round differently
        // on other CPUs.
        let expected = rgba(PNG_SIZE).unwrap();
        let worst = pixels[..info.buffer_size()]
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            worst <= 8,
            "assets/linux/mahku-docs.png is stale (off by {worst}): run MAHKU_WRITE_ICONS=1 cargo test icon"
        );
    }
}
