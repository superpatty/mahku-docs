//! Tests of the folder sidebar's part of [`App`]: opening and closing
//! folders, the tree, opening documents from it, watching, resizing, and
//! remembering it across runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::Size;
use iced::widget::text_editor::{Action, Edit};

use super::*;
use crate::folder::{ReadError, Row};
use crate::session::SESSION_FILE;
use crate::test_support::{
    FakeEngine, FakePlatform, FakeWatcher, Request, app_with, app_with_state, drive, send, settle,
};
use crate::watcher::Changes;
use crate::workspace::FOLDER_FILE;

fn touch(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// A folder `notes` in a temp dir with documents, other files and
/// subfolders.
fn notes() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    for (name, contents) in [
        ("b.md", "# B\n"),
        ("A.pdf", "%PDF"),
        ("image.png", "\0png"),
        (".hidden.md", "hidden"),
        ("sub/inner.md", "inner"),
        ("sub/deeper/x.md", "x"),
        (".git/HEAD", "ref"),
    ] {
        touch(&root.join(name), contents);
    }
    fs::create_dir(root.join("empty")).unwrap();
    (dir, root)
}

fn options_for(path: &Path) -> Options {
    Options {
        fullscreen: false,
        file: Some(path.to_owned()),
    }
}

/// The sidebar's rows as indented names; `-` marks an expanded folder.
fn rows(app: &App) -> Vec<String> {
    let Some(folder) = app.folder() else {
        return Vec::new();
    };
    folder
        .rows()
        .iter()
        .map(|row| match row {
            Row::Entry {
                entry,
                depth,
                expanded,
            } => format!(
                "{}{}{}",
                "  ".repeat(*depth),
                if *expanded { "-" } else { "" },
                entry.name
            ),
            Row::Loading { depth } => format!("{}(loading)", "  ".repeat(*depth)),
            Row::Error { depth, .. } => format!("{}(error)", "  ".repeat(*depth)),
            Row::Empty { depth } => format!("{}(empty)", "  ".repeat(*depth)),
        })
        .collect()
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        let _ = send(app, Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

#[test]
fn a_folder_on_the_command_line_opens_in_the_sidebar() {
    let (_dir, root) = notes();
    let (app, _) = app_with(&options_for(&root));
    let folder = app.folder().expect("folder open");
    assert_eq!(folder.root(), root);
    assert_eq!(folder.name(), "notes");
    assert!(matches!(app.screen(), Screen::Empty), "no document");
    assert!(app.error().is_none());
    assert!(!app.sidebar_collapsed());
    // Folders first, then every file but the hidden ones.
    assert_eq!(
        rows(&app),
        vec!["empty", "sub", "A.pdf", "b.md", "image.png"]
    );
}

#[test]
fn a_relative_folder_on_the_command_line_is_made_absolute() {
    let (app, _) = app_with(&options_for(Path::new("src")));
    let folder = app.folder().expect("folder open");
    assert!(folder.root().is_absolute());
    assert!(rows(&app).contains(&"app".to_owned()));
}

#[test]
fn a_file_on_the_command_line_does_not_open_its_folder() {
    let (_dir, root) = notes();
    let (app, _) = app_with(&options_for(&root.join("b.md")));
    assert!(app.folder().is_none());
    assert_eq!(app.markdown().unwrap().text(), "# B\n");
}

#[test]
fn open_folder_asks_for_a_folder() {
    let (_dir, root) = notes();
    let (mut app, platform) = app_with(&Options::default());
    let _ = send(&mut app, Message::OpenFolder);
    assert_eq!(platform.requests(), vec![Request::PickFolder]);
    assert!(app.folder().is_none(), "cancelled");

    platform.answer_folder(Some(&root));
    let _ = send(&mut app, Message::ToggleSidebar);
    assert!(app.sidebar_collapsed());
    let _ = send(&mut app, Message::OpenFolder);
    assert_eq!(app.folder().unwrap().root(), root);
    assert!(!app.sidebar_collapsed(), "opening a folder shows it");
    assert_eq!(rows(&app).len(), 5);

    // Picking it again keeps its expanded folders; another one starts closed.
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let _ = send(&mut app, Message::OpenFolder);
    assert_eq!(rows(&app)[1], "-sub");
    let (_other_dir, other) = notes();
    let _ = send(&mut app, Message::FolderPicked(Some(other.clone())));
    assert_eq!(rows(&app)[1], "sub");
}

#[test]
fn folders_expand_and_collapse() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    assert_eq!(
        rows(&app),
        vec![
            "empty",
            "-sub",
            "  deeper",
            "  inner.md",
            "A.pdf",
            "b.md",
            "image.png"
        ]
    );
    let _ = send(&mut app, Message::ToggleDir(root.join("sub/deeper")));
    let _ = send(&mut app, Message::ToggleDir(root.join("empty")));
    assert_eq!(
        rows(&app),
        vec![
            "-empty",
            "  (empty)",
            "-sub",
            "  -deeper",
            "    x.md",
            "  inner.md",
            "A.pdf",
            "b.md",
            "image.png"
        ]
    );
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    assert_eq!(
        rows(&app),
        vec!["-empty", "  (empty)", "sub", "A.pdf", "b.md", "image.png"]
    );
    // Inner state is kept for when it opens again.
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    assert_eq!(rows(&app)[3], "  -deeper");
}

#[test]
fn clicking_a_document_opens_it() {
    let (_dir, root) = notes();
    let (mut app, platform) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
    assert_eq!(app.markdown().unwrap().text(), "# B\n");
    assert_eq!(app.document_path(), Some(root.join("b.md").as_path()));
    let _ = send(&mut app, Message::OpenEntry(root.join("A.pdf")));
    assert_eq!(app.pdf().unwrap().path(), root.join("A.pdf"));
    assert_eq!(app.document_path(), Some(root.join("A.pdf").as_path()));
    assert!(platform.requests().is_empty(), "no dialog");
    // The folder stays.
    assert_eq!(rows(&app).len(), 5);
}

#[test]
fn a_dirty_document_is_guarded_before_opening_from_the_sidebar() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::New);
    type_text(&mut app, "draft");

    let target = root.join("sub/inner.md");
    let _ = send(&mut app, Message::OpenEntry(target.clone()));
    assert_eq!(
        app.pending(),
        Some(&PendingAction::OpenFile(target.clone()))
    );
    assert_eq!(app.markdown().unwrap().text(), "draft");

    let _ = send(&mut app, Message::CancelPending);
    assert!(app.pending().is_none());
    assert_eq!(app.markdown().unwrap().text(), "draft");
    assert!(app.is_dirty());

    let _ = send(&mut app, Message::OpenEntry(target.clone()));
    let _ = send(&mut app, Message::DiscardAndContinue);
    assert_eq!(app.markdown().unwrap().text(), "inner");
    assert_eq!(app.document_path(), Some(target.as_path()));

    // Clicking the open document, with unsaved changes, changes nothing.
    type_text(&mut app, "more ");
    let _ = send(&mut app, Message::OpenEntry(target.clone()));
    assert!(app.pending().is_none());
    assert_eq!(app.markdown().unwrap().text(), "more inner");
}

#[test]
fn the_sidebar_collapses_and_restores_without_losing_the_tree() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let before = rows(&app);
    let _ = send(&mut app, Message::ToggleSidebar);
    assert!(app.sidebar_collapsed());
    assert_eq!(rows(&app), before, "the tree is kept");
    let _ = send(&mut app, Message::ToggleSidebar);
    assert!(!app.sidebar_collapsed());
    assert_eq!(rows(&app), before);
}

#[test]
fn closing_the_folder_hides_the_sidebar_and_keeps_the_document() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
    let _ = send(&mut app, Message::CloseFolder);
    assert!(app.folder().is_none());
    assert_eq!(app.markdown().unwrap().text(), "# B\n");
    // Folder commands without a folder do nothing.
    for message in [
        Message::CloseFolder,
        Message::RefreshFolder,
        Message::ToggleDir(root.join("sub")),
    ] {
        let _ = send(&mut app, message);
        assert!(app.folder().is_none());
    }
}

#[test]
fn refresh_reads_the_folder_again_and_restarts_watching() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let id = app.folder().unwrap().id();
    let _ = send(
        &mut app,
        Message::FolderWatch(id, WatchEvent::Failed("no inotify".into())),
    );
    assert_eq!(app.watch_error(), Some("no inotify"));

    touch(&root.join("c.md"), "c");
    touch(&root.join("sub/new.pdf"), "%PDF");
    let epoch = app.sidebar.watch_epoch;
    let _ = send(&mut app, Message::RefreshFolder);
    assert_eq!(app.watch_error(), None);
    assert_eq!(app.sidebar.watch_epoch, epoch + 1);
    assert_eq!(
        rows(&app),
        vec![
            "empty",
            "-sub",
            "  deeper",
            "  inner.md",
            "  new.pdf",
            "A.pdf",
            "b.md",
            "c.md",
            "image.png"
        ]
    );
}

#[test]
fn watched_changes_update_the_tree() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let id = app.folder().unwrap().id();

    // Created, renamed and deleted outside the app.
    touch(&root.join("new.md"), "new");
    fs::rename(root.join("sub/inner.md"), root.join("sub/renamed.md")).unwrap();
    fs::remove_file(root.join("A.pdf")).unwrap();
    let changes = Changes {
        dirs: vec![root.clone(), root.join("new.md"), root.join("sub")],
        everything: false,
    };
    let _ = send(
        &mut app,
        Message::FolderWatch(id, WatchEvent::Changed(changes)),
    );
    assert_eq!(
        rows(&app),
        vec![
            "empty",
            "-sub",
            "  deeper",
            "  renamed.md",
            "b.md",
            "image.png",
            "new.md"
        ]
    );

    // A rescan reads everything visible.
    touch(&root.join("sub/deeper/later.md"), "x");
    touch(&root.join("z.pdf"), "%PDF");
    let rescan = Changes {
        dirs: vec![],
        everything: true,
    };
    let _ = send(
        &mut app,
        Message::FolderWatch(id, WatchEvent::Changed(rescan)),
    );
    assert_eq!(rows(&app).last().unwrap(), "z.pdf");

    // Watching started again clears a failure.
    let _ = send(
        &mut app,
        Message::FolderWatch(id, WatchEvent::Failed("x".into())),
    );
    let _ = send(&mut app, Message::FolderWatch(id, WatchEvent::Started));
    assert_eq!(app.watch_error(), None);
}

#[test]
fn an_open_document_deleted_outside_the_app_is_kept() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
    type_text(&mut app, "edit ");
    fs::remove_file(root.join("b.md")).unwrap();
    let id = app.folder().unwrap().id();
    let changes = Changes {
        dirs: vec![root.clone()],
        everything: false,
    };
    let _ = send(
        &mut app,
        Message::FolderWatch(id, WatchEvent::Changed(changes)),
    );
    assert_eq!(rows(&app), vec!["empty", "sub", "A.pdf", "image.png"]);
    assert_eq!(app.markdown().unwrap().text(), "edit # B\n");
    assert!(app.is_dirty());
}

#[test]
fn results_for_another_folder_are_ignored() {
    let (_dir, root) = notes();
    let (_other_dir, other) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let old = app.folder().unwrap().id();

    // Switch to another folder; the old one's results arrive late.
    let _ = send(&mut app, Message::CloseFolder);
    touch(&other.join("only-here.md"), "x");
    let _ = send(&mut app, Message::FolderPicked(Some(other.clone())));
    let before = rows(&app);
    let _ = send(
        &mut app,
        Message::DirRead {
            folder: old,
            dir: root.clone(),
            seq: 1,
            result: Ok(vec![]),
        },
    );
    let _ = send(
        &mut app,
        Message::FolderWatch(old, WatchEvent::Failed("old".into())),
    );
    assert_eq!(rows(&app), before);
    assert!(rows(&app).contains(&"only-here.md".to_owned()));
    assert_eq!(app.watch_error(), None);

    // An outdated read of the current folder is ignored too.
    let id = app.folder().unwrap().id();
    let _ = send(
        &mut app,
        Message::DirRead {
            folder: id,
            dir: other.clone(),
            seq: 0,
            result: Err(ReadError::Other("stale".into())),
        },
    );
    assert_eq!(rows(&app), before);
}

#[test]
fn a_folder_that_cannot_be_read_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::FolderPicked(Some(gone)));
    let folder = app.folder().unwrap();
    assert_eq!(folder.root_listing(), Some(&Err(ReadError::NotFound)));
}

#[test]
fn the_sidebar_is_resized_by_dragging_within_bounds() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    let initial = app.sidebar_width();
    assert!((initial - sidebar::DEFAULT_WIDTH).abs() < f32::EPSILON);

    // Moves without a drag do nothing.
    let _ = send(&mut app, Message::SidebarDragged(400.0));
    let _ = send(&mut app, Message::SidebarDragEnded);
    assert!((app.sidebar_width() - initial).abs() < f32::EPSILON);

    let _ = send(&mut app, Message::SidebarDragStarted);
    assert!(app.sidebar_dragging());
    let _ = send(&mut app, Message::SidebarDragged(403.0));
    assert!((app.sidebar_width() - 400.0).abs() < f32::EPSILON);
    let _ = send(&mut app, Message::SidebarDragged(5.0));
    assert!((app.sidebar_width() - sidebar::MIN_WIDTH).abs() < f32::EPSILON);
    let _ = send(&mut app, Message::SidebarDragged(5000.0));
    assert!((app.sidebar_width() - sidebar::MAX_WIDTH).abs() < f32::EPSILON);
    let _ = send(&mut app, Message::SidebarDragEnded);
    assert!(!app.sidebar_dragging());

    // A narrow window leaves the document its share.
    let _ = send(&mut app, Message::WindowResized(Size::new(500.0, 400.0)));
    assert!((app.sidebar_width() - sidebar::clamp_width(5000.0, 500.0)).abs() < f32::EPSILON);
    // Collapsing ends a drag.
    let _ = send(&mut app, Message::SidebarDragStarted);
    let _ = send(&mut app, Message::ToggleSidebar);
    assert!(!app.sidebar_dragging());
}

#[test]
fn the_watch_subscription_follows_the_visible_folders() {
    use iced::futures::{StreamExt, executor::block_on, stream};
    use iced_test::futures::subscription::into_recipes;

    let (_dir, root) = notes();
    let fake = Arc::new(FakeWatcher::default());
    let (mut app, _) = app_with(&options_for(&root));
    app.set_watcher(fake.clone());
    let mut recipes = into_recipes(app.subscription());
    assert_eq!(recipes.len(), 2, "events and the watch");

    let mut watch = recipes.pop().unwrap().stream(stream::empty().boxed());
    let id = app.folder().unwrap().id();
    assert_eq!(
        block_on(watch.next()),
        Some(Message::FolderWatch(id, WatchEvent::Started))
    );
    assert_eq!(fake.watched(), vec![vec![root.clone()]]);
    fake.emit(watcher::RawEvent::Paths(vec![root.join("new.md")]));
    let Some(Message::FolderWatch(_, WatchEvent::Changed(changes))) = block_on(watch.next()) else {
        panic!("changes expected");
    };
    assert_eq!(changes.dirs, vec![root.clone(), root.join("new.md")]);
    drop(watch);

    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let _ = send(&mut app, Message::SidebarDragStarted);
    assert_eq!(into_recipes(app.subscription()).len(), 3, "and the drag");
    let _ = send(&mut app, Message::CloseFolder);
    assert_eq!(into_recipes(app.subscription()).len(), 1, "events only");
}

/// The sidebar remembered across runs, in a temp state directory.
mod remembered {
    use super::*;

    fn start(state: &Path, options: &Options) -> App {
        app_with_state(options, state).0
    }

    fn folder_file(state: &Path) -> PathBuf {
        state.join(FOLDER_FILE)
    }

    #[test]
    fn folder_expansions_collapse_and_width_survive_a_restart() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &Options::default());
        assert!(
            !folder_file(state.path()).exists(),
            "nothing to remember yet"
        );

        let _ = send(&mut app, Message::FolderPicked(Some(root.clone())));
        let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
        let _ = send(&mut app, Message::ToggleDir(root.join("sub/deeper")));
        let _ = send(&mut app, Message::SidebarDragStarted);
        let _ = send(&mut app, Message::SidebarDragged(333.0));
        let _ = send(&mut app, Message::SidebarDragEnded);
        let _ = send(&mut app, Message::ToggleSidebar);
        let expected = rows(&app);
        assert!(folder_file(state.path()).exists());
        assert!(send(&mut app, Message::CloseRequested), "exits");
        drop(app);

        let app = start(state.path(), &Options::default());
        assert_eq!(app.folder().unwrap().root(), root);
        assert_eq!(rows(&app), expected);
        assert!(app.sidebar_collapsed());
        assert!((app.sidebar_width() - 330.0).abs() < f32::EPSILON);
        assert!(app.notice().is_none());
    }

    #[test]
    fn a_folder_on_the_command_line_wins_over_the_remembered_one() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let (_other_dir, other) = notes();
        let mut app = start(state.path(), &options_for(&root));
        let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
        let _ = send(&mut app, Message::ToggleSidebar);
        drop(app);

        // Another folder: it opens, shown, and becomes the remembered one.
        let app = start(state.path(), &options_for(&other));
        assert_eq!(app.folder().unwrap().root(), other);
        assert!(!app.sidebar_collapsed());
        assert_eq!(
            rows(&app),
            vec!["empty", "sub", "A.pdf", "b.md", "image.png"]
        );
        drop(app);
        let app = start(state.path(), &Options::default());
        assert_eq!(app.folder().unwrap().root(), other);
        drop(app);

        // The same folder again gets its expanded subfolders back.
        let mut app = start(state.path(), &options_for(&other));
        let _ = send(&mut app, Message::ToggleDir(other.join("sub")));
        drop(app);
        let app = start(state.path(), &options_for(&other));
        assert_eq!(rows(&app)[1], "-sub");
    }

    #[test]
    fn a_remembered_folder_that_is_gone_is_not_opened() {
        let state = tempfile::tempdir().unwrap();
        let (dir, root) = notes();
        let mut app = start(state.path(), &options_for(&root));
        let _ = send(&mut app, Message::ToggleSidebar);
        drop(app);
        drop(dir);

        let app = start(state.path(), &Options::default());
        assert!(app.folder().is_none());
        let notice = app.notice().expect("notice");
        assert!(notice.contains("no longer exists"), "{notice}");
        assert!(app.sidebar_collapsed(), "the rest is kept");
    }

    #[test]
    fn a_session_written_by_version_0_1_still_restores_its_document() {
        let state = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let file = docs.path().join("notes.md");
        fs::write(&file, "base").unwrap();
        // session.json exactly as version 0.1 writes it, no folder.json.
        let old = serde_json::json!({
            "format": 1,
            "document": {
                "path": file.to_str().unwrap(),
                "text": "base and unsaved edits\r\n",
                "baseline": session::Fingerprint::of("base").to_string(),
                "view_mode": "editor",
                "cursor": [0, 4]
            }
        });
        fs::write(
            state.path().join(SESSION_FILE),
            serde_json::to_vec_pretty(&old).unwrap(),
        )
        .unwrap();

        let app = start(state.path(), &Options::default());
        let doc = app.markdown().expect("restored");
        assert_eq!(doc.text(), "base and unsaved edits\r\n");
        assert_eq!(doc.path(), Some(file.as_path()));
        assert!(app.is_dirty());
        assert_eq!(app.view_mode(), ViewMode::Editor);
        assert!(app.disk_conflict().is_none());
        assert!(app.notice().is_none());
        assert!(app.folder().is_none());
        assert!(!folder_file(state.path()).exists(), "nothing written");
    }

    #[test]
    fn closing_the_document_keeps_the_folder() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &options_for(&root));
        let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
        type_text(&mut app, "x");
        let _ = send(&mut app, Message::CloseDocument);
        let _ = send(&mut app, Message::DiscardAndContinue);
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(app.folder().is_some());
        assert!(!state.path().join(SESSION_FILE).exists());
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);

        let app = start(state.path(), &Options::default());
        assert!(matches!(app.screen(), Screen::Empty));
        assert_eq!(app.folder().unwrap().root(), root);
    }

    #[test]
    fn a_parked_session_stays_intact_while_the_sidebar_changes() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &Options::default());
        let _ = send(&mut app, Message::New);
        type_text(&mut app, "parked text");
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);
        let before = fs::read(state.path().join(SESSION_FILE)).unwrap();

        let mut app = start(state.path(), &options_for(&root.join("b.md")));
        assert!(app.parked().is_some());
        let _ = send(&mut app, Message::FolderPicked(Some(root.clone())));
        let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
        let _ = send(&mut app, Message::ToggleSidebar);
        let _ = send(&mut app, Message::CloseDocument);
        assert_eq!(fs::read(state.path().join(SESSION_FILE)).unwrap(), before);
        assert!(folder_file(state.path()).exists());
        // Closing does not keep the open document while one is parked, but
        // the folder write is not lost either.
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);

        let app = start(state.path(), &Options::default());
        assert_eq!(app.markdown().unwrap().text(), "parked text");
        assert_eq!(app.folder().unwrap().root(), root);
        assert!(app.sidebar_collapsed());
    }

    #[test]
    fn a_second_instance_does_not_write() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let first = start(state.path(), &Options::default());
        let mut second = start(state.path(), &Options::default());
        let _ = send(&mut second, Message::FolderPicked(Some(root.clone())));
        let _ = send(&mut second, Message::ToggleSidebar);
        assert!(second.folder().is_some());
        assert!(!folder_file(state.path()).exists());
        drop((first, second));
    }

    #[test]
    fn closing_waits_for_a_folder_write_in_flight() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &options_for(&root));

        // A write starts and has not finished when the window closes.
        let write = app.update(Message::ToggleSidebar);
        let close = drive(app.update(Message::CloseRequested), None);
        assert!(!close.exited, "waits for the write");
        let run = drive(write, None);
        let mut exited = false;
        for message in run.messages {
            exited |= send(&mut app, message);
        }
        assert!(exited, "exits once written");
        assert!(folder_file(state.path()).exists());
    }

    #[test]
    fn a_failed_folder_write_shows_an_error() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &Options::default());
        fs::create_dir(folder_file(state.path())).unwrap();
        fs::write(folder_file(state.path()).join("x"), "x").unwrap();
        let _ = send(&mut app, Message::FolderPicked(Some(root)));
        let error = app.error().expect("error");
        assert!(error.starts_with(view::REMEMBER_FAILED), "{error}");
        // An unknown write result changes nothing.
        let _ = send(
            &mut app,
            Message::FolderWritten {
                seq: 99,
                result: Err("x".into()),
            },
        );
    }

    #[test]
    fn corrupt_folder_data_is_reported_with_the_session_notice() {
        let state = tempfile::tempdir().unwrap();
        fs::write(state.path().join(SESSION_FILE), "garbage").unwrap();
        fs::write(folder_file(state.path()), "garbage").unwrap();
        let app = start(state.path(), &Options::default());
        let notice = app.notice().expect("notice");
        assert!(
            notice.contains("Could not restore the last session"),
            "{notice}"
        );
        assert!(notice.contains("Could not restore the folder"), "{notice}");
    }

    #[test]
    fn a_vanished_expanded_folder_is_forgotten() {
        let state = tempfile::tempdir().unwrap();
        let (_dir, root) = notes();
        let mut app = start(state.path(), &options_for(&root));
        let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
        drop(app);
        fs::remove_dir_all(root.join("sub")).unwrap();

        let mut app = start(state.path(), &Options::default());
        assert_eq!(rows(&app), vec!["empty", "A.pdf", "b.md", "image.png"]);
        assert!(send(&mut app, Message::CloseRequested));
        let stored = fs::read_to_string(folder_file(state.path())).unwrap();
        assert!(!stored.contains("sub"), "{stored}");
    }

    #[test]
    fn hot_exit_off_remembers_nothing() {
        let (_dir, root) = notes();
        let platform = Arc::new(FakePlatform::default());
        let (mut app, task) = App::with_services(
            &options_for(&root),
            platform,
            Arc::new(FakeEngine::default()),
            None,
        );
        settle(&mut app, task);
        let _ = send(&mut app, Message::ToggleSidebar);
        assert!(send(&mut app, Message::CloseRequested), "exits at once");
    }
}

/// Runs `app`'s watch subscription (the real watcher must be installed and
/// the folders to watch expanded) and returns its messages, once it has
/// started.
fn start_watch(app: &App) -> std::sync::mpsc::Receiver<Message> {
    use iced::futures::{StreamExt, stream};
    use iced_test::futures::subscription::into_recipes;
    use std::time::Duration;

    let watch = into_recipes(app.subscription()).pop().unwrap();
    let mut events = watch.stream(stream::empty().boxed());
    let (sender, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Some(message) = iced::futures::executor::block_on(events.next()) {
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    let started = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        started,
        Message::FolderWatch(_, WatchEvent::Started)
    ));
    received
}

/// Applies watcher messages to `app` until `done` holds for its rows, for
/// up to five seconds.
fn apply_until(
    app: &mut App,
    received: &std::sync::mpsc::Receiver<Message>,
    done: &dyn Fn(&[String]) -> bool,
) {
    use std::time::{Duration, Instant};

    let end = Instant::now() + Duration::from_secs(5);
    while !done(&rows(app)) {
        let left = end.saturating_duration_since(Instant::now());
        let message = received
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("timed out; rows: {:?}", rows(app)));
        let _ = send(app, message);
    }
}

/// End to end with the real file system watcher: the app's own watch
/// subscription, run against a temp folder, turns files created, renamed
/// and deleted outside the app into tree updates with no user action. The
/// folder is used as the temp dir gives it, not resolved: on macOS that
/// path goes through a symlink (`/var` is `/private/var`), which the
/// watcher's events must still match.
#[test]
fn outside_changes_show_up_through_the_real_watcher() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&options_for(&root));
    app.set_watcher(Arc::new(NotifyBackend));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let received = start_watch(&app);

    touch(&root.join("created.md"), "x");
    apply_until(&mut app, &received, &|rows| {
        rows.contains(&"created.md".to_owned())
    });
    fs::rename(root.join("created.md"), root.join("sub/moved.pdf")).unwrap();
    apply_until(&mut app, &received, &|rows| {
        rows.contains(&"  moved.pdf".to_owned()) && !rows.contains(&"created.md".to_owned())
    });
    fs::remove_file(root.join("sub/moved.pdf")).unwrap();
    fs::create_dir(root.join("new folder")).unwrap();
    apply_until(&mut app, &received, &|rows| {
        !rows.contains(&"  moved.pdf".to_owned()) && rows.contains(&"new folder".to_owned())
    });
}

/// Like [`outside_changes_show_up_through_the_real_watcher`], with the
/// folder opened through a symlink to it, and with a symlinked subfolder
/// (`alias`) whose target (`sub`) is expanded too: both show each change,
/// though the two paths lead to one directory (`FSEvents` keeps one watch
/// for it). The paths the app shows and remembers stay as opened.
#[cfg(unix)]
#[test]
fn outside_changes_show_up_in_a_folder_opened_through_a_symlink() {
    let (dir, real) = notes();
    std::os::unix::fs::symlink("sub", real.join("alias")).unwrap();
    let root = dir.path().join("link to notes");
    std::os::unix::fs::symlink(&real, &root).unwrap();
    let (mut app, _) = app_with(&options_for(&root));
    app.set_watcher(Arc::new(NotifyBackend));
    let _ = send(&mut app, Message::ToggleDir(root.join("sub")));
    let _ = send(&mut app, Message::ToggleDir(root.join("alias")));
    assert_eq!(
        app.folder().unwrap().watched_dirs(),
        vec![root.clone(), root.join("alias"), root.join("sub")]
    );
    let received = start_watch(&app);
    let count = |rows: &[String], row: &str| rows.iter().filter(|r| *r == row).count();

    touch(&root.join("created.md"), "x");
    apply_until(&mut app, &received, &|rows| {
        rows.contains(&"created.md".to_owned())
    });
    fs::rename(root.join("created.md"), root.join("sub/moved.pdf")).unwrap();
    apply_until(&mut app, &received, &|rows| {
        count(rows, "  moved.pdf") == 2 && !rows.contains(&"created.md".to_owned())
    });
    fs::remove_file(root.join("alias/moved.pdf")).unwrap();
    apply_until(&mut app, &received, &|rows| count(rows, "  moved.pdf") == 0);

    let folder = app.folder().unwrap();
    assert_eq!(folder.root(), root);
    assert!(folder.expanded().any(|path| path == root.join("alias")));
}
