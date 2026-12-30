//! Rendering of the folder sidebar, left of the document.
//!
//! The panel shows the folder's name, Refresh and Close Folder buttons, a
//! note when the folder is not watched, and the tree: folders (`▸` closed,
//! `▾` open), documents, tagged `MD`, `PDF` or `TXT`, and the files the
//! application cannot open, each with a mark in place of the tag
//! ([`icon::unsupported_file`]). The open document is highlighted. Names are
//! cut off at the panel's edge rather than wrapped, and the tree scrolls. A
//! thin handle on the panel's right edge resizes it; while it is dragged,
//! [`drag_event`] follows the pointer anywhere in the window.
//!
//! A click opens a document. A file that cannot be opened does nothing on a
//! click; a double click on it asks whether to open it with the system's
//! default application ([`Message::AskOpenExternally`]), and resting the
//! pointer on it says so ([`UNSUPPORTED_TIP`]).

use std::path::Path;
use std::time::Duration;

use iced::event::{self, Event};
use iced::widget::{
    Column, button, column, container, image, mouse_area, row, scrollable, space, text, tooltip,
};
use iced::{Center, Element, Fill, Font, Length, Theme, mouse, window};

use crate::app::Message;
use crate::folder::{Entry, EntryKind, Folder, Row};
use crate::icon;

/// The sidebar's width when nothing else is known.
pub const DEFAULT_WIDTH: f32 = 260.0;

/// The narrowest the sidebar can be made.
pub const MIN_WIDTH: f32 = 160.0;

/// The widest the sidebar can be made.
pub const MAX_WIDTH: f32 = 640.0;

/// The narrowest the document area next to the sidebar may become.
pub const MIN_BODY_WIDTH: f32 = 240.0;

/// The width of the resize handle.
pub const HANDLE_WIDTH: f32 = 6.0;

/// How far each tree level is indented.
pub const INDENT: f32 = 14.0;

/// The widget id of the resize handle.
pub const HANDLE_ID: &str = "sidebar-handle";

/// The widget id of the scrollable tree.
pub const TREE_ID: &str = "sidebar-tree";

/// Label of the buttons that open a folder.
pub const OPEN_FOLDER: &str = "Open Folder";

/// Label of the button that closes the folder.
pub const CLOSE_FOLDER: &str = "Close Folder";

/// Label of the button that reads the folder again.
pub const REFRESH: &str = "Refresh";

/// Label of the toolbar button that collapses and restores the sidebar.
pub const SIDEBAR: &str = "Sidebar";

/// Shown for a folder with nothing to list.
pub const NO_FILES: &str = "No files or subfolders here.";

/// Shown inside an expanded subfolder with nothing to list.
pub const EMPTY_SUBFOLDER: &str = "Nothing to show";

/// Shown while a folder is read for the first time.
pub const LOADING: &str = "Loading...";

/// Shown after the name of a symlink that points to a folder above it.
pub const LOOPING_LINK: &str = "(link to a parent folder)";

/// Start of the note shown when the folder is not watched.
pub const NOT_WATCHED: &str = "Changes on disk are not shown automatically";

/// Tag of Markdown documents in the tree.
pub const MARKDOWN_TAG: &str = "MD";

/// Tag of PDF documents in the tree.
pub const PDF_TAG: &str = "PDF";

/// Tag of plain text documents in the tree.
pub const TEXT_TAG: &str = "TXT";

/// The widget id of the mark next to a file the application cannot open.
pub const UNSUPPORTED_MARK_ID: &str = "sidebar-unsupported-mark";

/// The size the mark is shown at, in logical pixels.
pub const UNSUPPORTED_MARK_SIZE: f32 = 14.0;

/// The tooltip of a file the application cannot open.
pub const UNSUPPORTED_TIP: &str =
    "Mahku Docs cannot open this file. Double-click to open it with the default application.";

/// How long the pointer rests on such a file before [`UNSUPPORTED_TIP`]
/// shows, so moving down the tree does not flash it on every row.
pub const UNSUPPORTED_TIP_DELAY: Duration = Duration::from_millis(500);

/// Marker of a collapsed folder.
pub const CLOSED_MARKER: &str = "▸";

/// Marker of an expanded folder.
pub const OPEN_MARKER: &str = "▾";

/// The sidebar width to show for a chosen `width` in a window `window_width`
/// wide: within [`MIN_WIDTH`] and [`MAX_WIDTH`], and leaving the document at
/// least [`MIN_BODY_WIDTH`] unless the window is too narrow for both.
#[must_use]
pub fn clamp_width(width: f32, window_width: f32) -> f32 {
    let max = (window_width - HANDLE_WIDTH - MIN_BODY_WIDTH).clamp(MIN_WIDTH, MAX_WIDTH);
    width.clamp(MIN_WIDTH, max)
}

/// While the handle is dragged: pointer moves resize the sidebar and
/// releasing the button ends the drag. The signature matches
/// [`iced::event::listen_with`].
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "signature fixed by `listen_with`"
)]
pub fn drag_event(event: Event, _status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(Message::SidebarDragged(position.x))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::SidebarDragEnded)
        }
        _ => None,
    }
}

/// The sidebar panel for `folder`, `width` wide. `current` is the open
/// document's absolute path, highlighted in the tree.
#[must_use]
pub fn panel<'a>(
    folder: &'a Folder,
    width: f32,
    current: Option<&Path>,
    watch_error: Option<&str>,
) -> Element<'a, Message> {
    let header = text(folder.name())
        .size(17)
        .wrapping(text::Wrapping::None)
        .width(Fill);
    let actions = row![
        small_button(REFRESH).on_press(Message::RefreshFolder),
        small_button(CLOSE_FOLDER).on_press(Message::CloseFolder),
    ]
    .spacing(6);

    let mut content = column![header, actions].spacing(8);
    if let Some(error) = watch_error {
        content = content.push(
            text(format!("{NOT_WATCHED} ({error}). Use Refresh (F5)."))
                .size(12)
                .style(text::warning),
        );
    }
    content = match folder.root_listing() {
        None => content.push(note(LOADING)),
        Some(Err(error)) => content.push(
            text(format!("Could not read the folder: {error}"))
                .size(13)
                .style(text::danger),
        ),
        Some(Ok(entries)) if entries.is_empty() => content.push(note(NO_FILES)),
        Some(Ok(_)) => content.push(tree(folder, current)),
    };

    container(content.padding([8, 6]))
        .width(Length::Fixed(width))
        .height(Fill)
        .clip(true)
        .style(panel_style)
        .into()
}

/// The resize handle between the sidebar and the document.
#[must_use]
pub fn handle<'a>() -> Element<'a, Message> {
    mouse_area(
        container(space())
            .id(HANDLE_ID)
            .width(HANDLE_WIDTH)
            .height(Fill)
            .style(handle_style),
    )
    .on_press(Message::SidebarDragStarted)
    .interaction(mouse::Interaction::ResizingHorizontally)
    .into()
}

fn panel_style(theme: &Theme) -> container::Style {
    let pair = theme.extended_palette().background.weak;
    container::Style::default()
        .background(pair.color)
        .color(pair.text)
}

fn handle_style(theme: &Theme) -> container::Style {
    container::Style::default().background(theme.extended_palette().background.strong.color)
}

fn small_button(label: &str) -> button::Button<'_, Message> {
    button(text(label).size(13))
        .padding([2, 8])
        .style(button::secondary)
}

fn note(message: &str) -> Element<'_, Message> {
    text(message).size(13).style(text::secondary).into()
}

fn tree<'a>(folder: &'a Folder, current: Option<&Path>) -> Element<'a, Message> {
    let rows = folder.rows().into_iter().map(|row| match row {
        Row::Entry {
            entry,
            depth,
            expanded,
        } => entry_row(entry, depth, expanded, current),
        Row::Loading { depth } => indented(depth, note(LOADING)),
        Row::Empty { depth } => indented(depth, note(EMPTY_SUBFOLDER)),
        Row::Error { depth, error } => indented(
            depth,
            text(format!("Could not read: {error}"))
                .size(13)
                .style(text::danger)
                .into(),
        ),
    });
    scrollable(Column::with_children(rows).width(Fill))
        .id(TREE_ID)
        .width(Fill)
        .height(Fill)
        .into()
}

#[allow(clippy::cast_precision_loss, reason = "tree depths are tiny")]
fn indent(depth: usize) -> f32 {
    depth as f32 * INDENT
}

fn indented(depth: usize, content: Element<'_, Message>) -> Element<'_, Message> {
    row![space().width(indent(depth) + 30.0), content]
        .padding([2, 6])
        .into()
}

fn entry_row<'a>(
    entry: &'a Entry,
    depth: usize,
    expanded: bool,
    current: Option<&Path>,
) -> Element<'a, Message> {
    let selected = !entry.kind.is_folder() && current == Some(entry.path.as_path());
    let marker: Element<'a, Message> = match entry.kind {
        EntryKind::Folder | EntryKind::LoopingLink => {
            let glyph = if expanded { OPEN_MARKER } else { CLOSED_MARKER };
            text(glyph).size(14).into()
        }
        EntryKind::Markdown => tag(MARKDOWN_TAG, selected).into(),
        EntryKind::Pdf => tag(PDF_TAG, selected).into(),
        EntryKind::Text => tag(TEXT_TAG, selected).into(),
        EntryKind::Unsupported => unsupported_mark(),
    };
    let mut label = row![
        space().width(indent(depth)),
        container(marker).width(26).align_x(Center),
        text(entry.name.as_str()).wrapping(text::Wrapping::None),
    ]
    .spacing(4)
    .align_y(Center);
    if entry.kind == EntryKind::LoopingLink {
        label = label.push(
            text(LOOPING_LINK)
                .size(12)
                .wrapping(text::Wrapping::None)
                .style(text::secondary),
        );
    }

    // A click does nothing to a looping link or to a file that cannot be
    // opened: their rows are disabled buttons, which also dims the name.
    let message = match entry.kind {
        EntryKind::Folder => Some(Message::ToggleDir(entry.path.clone())),
        EntryKind::LoopingLink | EntryKind::Unsupported => None,
        EntryKind::Markdown | EntryKind::Pdf | EntryKind::Text => {
            Some(Message::OpenEntry(entry.path.clone()))
        }
    };
    let row = button(label)
        .width(Fill)
        .padding([2, 6])
        .clip(true)
        .style(if selected {
            button::primary
        } else {
            button::text
        })
        .on_press_maybe(message);
    if entry.kind == EntryKind::Unsupported {
        unsupported_row(row.into(), entry)
    } else {
        row.into()
    }
}

/// The row of a file the application cannot open: a double click asks
/// whether to open it with the default application, and the tooltip says so.
fn unsupported_row<'a>(row: Element<'a, Message>, entry: &'a Entry) -> Element<'a, Message> {
    tooltip(
        mouse_area(row)
            .on_double_click(Message::AskOpenExternally(entry.path.clone()))
            .interaction(mouse::Interaction::Pointer),
        container(text(UNSUPPORTED_TIP).size(12))
            .padding([2, 6])
            .max_width(280)
            .style(tip_style),
        tooltip::Position::Bottom,
    )
    .delay(UNSUPPORTED_TIP_DELAY)
    .into()
}

/// The tooltip's box: the window's background and a border, so it stands
/// out from the panel it starts on.
fn tip_style(theme: &Theme) -> container::Style {
    let palette = theme.extended_palette();
    container::Style::default()
        .background(palette.background.base.color)
        .color(palette.background.base.text)
        .border(iced::Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: 4.0.into(),
        })
}

/// The mark of a file the application cannot open, where documents have
/// their tag.
fn unsupported_mark<'a>() -> Element<'a, Message> {
    container(icon::unsupported_file().map(|mark| {
        image(mark)
            .width(UNSUPPORTED_MARK_SIZE)
            .height(UNSUPPORTED_MARK_SIZE)
    }))
    .id(UNSUPPORTED_MARK_ID)
    .into()
}

/// A document's kind tag: dimmed, except on the highlighted row, where it
/// takes the row's text color.
fn tag(label: &str, selected: bool) -> text::Text<'_> {
    let tag = text(label).size(10).font(Font::MONOSPACE);
    if selected {
        tag
    } else {
        tag.style(text::secondary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, PendingAction};
    use crate::cli::Options;
    use crate::folder::ReadError;
    use crate::test_support::{app_with, send};
    use crate::view;
    use iced::Point;
    use iced::widget::text_editor;
    use iced_test::{Simulator, selector, simulator};
    use std::fs;
    use std::path::PathBuf;

    fn touch(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// A folder `notes` with documents, other files and subfolders.
    fn notes() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        for name in ["b.md", "A.pdf", "todo.txt", ".hidden.md", "sub/inner.md"] {
            touch(&root.join(name), "x");
        }
        // Binary: listed, but not a document.
        touch(&root.join("image.png"), "\0png");
        fs::create_dir(root.join("empty")).unwrap();
        (dir, root)
    }

    fn folder_app(root: &Path) -> App {
        app_with(&Options {
            fullscreen: false,
            file: Some(root.to_owned()),
        })
        .0
    }

    fn click(app: &App, target: &str) -> Vec<Message> {
        let mut ui = simulator(app.view());
        let _ = ui.click(target).unwrap_or_else(|_| panic!("no {target:?}"));
        ui.into_messages().collect()
    }

    #[test]
    fn the_sidebar_shows_the_tree_with_tags() {
        let (_dir, root) = notes();
        let mut app = folder_app(&root);
        let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
        let mut ui = simulator(app.view());
        for expected in [
            "notes",
            REFRESH,
            CLOSE_FOLDER,
            SIDEBAR,
            OPEN_FOLDER,
            "empty",
            "sub",
            "inner.md",
            "A.pdf",
            "b.md",
            "todo.txt",
            "image.png",
            MARKDOWN_TAG,
            PDF_TAG,
            TEXT_TAG,
            OPEN_MARKER,
            CLOSED_MARKER,
            view::PICK_FROM_SIDEBAR,
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        for absent in [".hidden.md", NO_FILES, LOADING] {
            assert!(ui.find(absent).is_err(), "unexpected {absent:?}");
        }
        assert!(ui.find(selector::id(TREE_ID)).is_ok());
    }

    #[test]
    fn sidebar_controls_send_their_messages() {
        let (_dir, root) = notes();
        let app = folder_app(&root);
        assert_eq!(
            click(&app, "b.md"),
            vec![Message::OpenEntry(root.join("b.md"))]
        );
        assert_eq!(
            click(&app, "A.pdf"),
            vec![Message::OpenEntry(root.join("A.pdf"))]
        );
        assert_eq!(
            click(&app, "sub"),
            vec![Message::ToggleDir(root.join("sub"))]
        );
        // A file that cannot be opened: nothing on a click, the question on
        // a double click.
        assert_eq!(click(&app, "image.png"), vec![]);
        let mut ui = simulator(app.view());
        let _ = ui.click("image.png").expect("listed");
        let _ = ui.click("image.png").expect("listed");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::AskOpenExternally(root.join("image.png"))]
        );
        assert_eq!(click(&app, REFRESH), vec![Message::RefreshFolder]);
        assert_eq!(click(&app, CLOSE_FOLDER), vec![Message::CloseFolder]);
        assert_eq!(click(&app, SIDEBAR), vec![Message::ToggleSidebar]);
        assert_eq!(click(&app, OPEN_FOLDER), vec![Message::OpenFolder]);

        let mut ui = simulator(app.view());
        let _ = ui.click(selector::id(HANDLE_ID)).expect("handle");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::SidebarDragStarted]
        );
    }

    #[test]
    fn a_collapsed_sidebar_leaves_a_button_to_restore_it() {
        let (_dir, root) = notes();
        let mut app = folder_app(&root);
        let _ = send(&mut app, Message::ToggleSidebar);
        let mut ui = simulator(app.view());
        for absent in ["notes", "b.md", REFRESH, CLOSE_FOLDER] {
            assert!(ui.find(absent).is_err(), "unexpected {absent:?}");
        }
        assert!(ui.find(selector::id(HANDLE_ID)).is_err());
        drop(ui);
        assert_eq!(click(&app, SIDEBAR), vec![Message::ToggleSidebar]);
    }

    #[test]
    fn no_folder_no_sidebar() {
        let (app, _) = app_with(&Options::default());
        let mut ui = simulator(app.view());
        assert!(ui.find(SIDEBAR).is_err());
        assert!(ui.find(view::PICK_FROM_SIDEBAR).is_err());
        assert!(ui.find(OPEN_FOLDER).is_ok());
    }

    #[test]
    fn unsupported_files_have_a_mark_in_place_of_a_tag() {
        let (_dir, root) = notes();
        let app = folder_app(&root);
        let mut ui = simulator(app.view());
        let mark = ui.find(selector::id(UNSUPPORTED_MARK_ID)).expect("a mark");
        let name = ui.find("image.png").unwrap().bounds();
        let mark = mark.bounds();
        assert!((mark.width - UNSUPPORTED_MARK_SIZE).abs() < f32::EPSILON);
        assert!((mark.height - UNSUPPORTED_MARK_SIZE).abs() < f32::EPSILON);
        // On the row of the file it marks, left of its name.
        assert!(mark.center().y > name.y && mark.center().y < name.y + name.height);
        assert!(mark.x + mark.width <= name.x);
        drop(ui);

        // No mark without such a file.
        fs::remove_file(root.join("image.png")).unwrap();
        let app = folder_app(&root);
        let mut ui = simulator(app.view());
        assert!(ui.find("b.md").is_ok());
        assert!(ui.find(selector::id(UNSUPPORTED_MARK_ID)).is_err());
    }

    /// The tooltip is an overlay, which selectors do not reach, so this
    /// checks what is drawn. `MAHKU_SNAPSHOT_DIR=dir cargo test
    /// resting_on_an_unsupported_file` writes
    /// `dir/unsupported-tip-tiny-skia.png` to look at.
    #[test]
    fn resting_on_an_unsupported_file_says_how_to_open_it() {
        let (_dir, root) = notes();
        let app = folder_app(&root);
        let (dir, _temp) = crate::test_support::snapshot_dir();
        for name in ["unsupported-rest", "unsupported-tip"] {
            let _ = fs::remove_file(dir.join(format!("{name}-tiny-skia.png")));
        }
        let folder = app.folder().expect("folder open");
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            (420.0, 320.0),
            panel(folder, DEFAULT_WIDTH, None, None),
        );
        let row = ui.find("image.png").unwrap().bounds();
        let rest = ui.snapshot(&Theme::Light).unwrap();
        assert!(
            rest.matches_image(dir.join("unsupported-rest.png"))
                .unwrap()
        );

        // Passing over the row shows nothing yet.
        ui.point_at(row.center());
        let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        })]);
        let passing = ui.snapshot(&Theme::Light).unwrap();
        assert!(
            passing
                .matches_image(dir.join("unsupported-rest.png"))
                .unwrap(),
            "no tooltip at once"
        );

        std::thread::sleep(UNSUPPORTED_TIP_DELAY + Duration::from_millis(50));
        let resting = ui.snapshot(&Theme::Light).unwrap();
        assert!(
            resting
                .matches_image(dir.join("unsupported-tip.png"))
                .unwrap()
        );
        assert!(
            !resting
                .matches_image(dir.join("unsupported-rest.png"))
                .unwrap(),
            "the tooltip is drawn"
        );
        assert!(UNSUPPORTED_TIP.contains("Double-click"));
    }

    /// Renders the panel alone and returns whether each text is shown.
    fn shows(folder: &Folder, watch_error: Option<&str>, texts: &[&str]) -> Vec<bool> {
        let mut ui = simulator(panel(folder, DEFAULT_WIDTH, None, watch_error));
        texts.iter().map(|text| ui.find(*text).is_ok()).collect()
    }

    #[test]
    fn notes_for_loading_empty_and_unreadable_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(root.join("bad")).unwrap();
        touch(&root.join("other.bin"), "\0");

        let mut folder = Folder::new(&root, [root.join("sub"), root.join("bad")]);
        assert_eq!(shows(&folder, None, &[LOADING]), [true]);

        let request = folder.start_reads().remove(0);
        assert!(folder.finish_read(&root, request.seq, Ok(vec![])));
        assert_eq!(shows(&folder, None, &[NO_FILES]), [true]);

        // The empty listing forgot the expanded folders it did not list.
        folder.expand_all([root.join("sub"), root.join("bad")]);
        folder.mark_all_changed();
        let request = folder.start_reads().remove(0);
        let listing = crate::folder::read_dir(&root, &root);
        assert!(folder.finish_read(&root, request.seq, listing));
        assert_eq!(shows(&folder, None, &[LOADING, "sub", "bad"]), [true; 3]);
        for request in folder.start_reads() {
            let listing = if request.dir.ends_with("bad") {
                Err(ReadError::Other("permission denied".into()))
            } else {
                crate::folder::read_dir(&request.dir, &root)
            };
            assert!(folder.finish_read(&request.dir, request.seq, listing));
        }
        assert_eq!(
            shows(
                &folder,
                Some("no inotify"),
                &[
                    EMPTY_SUBFOLDER,
                    "Could not read: permission denied",
                    &format!("{NOT_WATCHED} (no inotify). Use Refresh (F5)."),
                    LOADING,
                ]
            ),
            [true, true, true, false]
        );

        let mut gone = Folder::new(&dir.path().join("gone"), []);
        let request = gone.start_reads().remove(0);
        assert!(gone.finish_read(&request.dir, request.seq, Err(ReadError::NotFound)));
        assert_eq!(
            shows(
                &gone,
                None,
                &["Could not read the folder: the folder no longer exists"]
            ),
            [true]
        );
    }

    #[cfg(unix)]
    #[test]
    fn looping_links_are_marked_and_do_not_expand() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(&root, root.join("again")).unwrap();
        let mut folder = Folder::new(&root, []);
        let request = folder.start_reads().remove(0);
        let listing = crate::folder::read_dir(&root, &root);
        assert!(folder.finish_read(&root, request.seq, listing));
        let mut ui = simulator(panel(&folder, DEFAULT_WIDTH, None, None));
        assert!(ui.find(LOOPING_LINK).is_ok());
        let _ = ui.click("again").expect("listed");
        assert_eq!(ui.into_messages().count(), 0, "not expandable");
    }

    #[test]
    fn folder_shortcuts_typed_in_the_editor_insert_nothing() {
        use iced::keyboard::{self, Key, Modifiers, key::Code, key::Physical};

        let (_dir, root) = notes();
        let mut app = folder_app(&root);
        let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
        let press = |letter: &str, code, modifiers| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Character(letter.into()),
                modified_key: Key::Character(letter.into()),
                physical_key: Physical::Code(code),
                location: keyboard::Location::Standard,
                modifiers,
                text: Some(letter.into()),
                repeat: false,
            })
        };
        let events = [
            press("O", Code::KeyO, Modifiers::COMMAND | Modifiers::SHIFT),
            press("b", Code::KeyB, Modifiers::COMMAND),
        ];
        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.click(selector::id(view::EDITOR_ID)).expect("editor");
            let _ = ui.simulate(events.clone());
            ui.into_messages().collect()
        };
        let edits: Vec<&Message> = messages
            .iter()
            .filter(|m| matches!(m, Message::Edit(text_editor::Action::Edit(_))))
            .collect();
        assert!(edits.is_empty(), "{edits:?}");
        for message in messages {
            let _ = send(&mut app, message);
        }
        assert_eq!(app.markdown().unwrap().text(), "x");

        // The shortcuts still reach the app, and Ctrl+Shift+O is not Ctrl+O.
        let shortcuts: Vec<Option<Message>> = events
            .into_iter()
            .map(|event| {
                crate::shortcuts::from_event(event, event::Status::Captured, window::Id::unique())
            })
            .collect();
        assert_eq!(
            shortcuts,
            vec![Some(Message::OpenFolder), Some(Message::ToggleSidebar)]
        );
    }

    #[test]
    fn narrow_windows_keep_the_controls_reachable() {
        let (_dir, root) = notes();
        let mut app = folder_app(&root);
        let _ = send(
            &mut app,
            Message::WindowResized(iced::Size::new(480.0, 600.0)),
        );
        let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
        let _ = send(
            &mut app,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        let _ = send(&mut app, Message::OpenEntry(root.join("A.pdf")));
        assert_eq!(
            app.pending(),
            Some(&PendingAction::OpenFile(root.join("A.pdf")))
        );
        for mode in crate::app::ViewMode::ALL {
            let _ = send(&mut app, Message::SetViewMode(mode));
            for collapsed in [false, true] {
                if app.sidebar_collapsed() != collapsed {
                    let _ = send(&mut app, Message::ToggleSidebar);
                }
                let mut ui =
                    Simulator::with_size(iced::Settings::default(), (480.0, 600.0), app.view());
                for expected in [
                    view::SAVE_CHANGES,
                    view::DISCARD_CHANGES,
                    view::CANCEL,
                    SIDEBAR,
                ] {
                    assert!(ui.find(expected).is_ok(), "missing {expected:?}");
                }
                let _ = ui.click(view::CANCEL).expect("cancel");
                assert_eq!(
                    ui.into_messages().collect::<Vec<_>>(),
                    vec![Message::CancelPending]
                );
            }
        }
    }

    /// `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of_the_sidebar` writes
    /// `dir/sidebar-markdown-tiny-skia.png` (folder with an expanded subfolder
    /// and a Markdown document open, the README screenshot) and
    /// `dir/sidebar-collapsed-tiny-skia.png`.
    #[test]
    fn snapshot_of_the_sidebar() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Field notes");
        for (name, contents) in [
            ("README.md", "# Field notes\n"),
            ("survey.md", view::SAMPLE),
            ("summary.pdf", "%PDF"),
            ("map.png", "\0png"),
            (".git/HEAD", "ref"),
            ("2026/march.md", "x"),
            ("2026/april.md", "x"),
            ("2026/site-photos.pdf", "x"),
            ("2026/drafts/outline.md", "x"),
            ("archive/2025-report.pdf", "x"),
            ("references/papers.md", "x"),
        ] {
            touch(&root.join(name), contents);
        }
        let mut app = folder_app(&root);
        let _ = send(&mut app, Message::ToggleDir(root.join("2026")));
        let _ = send(&mut app, Message::OpenEntry(root.join("survey.md")));
        assert_eq!(app.document_path(), Some(root.join("survey.md").as_path()));

        let (snapshots, _temp) = crate::test_support::snapshot_dir();
        for (name, collapse) in [("sidebar-markdown", false), ("sidebar-collapsed", true)] {
            if collapse {
                let _ = send(&mut app, Message::ToggleSidebar);
            }
            let file = snapshots.join(format!("{name}-tiny-skia.png"));
            let _ = fs::remove_file(&file);
            let mut ui = simulator(app.view());
            let snapshot = ui.snapshot(&Theme::Light).unwrap();
            assert!(
                snapshot
                    .matches_image(snapshots.join(format!("{name}.png")))
                    .unwrap()
            );
            assert!(file.exists());
        }

        // A narrow window with the sidebar open and the prompt showing.
        let _ = send(&mut app, Message::ToggleSidebar);
        let _ = send(
            &mut app,
            Message::WindowResized(iced::Size::new(480.0, 600.0)),
        );
        let _ = send(
            &mut app,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        let _ = send(&mut app, Message::OpenEntry(root.join("README.md")));
        let _ = fs::remove_file(snapshots.join("sidebar-narrow-tiny-skia.png"));
        let mut ui = Simulator::with_size(iced::Settings::default(), (480.0, 600.0), app.view());
        let snapshot = ui.snapshot(&Theme::Light).unwrap();
        assert!(
            snapshot
                .matches_image(snapshots.join("sidebar-narrow.png"))
                .unwrap()
        );
    }

    #[test]
    fn widths_are_clamped_to_the_window() {
        assert!((clamp_width(300.0, 1200.0) - 300.0).abs() < f32::EPSILON);
        assert!((clamp_width(10.0, 1200.0) - MIN_WIDTH).abs() < f32::EPSILON);
        assert!((clamp_width(5000.0, 3000.0) - MAX_WIDTH).abs() < f32::EPSILON);
        // The document keeps its minimum while the window allows it...
        let width = clamp_width(500.0, 700.0);
        assert!((width - (700.0 - HANDLE_WIDTH - MIN_BODY_WIDTH)).abs() < f32::EPSILON);
        // ...and the sidebar keeps its minimum in a very narrow window.
        assert!((clamp_width(500.0, 300.0) - MIN_WIDTH).abs() < f32::EPSILON);
    }

    #[test]
    fn dragging_follows_the_pointer_until_released() {
        let id = window::Id::unique();
        let moved = Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(321.0, 40.0),
        });
        assert_eq!(
            drag_event(moved, event::Status::Captured, id),
            Some(Message::SidebarDragged(321.0))
        );
        let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(
            drag_event(released, event::Status::Ignored, id),
            Some(Message::SidebarDragEnded)
        );
        let right = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right));
        assert_eq!(drag_event(right, event::Status::Ignored, id), None);
        let other = Event::Window(window::Event::Focused);
        assert_eq!(drag_event(other, event::Status::Ignored, id), None);
    }
}
