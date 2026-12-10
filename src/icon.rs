//! The application icon: a page with a folded corner and a few lines of text
//! on a rounded blue square.
//!
//! The icon is described once, as a list of simple shapes on a 256 x 256
//! canvas. [`svg`] writes it as SVG (the scalable icon installed for the
//! desktop) and [`rgba`] rasterizes it with tiny-skia (the window icon, and
//! the PNG installed next to the SVG). A test checks that the files in
//! `assets/linux/` match this code; regenerate them with
//! `MAHKU_WRITE_ICONS=1 cargo test icon`.

use std::fmt::Write as _;

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

/// The side of the square canvas the shapes are drawn on.
pub const CANVAS: f32 = 256.0;

/// The size of the window icon in pixels.
pub const WINDOW_ICON_SIZE: u32 = 64;

/// The size of the PNG icon installed for the desktop, in pixels.
pub const PNG_SIZE: u32 = 256;

const BLUE: [u8; 3] = [0x1e, 0x5b, 0x82];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];
const FOLD: [u8; 3] = [0xa9, 0xc7, 0xdd];
const ORANGE: [u8; 3] = [0xf2, 0x9a, 0x38];
const LINE: [u8; 3] = [0x5d, 0x87, 0xa8];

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
        color: [u8; 3],
    },
    /// A closed polygon.
    Polygon {
        points: &'static [(f32, f32)],
        color: [u8; 3],
    },
}

const fn line(y: f32, width: f32, color: [u8; 3], height: f32) -> Shape {
    Shape::RoundedRect {
        x: 88.0,
        y,
        width,
        height,
        r: height / 2.0,
        color,
    }
}

/// The icon, back to front.
const SHAPES: [Shape; 8] = [
    Shape::RoundedRect {
        x: 16.0,
        y: 16.0,
        width: 224.0,
        height: 224.0,
        r: 52.0,
        color: BLUE,
    },
    // The page, its top-right corner cut off for the fold.
    Shape::Polygon {
        points: &[
            (68.0, 40.0),
            (152.0, 40.0),
            (192.0, 80.0),
            (192.0, 216.0),
            (68.0, 216.0),
        ],
        color: WHITE,
    },
    Shape::Polygon {
        points: &[(152.0, 40.0), (152.0, 80.0), (192.0, 80.0)],
        color: FOLD,
    },
    // A heading and four lines of text.
    line(100.0, 56.0, ORANGE, 14.0),
    line(128.0, 84.0, LINE, 10.0),
    line(148.0, 84.0, LINE, 10.0),
    line(168.0, 62.0, LINE, 10.0),
    line(188.0, 74.0, LINE, 10.0),
];

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The icon as an SVG document.
#[must_use]
pub fn svg() -> String {
    let mut out = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"256\" height=\"256\" \
         viewBox=\"0 0 256 256\">\n",
    );
    for shape in SHAPES {
        // Writing to a String cannot fail.
        let _ = match shape {
            Shape::RoundedRect {
                x,
                y,
                width,
                height,
                r,
                color,
            } => writeln!(
                out,
                "  <rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" rx=\"{r}\" \
                 fill=\"{}\"/>",
                hex(color)
            ),
            Shape::Polygon { points, color } => {
                let points: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
                writeln!(
                    out,
                    "  <polygon points=\"{}\" fill=\"{}\"/>",
                    points.join(" "),
                    hex(color)
                )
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

/// The icon rasterized at `size` x `size` pixels, as straight (not
/// premultiplied) RGBA bytes, row by row. `None` for a zero size.
#[must_use]
pub fn rgba(size: u32) -> Option<Vec<u8>> {
    let mut pixmap = Pixmap::new(size, size)?;
    #[allow(clippy::cast_precision_loss, reason = "icon sizes are small")]
    let scale = size as f32 / CANVAS;
    let transform = Transform::from_scale(scale, scale);
    for shape in SHAPES {
        let mut path = PathBuilder::new();
        let color = match shape {
            Shape::RoundedRect {
                x,
                y,
                width,
                height,
                r,
                color,
            } => {
                push_rounded_rect(&mut path, x, y, width, height, r);
                color
            }
            Shape::Polygon { points, color } => {
                let (first, rest) = points.split_first()?;
                path.move_to(first.0, first.1);
                for &(x, y) in rest {
                    path.line_to(x, y);
                }
                path.close();
                color
            }
        };
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(color[0], color[1], color[2], 255));
        paint.anti_alias = true;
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

    #[test]
    fn the_icon_has_a_transparent_margin_and_a_white_page() {
        let size = 128;
        let pixels = rgba(size).unwrap();
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert_eq!(pixel(&pixels, size, 0, 0)[3], 0, "corners are transparent");
        assert_eq!(pixel(&pixels, size, 10, 64), [0x1e, 0x5b, 0x82, 255]);
        assert_eq!(pixel(&pixels, size, 40, 100), [255, 255, 255, 255]);
        assert_eq!(pixel(&pixels, size, 50, 53), [0xf2, 0x9a, 0x38, 255]);
        assert_eq!(rgba(0), None);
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
        assert_eq!(svg.matches("<rect ").count(), 6);
        assert_eq!(svg.matches("<polygon ").count(), 2);
        assert!(svg.contains(
            "<rect x=\"16\" y=\"16\" width=\"224\" height=\"224\" rx=\"52\" fill=\"#1e5b82\"/>"
        ));
        assert!(svg.contains("<polygon points=\"152,40 152,80 192,80\" fill=\"#a9c7dd\"/>"));
        assert!(svg.ends_with("</svg>\n"));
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
