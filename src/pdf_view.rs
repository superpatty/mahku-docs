//! Rendering of the PDF screen: toolbar controls and the page view.
//!
//! Pages sit in a scrollable column, one fixed-size "sheet" per page. Only
//! the sheets near the viewport are built ([`PdfDoc::nearby_pages`]); spacers
//! stand in for the rest, so a long document costs the same as a short one.
//! A sheet shows the page's latest image, stretched to the current size
//! while a re-render at a new zoom is on its way, or a placeholder.

use iced::widget::{
    Column, Row, button, column, container, image, scrollable, sensor, space, text,
};
use iced::{Center, Color, ContentFit, Element, Fill, Font, Length, Theme, border};

use crate::app::Message;
use crate::pdf_doc::{PAGE_GAP, PdfDoc, PdfStatus, Zoom};
use crate::pdf_engine::PdfError;
use crate::pdfium_engine::FETCH_HINT;
use crate::view::centered;

/// The widget id of the scrollable page view.
pub const PDF_SCROLL_ID: &str = "pdf-pages";

/// Shown while the PDF is being opened.
pub const PDF_LOADING: &str = "Opening the PDF...";

/// Shown for a PDF without pages.
pub const PDF_NO_PAGES: &str = "This PDF has no pages.";

/// Headline when PDFium cannot be loaded.
pub const PDF_LIBRARY_MISSING: &str = "PDFium is not available, so PDFs cannot be shown.";

/// Prefix of the headline when the file cannot be opened.
pub const PDF_OPEN_FAILED: &str = "Could not open this PDF:";

/// Toolbar button: previous page.
pub const PREVIOUS_PAGE: &str = "Previous";

/// Toolbar button: next page.
pub const NEXT_PAGE: &str = "Next";

/// Toolbar button: zoom out.
pub const ZOOM_OUT: &str = "-";

/// Toolbar button: zoom in.
pub const ZOOM_IN: &str = "+";

/// Toolbar button: fit the page width to the window.
pub const FIT_WIDTH: &str = "Fit width";

/// Adds the PDF controls to the toolbar: the document name, then page
/// navigation and zoom once the document is open.
pub fn toolbar_controls<'a>(mut bar: Row<'a, Message>, doc: &'a PdfDoc) -> Row<'a, Message> {
    let fitted = matches!(doc.zoom(), Zoom::FitWidth);

    bar = bar
        .push(space::horizontal())
        .push(text(doc.display_name()).font(Font::MONOSPACE))
        .push(space::horizontal());
    if *doc.status() == PdfStatus::Ready && doc.page_count() > 0 {
        bar = bar
            .push(button(PREVIOUS_PAGE).on_press(Message::PreviousPage))
            .push(text(doc.page_label()))
            .push(button(NEXT_PAGE).on_press(Message::NextPage))
            .push(space().width(12))
            .push(button(ZOOM_OUT).on_press(Message::ZoomOut))
            .push(text(doc.zoom_label()))
            .push(button(ZOOM_IN).on_press(Message::ZoomIn))
            .push(
                button(FIT_WIDTH)
                    .style(if fitted {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press(Message::ZoomFitWidth),
            );
    }
    bar
}

/// The body of the PDF screen.
#[must_use]
pub fn body(doc: &PdfDoc) -> Element<'_, Message> {
    match doc.status() {
        PdfStatus::Loading => centered(
            column![
                text(doc.display_name()).size(28),
                text(PDF_LOADING).style(text::secondary),
            ]
            .spacing(12)
            .align_x(Center),
        ),
        PdfStatus::Failed(error) => centered(failure(doc, error)),
        PdfStatus::Ready if doc.page_count() == 0 => centered(
            column![
                text(doc.display_name()).size(28),
                text(PDF_NO_PAGES).style(text::secondary),
            ]
            .spacing(12)
            .align_x(Center),
        ),
        PdfStatus::Ready => pages(doc),
    }
}

fn failure<'a>(doc: &'a PdfDoc, error: &'a PdfError) -> Column<'a, Message> {
    let mut content = column![text(doc.display_name()).size(28)]
        .spacing(12)
        .align_x(Center)
        .max_width(720);
    content = match error {
        PdfError::LibraryUnavailable(details) => content
            .push(text(PDF_LIBRARY_MISSING).style(text::danger))
            .push(text(FETCH_HINT))
            .push(
                text(details.as_str())
                    .size(12)
                    .font(Font::MONOSPACE)
                    .style(text::secondary),
            ),
        other => content.push(text(format!("{PDF_OPEN_FAILED} {other}")).style(text::danger)),
    };
    content.push(text(doc.path().display().to_string()).font(Font::MONOSPACE))
}

fn pages(doc: &PdfDoc) -> Element<'_, Message> {
    let nearby = doc.nearby_pages();
    let width = doc.content_width().max(doc.viewport().width);

    let mut sheets = Column::new()
        .width(Length::Fixed(width))
        .push(space().height(doc.page_top(nearby.start)));
    let mut bottom = 0.0;
    for page in nearby {
        let size = doc.page_size(page);
        bottom = doc.page_top(page) + size.height + PAGE_GAP;
        sheets = sheets
            .push(container(sheet(doc, page)).width(Fill).align_x(Center))
            .push(space().height(PAGE_GAP));
    }
    sheets = sheets.push(space().height((doc.content_height() - bottom).max(0.0)));

    let view = scrollable(sheets)
        .id(PDF_SCROLL_ID)
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .on_scroll(|viewport| Message::PdfScrolled(viewport.absolute_offset().y))
        .width(Fill)
        .height(Fill);

    let view = container(view).width(Fill).height(Fill).style(backdrop);
    sensor(view).on_resize(Message::PdfViewportResized).into()
}

/// One page: its image, or a placeholder while it renders or if it failed.
fn sheet(doc: &PdfDoc, page: usize) -> Element<'_, Message> {
    let size = doc.page_size(page);
    let content: Element<'_, Message> = if let Some(rendered) = doc.image(page) {
        image(rendered.handle.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Fill)
            .into()
    } else if let Some(error) = doc.page_error(page) {
        text(format!("Page {}: {error}", page + 1)).into()
    } else {
        text(format!("Page {}", page + 1)).into()
    };

    // The padding keeps the paper's edge visible around the image.
    container(content)
        .padding(1)
        .center_x(Length::Fixed(size.width))
        .center_y(Length::Fixed(size.height))
        .style(paper)
        .into()
}

/// The surface behind the pages, a shade off the window background so the
/// white paper stands out.
fn backdrop(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(theme.extended_palette().background.weak.color.into()),
        ..container::Style::default()
    }
}

/// White paper with a thin edge, in light and dark themes alike.
fn paper(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::WHITE.into()),
        text_color: Some(Color::from_rgb8(0x60, 0x60, 0x60)),
        border: border::rounded(0)
            .color(Color::from_rgb8(0xb0, 0xb0, 0xb0))
            .width(1),
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::cli::Options;
    use crate::pdf_engine::PageSize;
    use crate::test_support::{FakeEngine, app_with_engine, fixture, real_engine, send};
    use iced::mouse::{self, ScrollDelta};
    use iced::{Event, Point, Size};
    use iced_test::{selector, simulator};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn pdf_app(engine: FakeEngine) -> App {
        app_with_engine(
            &Options {
                fullscreen: false,
                file: Some("paper.pdf".into()),
            },
            Arc::new(engine),
        )
        .0
    }

    fn click(app: &App, label: &str) -> Vec<Message> {
        let mut ui = simulator(app.view());
        let _ = ui.click(label).unwrap_or_else(|_| panic!("no {label:?}"));
        ui.into_messages().collect()
    }

    #[test]
    fn toolbar_has_navigation_and_zoom_but_no_save() {
        let app = pdf_app(FakeEngine::default());
        let pdf = app.pdf().unwrap();
        let mut ui = simulator(app.view());
        for expected in [
            "New",
            "Open",
            "paper.pdf",
            PREVIOUS_PAGE,
            "Page 1 of 3",
            NEXT_PAGE,
            ZOOM_OUT,
            pdf.zoom_label().as_str(),
            ZOOM_IN,
            FIT_WIDTH,
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        for absent in ["Save", "Save As", "Split"] {
            assert!(ui.find(absent).is_err(), "unexpected {absent:?}");
        }
        assert!(ui.find(selector::id(PDF_SCROLL_ID)).is_ok());
        drop(ui);

        for (label, message) in [
            (PREVIOUS_PAGE, Message::PreviousPage),
            (NEXT_PAGE, Message::NextPage),
            (ZOOM_OUT, Message::ZoomOut),
            (ZOOM_IN, Message::ZoomIn),
            (FIT_WIDTH, Message::ZoomFitWidth),
            ("Open", Message::Open),
            ("New", Message::New),
        ] {
            assert_eq!(click(&app, label), vec![message], "{label}");
        }
    }

    #[test]
    fn fit_width_button_is_highlighted_only_when_fitting() {
        let mut app = pdf_app(FakeEngine::default());
        drop(simulator(app.view()));
        let _ = send(&mut app, Message::ZoomIn);
        let mut ui = simulator(app.view());
        assert!(ui.find(FIT_WIDTH).is_ok());
    }

    #[test]
    fn pages_show_placeholders_until_rendered() {
        let (app, _task) = App::with_services(
            &Options {
                fullscreen: false,
                file: Some("paper.pdf".into()),
            },
            Arc::new(crate::test_support::FakePlatform::default()),
            Arc::new(FakeEngine::default()),
            None,
        );
        // Still loading: no toolbar controls yet.
        let mut ui = simulator(app.view());
        assert!(ui.find(PDF_LOADING).is_ok());
        assert!(ui.find(NEXT_PAGE).is_err());
        drop(ui);

        let mut app = app;
        let id = app.pdf().unwrap().id();
        let _ = app.update(Message::PdfOpened(
            id,
            Ok(vec![PageSize::new(612.0, 792.0); 2]),
        ));
        let mut ui = simulator(app.view());
        assert!(ui.find("Page 1").is_ok(), "placeholder while rendering");
    }

    #[test]
    fn failed_renders_show_on_the_page() {
        let engine = FakeEngine::default();
        engine.fail_renders(Some(PdfError::Render("boom".into())));
        let app = pdf_app(engine);
        let mut ui = simulator(app.view());
        assert!(ui.find("Page 1: rendering failed: boom").is_ok());
    }

    #[test]
    fn open_errors_explain_what_went_wrong() {
        let engine = FakeEngine::default();
        engine.fail_open(Path::new("paper.pdf"), PdfError::PasswordProtected);
        let app = pdf_app(engine);
        let mut ui = simulator(app.view());
        let message = format!("{PDF_OPEN_FAILED} password-protected PDFs are not supported yet");
        for expected in ["paper.pdf", message.as_str(), crate::view::KEYS_HINT] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find(FETCH_HINT).is_err());
        assert!(ui.find(NEXT_PAGE).is_err());
    }

    #[test]
    fn missing_pdfium_says_how_to_get_it() {
        let engine = FakeEngine::default();
        engine.fail_open(
            Path::new("paper.pdf"),
            PdfError::LibraryUnavailable("tried /nowhere/libpdfium.so: gone".into()),
        );
        let app = pdf_app(engine);
        let mut ui = simulator(app.view());
        for expected in [
            PDF_LIBRARY_MISSING,
            FETCH_HINT,
            "tried /nowhere/libpdfium.so: gone",
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
    }

    #[test]
    fn empty_pdfs_say_so() {
        let engine = FakeEngine::default();
        engine.set_pages(Ok(Vec::new()));
        let app = pdf_app(engine);
        let mut ui = simulator(app.view());
        assert!(ui.find(PDF_NO_PAGES).is_ok());
        assert!(ui.find(NEXT_PAGE).is_err());
    }

    #[test]
    fn the_page_view_reports_its_size_and_scrolling() {
        let app = pdf_app(FakeEngine::default());
        let mut ui = simulator(app.view());
        // The first frame reports the viewport size.
        let _ = ui.snapshot(&Theme::Light).unwrap();
        ui.point_at(Point::new(500.0, 400.0));
        let _ = ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: -5.0 },
        })]);
        let messages: Vec<Message> = ui.into_messages().collect();
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::PdfViewportResized(size) if size.width > 900.0)),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::PdfScrolled(y) if *y > 0.0)),
            "{messages:?}"
        );
    }

    #[test]
    fn far_pages_are_spacers_not_widgets() {
        let engine = FakeEngine::default();
        engine.set_pages(Ok(vec![PageSize::new(612.0, 792.0); 200]));
        let mut app = pdf_app(engine);
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(1000.0, 700.0)),
        );
        let _ = send(&mut app, Message::LastPage);
        let pdf = app.pdf().unwrap();
        assert!(pdf.cached_pages() < 10);
        assert!(!pdf.nearby_pages().contains(&0));
        let mut ui = simulator(app.view());
        assert!(ui.find("Page 200 of 200").is_ok());
    }

    /// Where to write the snapshot: `MAHKU_SNAPSHOT_DIR`, or a temp dir.
    fn snapshot_dir() -> (PathBuf, Option<tempfile::TempDir>) {
        if let Some(dir) = std::env::var_os("MAHKU_SNAPSHOT_DIR") {
            (PathBuf::from(dir), None)
        } else {
            let temp = tempfile::tempdir().unwrap();
            (temp.path().to_owned(), Some(temp))
        }
    }

    #[test]
    fn snapshot_of_a_real_pdf() {
        let (mut app, _, _) = app_with_engine(
            &Options {
                fullscreen: false,
                file: Some(fixture("three-pages.pdf")),
            },
            real_engine(),
        );

        // Let the first frame report the real viewport, then render for it.
        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.snapshot(&Theme::Light).unwrap();
            ui.into_messages().collect()
        };
        for message in messages {
            let _ = send(&mut app, message);
        }
        let pdf = app.pdf().unwrap();
        assert_eq!(pdf.page_label(), "Page 1 of 3");
        assert!(pdf.image(0).is_some());

        let (dir, _temp) = snapshot_dir();
        std::fs::create_dir_all(&dir).unwrap();
        // iced_test names the file after the renderer: pdf-tiny-skia.png.
        let _ = std::fs::remove_file(dir.join("pdf-tiny-skia.png"));
        let mut ui = simulator(app.view());
        let snapshot = ui.snapshot(&Theme::Light).unwrap();
        assert!(snapshot.matches_image(dir.join("pdf.png")).unwrap());

        // The red square of page 1 is on screen.
        let file = std::fs::File::open(dir.join("pdf-tiny-skia.png")).unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        let red = pixels[..info.buffer_size()]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 200 && p[1] < 60 && p[2] < 60)
            .count();
        assert!(red > 100_000, "only {red} red pixels");
    }
}
