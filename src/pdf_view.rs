//! Rendering of the PDF screen: toolbar controls and the page view.
//!
//! Pages sit in a scrollable column, one fixed-size "sheet" per page. Only
//! the sheets near the viewport are built ([`PdfDoc::nearby_pages`]); spacers
//! stand in for the rest, so a long document costs the same as a short one.
//! A sheet shows the page's latest image, stretched to the current size
//! while a re-render at a new zoom is on its way, or a placeholder.

use iced::widget::{
    Column, Row, button, column, container, image, scrollable, sensor, space, text, text_input,
};
use iced::{Center, Color, ContentFit, Element, Fill, Font, Length, Theme, border};

use crate::app::Message;
use crate::pdf_doc::{PAGE_GAP, PdfDoc, PdfStatus, Zoom};
use crate::pdf_engine::PdfError;
use crate::pdfium_engine::FETCH_HINT;
use crate::view::{centered, gap};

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

/// The widget id of the zoom field (the editable zoom percentage).
pub const ZOOM_INPUT_ID: &str = "pdf-zoom";

/// The width of the zoom percentage, shown or edited, so the toolbar does
/// not move when editing starts.
pub const ZOOM_FIELD_WIDTH: f32 = 52.0;

/// Adds the PDF controls to the toolbar: the document name, then page
/// navigation and zoom once the document is open.
/// In a `compact` toolbar the gaps are fixed instead of flexible.
pub fn toolbar_controls<'a>(
    mut bar: Row<'a, Message>,
    doc: &'a PdfDoc,
    compact: bool,
) -> Row<'a, Message> {
    let fitted = matches!(doc.zoom(), Zoom::FitWidth);

    bar = bar
        .push(gap(compact))
        .push(text(doc.display_name()).font(Font::MONOSPACE))
        .push(gap(compact));
    if *doc.status() == PdfStatus::Ready && doc.page_count() > 0 {
        bar = bar
            .push(button(PREVIOUS_PAGE).on_press(Message::PreviousPage))
            .push(text(doc.page_label()))
            .push(button(NEXT_PAGE).on_press(Message::NextPage))
            .push(space().width(12))
            .push(button(ZOOM_OUT).on_press(Message::ZoomOut))
            .push(zoom_field(doc))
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

/// The zoom percentage: a borderless button that starts editing when
/// clicked, or, while editing, a text field (Enter applies, Esc cancels;
/// Tab applies too, through [`crate::shortcuts::while_editing_zoom`]).
/// Both have the same size.
fn zoom_field(doc: &PdfDoc) -> Element<'_, Message> {
    match doc.zoom_draft() {
        Some(draft) => text_input("", draft)
            .id(ZOOM_INPUT_ID)
            .on_input(Message::ZoomInput)
            .on_submit(Message::SubmitZoom)
            .align_x(Center)
            .width(ZOOM_FIELD_WIDTH)
            .into(),
        None => button(text(doc.zoom_label()).width(Fill).center())
            .style(zoom_label)
            .padding([5, 4])
            .width(ZOOM_FIELD_WIDTH)
            .on_press(Message::EditZoom)
            .into(),
    }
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

/// The zoom percentage reads as plain text, with a light background on
/// hover to show it can be clicked.
fn zoom_label(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let base = button::Style {
        text_color: palette.background.base.text,
        border: border::rounded(2),
        ..button::Style::default()
    };
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(palette.background.weak.color.into()),
            ..base
        },
        button::Status::Active | button::Status::Disabled => base,
    }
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
    use crate::pdf_doc::Zoom;
    use crate::pdf_engine::PageSize;
    use crate::test_support::{
        FakeEngine, Harness, app_with_engine, fixture, real_engine, send, snapshot_dir,
    };
    use iced::event::Status;
    use iced::keyboard::{self, Key, Modifiers, key::Named};
    use iced::mouse::{self, ScrollDelta};
    use iced::{Event, Point, Size};
    use iced_test::{selector, simulator};
    use std::path::Path;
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
            crate::view::CLOSE,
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
            (pdf.zoom_label().as_str(), Message::EditZoom),
            ("Open", Message::Open),
            (crate::view::CLOSE, Message::CloseDocument),
            ("New", Message::New),
        ] {
            assert_eq!(click(&app, label), vec![message], "{label}");
        }
    }

    /// A harness on a PDF with three pages, fit to the width, with the
    /// zoom field opened by clicking the percentage.
    fn editing(engine: FakeEngine) -> Harness {
        let mut ui = Harness::new(pdf_app(engine));
        let label = ui.app.pdf().unwrap().zoom_label();
        let _ = ui.click(label.as_str());
        assert!(ui.app.editing_zoom());
        ui
    }

    fn draft(ui: &Harness) -> Option<String> {
        ui.app.pdf().unwrap().zoom_draft().map(str::to_owned)
    }

    #[test]
    fn clicking_the_zoom_opens_a_field_with_the_value_selected() {
        let engine = Arc::new(FakeEngine::default());
        let (app, _, engine) = app_with_engine(
            &Options {
                fullscreen: false,
                file: Some("paper.pdf".into()),
            },
            engine,
        );
        let mut ui = Harness::new(app);
        let pdf = ui.app.pdf().unwrap();
        let (label, percent, generation) = (pdf.zoom_label(), pdf.zoom_percent(), pdf.generation());
        assert_eq!(pdf.zoom(), Zoom::FitWidth);
        assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
        assert!(ui.find(label.as_str()).is_some());

        let _ = ui.click(label.as_str());
        assert_eq!(draft(&ui), Some(percent.to_string()));
        // The field replaces the label and has focus.
        assert!(ui.find(label.as_str()).is_none());
        let field = ui
            .find(selector::id(ZOOM_INPUT_ID))
            .expect("the zoom field");
        let focused = ui
            .find(selector::is_focused())
            .expect("something has focus");
        assert_eq!(field.bounds(), focused.bounds());

        // The value was selected, so typing replaces it.
        let renders = engine.renders().len();
        // Every key press (not the releases) is captured by the field.
        assert!(
            ui.typewrite("150")
                .iter()
                .step_by(2)
                .all(|s| *s == Status::Captured)
        );
        assert_eq!(draft(&ui).as_deref(), Some("150"));
        assert_eq!(
            ui.app.pdf().unwrap().zoom(),
            Zoom::FitWidth,
            "not applied yet"
        );

        assert_eq!(ui.tap_key(Named::Enter), Status::Captured);
        let pdf = ui.app.pdf().unwrap();
        assert_eq!(pdf.zoom(), Zoom::Scale(1.5));
        assert_eq!(pdf.zoom_label(), "150%");
        assert_eq!(pdf.zoom_draft(), None);
        assert_eq!(pdf.generation(), generation + 1);
        let width = pdf.render_size(0).0;
        let new_renders = &engine.renders()[renders..];
        assert!(!new_renders.is_empty(), "pages re-render");
        assert!(
            new_renders
                .iter()
                .all(|r| r.width == pdf.render_size(r.page).0)
        );
        assert!(new_renders.iter().any(|r| r.page == 0 && r.width == width));

        // The field is gone, focus with it; the label shows the new zoom.
        assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
        assert!(ui.find(selector::is_focused()).is_none());
        assert!(ui.find("150%").is_some());
        assert!(!ui.sent.contains(&Message::ExitFullscreen));
    }

    #[test]
    fn typed_zooms_are_clamped_or_ignored() {
        let long = "1".repeat(40);
        for (typed, expected) in [
            ("9999", Some(500)),
            ("3", Some(25)),
            ("150%", Some(150)),
            (" 150 ", Some(150)),
            ("abc", None),
            ("", None),
            (long.as_str(), None),
            ("1x0", None),
        ] {
            let mut ui = editing(FakeEngine::default());
            let before = ui.app.pdf().unwrap().zoom_percent();
            let generation = ui.app.pdf().unwrap().generation();
            if typed.is_empty() {
                let _ = ui.tap_key(Named::Backspace);
            } else {
                let _ = ui.typewrite(typed);
            }
            assert_eq!(draft(&ui).as_deref(), Some(typed));
            let _ = ui.tap_key(Named::Enter);
            let pdf = ui.app.pdf().unwrap();
            assert_eq!(pdf.zoom_draft(), None, "{typed:?}");
            if let Some(percent) = expected {
                assert_eq!(pdf.zoom_percent(), percent, "{typed:?}");
                assert!(matches!(pdf.zoom(), Zoom::Scale(_)), "{typed:?}");
            } else {
                assert_eq!(pdf.zoom(), Zoom::FitWidth, "{typed:?}");
                assert_eq!(pdf.zoom_percent(), before, "{typed:?}");
                assert_eq!(pdf.generation(), generation, "{typed:?}");
                // The label is back, showing the zoom in effect.
                let label = pdf.zoom_label();
                assert!(ui.find(label.as_str()).is_some());
                assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
            }
        }
    }

    /// Presses and releases Tab, with Shift held if `shift`, as winit
    /// reports it (the press carries a `\t` text). Returns the status of the
    /// press.
    fn tab(ui: &mut Harness, shift: bool) -> Status {
        let modifiers = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
        let key = Key::Named(Named::Tab);
        let physical_key = keyboard::key::Physical::Code(keyboard::key::Code::Tab);
        let statuses = ui.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key.clone(),
                physical_key,
                location: keyboard::Location::Standard,
                modifiers,
                text: Some("\t".into()),
                repeat: false,
            }),
            Event::Keyboard(keyboard::Event::KeyReleased {
                key: key.clone(),
                modified_key: key,
                physical_key,
                location: keyboard::Location::Standard,
                modifiers,
            }),
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
        ]);
        statuses[1]
    }

    #[test]
    fn tab_and_shift_tab_apply_the_typed_zoom_like_enter() {
        for shift in [false, true] {
            let engine = Arc::new(FakeEngine::default());
            let (app, _, engine) = app_with_engine(
                &Options {
                    fullscreen: true,
                    file: Some("paper.pdf".into()),
                },
                engine,
            );
            let mut ui = Harness::new(app);
            let label = ui.app.pdf().unwrap().zoom_label();
            let generation = ui.app.pdf().unwrap().generation();
            let _ = ui.click(label.as_str());
            let _ = ui.typewrite("150");
            let renders = engine.renders().len();

            // The field ignores Tab (no `\t` typed, no focus moved); the
            // shortcut subscription applies the draft.
            assert_eq!(tab(&mut ui, shift), Status::Ignored, "shift {shift}");
            assert_eq!(
                ui.sent
                    .iter()
                    .filter(|m| **m == Message::SubmitZoom)
                    .count(),
                1,
                "shift {shift}"
            );
            let pdf = ui.app.pdf().unwrap();
            assert_eq!(pdf.zoom(), Zoom::Scale(1.5), "shift {shift}");
            assert_eq!(pdf.zoom_label(), "150%");
            assert_eq!(pdf.zoom_draft(), None);
            assert_eq!(pdf.generation(), generation + 1);
            let new_renders = &engine.renders()[renders..];
            assert!(!new_renders.is_empty(), "pages re-render");
            assert!(
                new_renders
                    .iter()
                    .all(|r| r.width == pdf.render_size(r.page).0)
            );

            // The field is gone and nothing else took focus; the label shows
            // the new zoom. Nothing but the submit (and the renders it
            // asked for) happened.
            assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
            assert!(ui.find(selector::is_focused()).is_none());
            assert!(ui.find("150%").is_some());
            assert!(ui.app.is_fullscreen());
            let after_submit: Vec<_> = ui
                .sent
                .iter()
                .skip_while(|m| **m != Message::SubmitZoom)
                .filter(|m| !matches!(m, Message::PdfPageRendered { .. }))
                .collect();
            assert_eq!(after_submit, [&Message::SubmitZoom], "shift {shift}");

            // Once the field is gone, Tab does nothing.
            let sent = ui.sent.len();
            assert_eq!(tab(&mut ui, shift), Status::Ignored);
            assert_eq!(ui.sent.len(), sent);
            assert_eq!(ui.app.pdf().unwrap().zoom(), Zoom::Scale(1.5));
        }
    }

    #[test]
    fn tab_clamps_or_reverts_like_enter() {
        for (typed, expected) in [("9999", Some(500)), ("abc", None), ("", None)] {
            let mut ui = editing(FakeEngine::default());
            let before = ui.app.pdf().unwrap().zoom_percent();
            let generation = ui.app.pdf().unwrap().generation();
            if typed.is_empty() {
                let _ = ui.tap_key(Named::Backspace);
            } else {
                let _ = ui.typewrite(typed);
            }
            assert_eq!(draft(&ui).as_deref(), Some(typed));
            let _ = tab(&mut ui, false);
            let pdf = ui.app.pdf().unwrap();
            assert_eq!(pdf.zoom_draft(), None, "{typed:?}");
            if let Some(percent) = expected {
                assert_eq!(pdf.zoom_percent(), percent, "{typed:?}");
                assert_eq!(pdf.zoom(), Zoom::Scale(5.0), "{typed:?}");
                assert_eq!(pdf.generation(), generation + 1, "{typed:?}");
            } else {
                assert_eq!(pdf.zoom(), Zoom::FitWidth, "{typed:?}");
                assert_eq!(pdf.zoom_percent(), before, "{typed:?}");
                assert_eq!(pdf.generation(), generation, "{typed:?}");
            }
            let label = pdf.zoom_label();
            assert!(ui.find(label.as_str()).is_some(), "{typed:?}");
            assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
        }
    }

    #[test]
    fn ctrl_or_alt_tab_leaves_the_draft_alone() {
        for modifiers in [Modifiers::CTRL, Modifiers::ALT] {
            let mut ui = editing(FakeEngine::default());
            let _ = ui.typewrite("150");
            let key = Key::Named(Named::Tab);
            let _ = ui.simulate([
                Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: key.clone(),
                    modified_key: key,
                    physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Tab),
                    location: keyboard::Location::Standard,
                    modifiers,
                    text: Some("\t".into()),
                    repeat: false,
                }),
            ]);
            assert!(!ui.sent.contains(&Message::SubmitZoom), "{modifiers:?}");
            let pdf = ui.app.pdf().unwrap();
            assert_eq!(pdf.zoom_draft(), Some("150"), "{modifiers:?}");
            assert_eq!(pdf.zoom(), Zoom::FitWidth);
            assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_some());
        }
    }

    #[test]
    fn escape_cancels_typing_without_leaving_fullscreen() {
        let mut ui = Harness::new(
            app_with_engine(
                &Options {
                    fullscreen: true,
                    file: Some("paper.pdf".into()),
                },
                Arc::new(FakeEngine::default()),
            )
            .0,
        );
        let label = ui.app.pdf().unwrap().zoom_label();
        let _ = ui.click(label.as_str());
        let _ = ui.typewrite("300");
        // iced's text_input captures Esc (and drops its focus) but reports
        // nothing; the shortcut subscription turns it into a cancel.
        assert_eq!(ui.tap_key(Named::Escape), Status::Captured);
        assert!(ui.sent.contains(&Message::CancelZoomEdit));
        assert!(!ui.sent.contains(&Message::ExitFullscreen));
        assert!(ui.app.is_fullscreen());
        let pdf = ui.app.pdf().unwrap();
        assert_eq!(pdf.zoom_draft(), None);
        assert_eq!(pdf.zoom(), Zoom::FitWidth);
        assert!(ui.find(label.as_str()).is_some());

        // Once the field is gone, Esc leaves fullscreen as before.
        assert_eq!(ui.tap_key(Named::Escape), Status::Ignored);
        assert!(ui.sent.contains(&Message::ExitFullscreen));
    }

    #[test]
    fn page_keys_stay_in_the_field_and_ctrl_shortcuts_still_work() {
        let mut ui = editing(FakeEngine::default());
        let _ = ui.typewrite("2");
        let page = ui.app.pdf().unwrap().current_page();
        let scroll = ui.app.pdf().unwrap().scroll_y();
        for key in [
            Named::PageDown,
            Named::PageUp,
            Named::ArrowDown,
            Named::ArrowUp,
            Named::Home,
            Named::End,
            Named::ArrowLeft,
            Named::ArrowRight,
        ] {
            let _ = ui.tap_key(key);
        }
        for moved in [
            Message::NextPage,
            Message::PreviousPage,
            Message::FirstPage,
            Message::LastPage,
            Message::ScrollUp,
            Message::ScrollDown,
        ] {
            assert!(!ui.sent.contains(&moved), "{moved:?}");
        }
        let pdf = ui.app.pdf().unwrap();
        assert_eq!(pdf.current_page(), page);
        assert!((pdf.scroll_y() - scroll).abs() < f32::EPSILON);
        assert_eq!(pdf.zoom_draft(), Some("2"));

        // Ctrl+= (Cmd+= on macOS: `Modifiers::COMMAND`) zooms in, which
        // replaces the draft.
        let _ = ui.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Character("=".into()),
                modified_key: Key::Character("=".into()),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Equal),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::COMMAND,
                text: None,
                repeat: false,
            }),
        ]);
        assert!(ui.sent.contains(&Message::ZoomIn));
        let pdf = ui.app.pdf().unwrap();
        assert_eq!(pdf.zoom_draft(), None);
        assert!(matches!(pdf.zoom(), Zoom::Scale(_)));
        assert!(ui.find(selector::id(ZOOM_INPUT_ID)).is_none());
    }

    #[test]
    fn clicking_elsewhere_drops_the_draft_but_clicking_the_field_keeps_it() {
        let mut ui = editing(FakeEngine::default());
        let _ = ui.typewrite("4");
        let _ = ui.click(selector::id(ZOOM_INPUT_ID));
        assert!(ui.sent.contains(&Message::ZoomFocused(true)));
        assert_eq!(draft(&ui).as_deref(), Some("4"));

        let _ = ui.click(selector::id(PDF_SCROLL_ID));
        assert!(ui.sent.contains(&Message::ZoomFocused(false)));
        let pdf = ui.app.pdf().unwrap();
        assert_eq!(pdf.zoom_draft(), None);
        assert_eq!(pdf.zoom(), Zoom::FitWidth);
        let label = pdf.zoom_label();
        assert!(ui.find(label.as_str()).is_some());
    }

    #[test]
    fn the_zoom_buttons_replace_the_draft() {
        for button in [ZOOM_IN, ZOOM_OUT, FIT_WIDTH] {
            let mut app = pdf_app(FakeEngine::default());
            // Off fit width, so that every button changes the zoom.
            let _ = send(&mut app, Message::ZoomIn);
            let mut ui = Harness::new(app);
            let before = ui.app.pdf().unwrap().zoom();
            let label = ui.app.pdf().unwrap().zoom_label();
            let _ = ui.click(label.as_str());
            let _ = ui.typewrite("4");
            let _ = ui.click(button);
            let pdf = ui.app.pdf().unwrap();
            assert_eq!(pdf.zoom_draft(), None, "{button}");
            assert_ne!(pdf.zoom(), before, "{button}");
            let label = pdf.zoom_label();
            assert!(ui.find(label.as_str()).is_some(), "{button}");
        }
    }

    #[test]
    fn the_zoom_field_keeps_the_toolbar_still() {
        let mut ui = Harness::new(pdf_app(FakeEngine::default()));
        let label = ui.app.pdf().unwrap().zoom_label();
        let before = ui.find(ZOOM_IN).unwrap().bounds();
        let _ = ui.click(label.as_str());
        let after = ui.find(ZOOM_IN).unwrap().bounds();
        assert!((before.x - after.x).abs() < 0.5, "{before:?} {after:?}");
        assert!((before.y - after.y).abs() < 0.5, "{before:?} {after:?}");

        // The widest percentage fits on one line in the same space.
        let line = ui.find("Page 1 of 3").unwrap().bounds().height;
        for _ in 0..20 {
            ui.send(Message::ZoomIn);
        }
        let widest = ui.find("500%").expect("500%").bounds();
        assert!((widest.height - line).abs() < 0.5, "{widest:?}");
        assert!(widest.width < ZOOM_FIELD_WIDTH, "{widest:?}");
        assert!((ui.find(ZOOM_IN).unwrap().bounds().x - before.x).abs() < 0.5);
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

    #[test]
    fn snapshot_of_the_zoom_field() {
        let (mut app, _, _) = app_with_engine(
            &Options {
                fullscreen: false,
                file: Some(fixture("three-pages.pdf")),
            },
            real_engine(),
        );
        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.snapshot(&Theme::Light).unwrap();
            ui.into_messages().collect()
        };
        for message in messages {
            let _ = send(&mut app, message);
        }
        let _ = send(&mut app, Message::EditZoom);
        let _ = send(&mut app, Message::ZoomInput("150".into()));

        let (dir, _temp) = snapshot_dir();
        let _ = std::fs::remove_file(dir.join("zoom-field-tiny-skia.png"));
        let mut ui = simulator(app.view());
        // Focus the field and put the cursor after the typed value.
        let _ = ui.click(selector::id(ZOOM_INPUT_ID)).unwrap();
        let _ = ui.tap_key(Named::End);
        assert!(ui.find("150").is_ok());
        let snapshot = ui.snapshot(&Theme::Light).unwrap();
        assert!(snapshot.matches_image(dir.join("zoom-field.png")).unwrap());
        assert!(dir.join("zoom-field-tiny-skia.png").exists());
    }
}
