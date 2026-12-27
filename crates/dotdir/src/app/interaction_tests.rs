use super::{DotDir, Duration, Instant, Workspace};
use gpui_kit::{Focusable, TestAppContext, point, px};

#[track_caller]
fn wait_for(
    app: &gpui_kit::Entity<DotDir>,
    cx: &mut gpui_kit::VisualTestContext,
    ready: fn(&DotDir) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        if cx.update(|_, cx| ready(app.read(cx))) {
            break;
        }
        assert!(Instant::now() < deadline, "interaction timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui_kit::test]
#[ignore = "isolated process locale required"]
fn interaction_split(cx: &mut TestAppContext) {
    dotdir_i18n::initialize(&std::env::var("DOTDIR_LOCALE").unwrap_or_else(|_| "en".into()));
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path();
    if std::env::var_os("DOTDIR_TEST_BREAK_F3").is_some() {
        std::fs::write(
            profile.join("keybindings.json"),
            r#"[{"key":"f3","command":"edit"}]"#,
        )
        .unwrap();
    }
    let files = tempfile::tempdir().unwrap();
    let root = files.path().canonicalize().unwrap();
    std::fs::write(root.join("sample.txt"), "sample").unwrap();
    std::fs::write(root.join("other.txt"), "other").unwrap();
    let history = crate::local_history::Store::new(&profile.join("settings.json"));
    assert!(
        history
            .save(
                &root.join("sample.txt"),
                Some(crate::document::ContentHash::new(b"sample")),
                b"new sample",
                "new sample",
                Default::default(),
                &[]
            )
            .unwrap()
            .is_none()
    );
    let (app, cx) = cx.add_window_view(|w, cx| {
        gpui_kit::init(cx);
        crate::commands::bind(cx, &profile.join("keybindings.json"));
        let workspace = Workspace::load(profile.join("settings.json"), cx);
        let mut session = workspace.startup_sessions().remove(0);
        session.open_initial_path(root.clone());
        DotDir::new(workspace, session, None, w, cx)
    });
    let wait = |cx: &mut gpui_kit::VisualTestContext, ready: fn(&DotDir) -> bool| {
        wait_for(&app, cx, ready)
    };
    wait(cx, |a| {
        (0..2).all(|i| a.directory(i).is_some_and(|d| d.entries.len() == 3))
    });
    let right = cx.update(|w, _| point(w.viewport_size().width * 0.75, px(160.)));
    cx.simulate_click(right, Default::default());
    cx.update(|_, cx| assert_eq!(app.read(cx).active, 1));
    cx.simulate_keystrokes("end tab end f3");
    wait(cx, |a| a.active_document().is_some());
    cx.update(|w, cx| {
        let a = app.read(cx);
        let d = &a.documents[&a.active_document().unwrap()];
        assert!(d.readonly, "F3 must open a read-only document");
        assert_eq!(a.maximized_pane(), Some(0));
        assert!(d.input.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(d.path.local().unwrap(), root.join("sample.txt"));
    });
    let close = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    assert!(cx.debug_bounds("file-pane-1").is_none());
    let viewer_width = cx.debug_bounds("file-pane-0").unwrap().size.width;
    cx.simulate_keystrokes("escape");
    wait(cx, |a| {
        a.directory(0).is_some() && a.maximized_pane().is_none()
    });
    assert!(cx.debug_bounds("file-pane-1").is_some());
    cx.simulate_keystrokes("up f4");
    wait(cx, |a| a.active_document().is_some());
    cx.update(|w, cx| {
        let a = app.read(cx);
        let d = &a.documents[&a.active_document().unwrap()];
        assert!(!d.readonly);
        assert_eq!(d.path.local().unwrap(), root.join("other.txt"));
        assert!(d.input.read(cx).focus_handle(cx).is_focused(w));
    });
    assert!(cx.debug_bounds("file-pane-1").is_none());
    let full = cx.debug_bounds("file-pane-0").unwrap();
    assert_eq!(full.size.width, viewer_width);
    cx.update(|w, cx| {
        let a = app.read(cx);
        assert_eq!(a.maximized_pane(), Some(0));
        assert_eq!(
            full.size.width,
            w.viewport_size().width - px(2. * crate::model::PANEL_MARGIN)
        );
    });
    cx.simulate_keystrokes("ctrl-tab");
    wait(cx, |a| a.maximized_pane().is_none() && a.active == 1);
    cx.simulate_keystrokes("tab");
    wait(cx, |a| a.active_document().is_some());
    // The toolbar chooser must fit in every locale and only change the draft.
    let command = |id: &str| crate::commands::RunCommand { id: id.into() };
    cx.dispatch_action(command("customize-toolbar"));
    cx.run_until_parked();
    let row = cx.debug_bounds("toolbar-display").unwrap();
    cx.simulate_click(
        point(row.right() - px(16.), row.center().y),
        Default::default(),
    );
    wait(cx, |a| a.modal_dropdown_open == Some("toolbar-display"));
    cx.simulate_keystrokes("up enter");
    wait(cx, |a| a.modal_dropdown_open.is_none());
    cx.update(|_, cx| {
        let a = app.read(cx);
        let Some(super::Modal::Toolbar(draft)) = &a.modal else {
            panic!("choosing a display mode must leave customization open");
        };
        assert_eq!(draft.scope, "Editor");
        assert_eq!(
            draft.settings.display,
            crate::toolbar_layout::Display::Hidden
        );
        assert!(a.settings.toolbar.visible());
    });
    cx.simulate_keystrokes("escape");
    wait(cx, |a| !a.has_dialog() && a.settings.toolbar.visible());
    cx.simulate_keystrokes(close);
    wait(cx, |a| a.directory(a.active).is_some());
    cx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.update_shared_settings(|s| s.full_width_editor = false, cx)
                .unwrap()
        })
    });
    for key in ["f3", "f4"] {
        cx.simulate_keystrokes(key);
        wait(cx, |a| a.active_document().is_some());
        cx.update(|_, cx| assert_eq!(app.read(cx).maximized_pane(), None));
        assert!(cx.debug_bounds("file-pane-1").is_some());
        cx.simulate_keystrokes(close);
        wait(cx, |a| a.directory(a.active).is_some());
    }
    cx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.update_shared_settings(|s| s.full_width_editor = true, cx)
                .unwrap()
        })
    });
    cx.simulate_keystrokes("f4");
    wait(cx, |a| a.maximized_pane() == Some(0));
    cx.simulate_keystrokes("escape");
    wait(cx, |a| {
        a.directory(0).is_some() && a.maximized_pane().is_none()
    });
    cx.dispatch_action(command("ssh-connect"));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&crate::tr!("dialogs-render-modal-cancel"));
    cx.run_until_parked();
    cx.update(|w, cx| assert!(app.read(cx).focus.is_focused(w)));
    cx.dispatch_action(command("quick-view"));
    wait(cx, |a| a.pane_document(1).is_some());
    let preview = cx.update(|w, cx| {
        let a = app.read(cx);
        assert_eq!(a.active, 0);
        assert!(a.focus.is_focused(w));
        assert_eq!(
            a.documents[&a.pane_document(1).unwrap()]
                .path
                .local()
                .unwrap(),
            root.join("other.txt")
        );
        a.panes[1].tabs.len()
    });
    cx.simulate_keystrokes("down");
    wait(cx, |a| {
        a.pane_document(1)
            .is_some_and(|id| a.documents[&id].path.label() == "sample.txt")
    });
    cx.update(|w, cx| {
        let a = app.read(cx);
        assert_eq!(a.panes[1].tabs.len(), preview);
        assert!(a.focus.is_focused(w));
    });
    cx.simulate_keystrokes("tab");
    cx.simulate_keystrokes(close);
    wait(cx, |a| a.directory(1).is_some());
    cx.update(|w, cx| app.update(cx, |a, cx| a.focus_pane(0, w, cx)));
    cx.dispatch_action(command("history-browse"));
    wait(
        cx,
        |a| matches!(&a.modal,Some(super::Modal::Timeline(page)) if page.has_snapshots()),
    );
    cx.simulate_keystrokes("down r");
    wait(cx, |a| a.active_document().is_some());
    cx.update(|w, cx| {
        let a = app.read(cx);
        let doc = &a.documents[&a.active_document().unwrap()];
        assert!(doc.edited && !doc.readonly && doc.untitled.is_some());
        assert!(doc.input.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(doc.input.read(cx).text().to_string(), "sample");
        assert_eq!(
            std::fs::read_to_string(root.join("sample.txt")).unwrap(),
            "new sample"
        );
    });
    cx.update(|w, cx| app.update(cx, |a, cx| a.set_tab(0, 0, w, cx)));
    let mount = cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            let mount = remote_fixture::install(&mut a.filesystems, Default::default());
            a.open_panel_location(0, super::Location::Provider(mount.clone()), true, w, cx);
            mount
        })
    });
    wait(cx, |a| a.directory(0).is_some_and(|d| d.entries.len() >= 4));
    // Exercise the actual command and localized management buttons without
    // initiating a connection to the network.
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            a.settings.remote_connections.push(
                serde_json::from_str(r#"{"protocol":"sftp","name":"mount","host":"fixture"}"#)
                    .unwrap(),
            );
            a.run("ssh-forward", w, cx);
            assert!(a.has_dialog());
            a.dialog_input.update(cx, |input, cx| {
                input.set_value(format!("{}:3000", addr.port()), w, cx)
            });
            a.accept_modal(w, cx);
            assert!(a.ssh_forward.is_some());
        })
    });
    for answer in [
        crate::tr!("ssh-forward-retry"),
        crate::tr!("ssh-forward-stop"),
    ] {
        assert!(std::net::TcpListener::bind(addr).is_err());
        cx.dispatch_action(command("ssh-forward"));
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(&answer);
        cx.run_until_parked();
    }
    assert!(std::net::TcpListener::bind(addr).is_ok());
    let (listing, selected) = cx.update(|_, cx| {
        app.update(cx, |a, _| {
            let dir = a.directory_mut(0).unwrap();
            dir.cursor = dir.entries.len() - 1;
            (dir.id, dir.entries[dir.cursor].path.clone())
        })
    });
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            a.show_modal(super::Modal::Search, w, cx);
            a.search_content
                .update(cx, |s, cx| s.set_value("find", w, cx));

            a.begin_search(w, cx);
            assert!(!a.has_dialog(), "search validation failed");
        })
    });
    wait(cx, |a| {
        let p = &a.panes[1];
        matches!(
            &p.tabs[p.active].content,
            super::TabContent::References(page) if page.result_count() == 2
        )
    });
    cx.update(|w, cx| app.update(cx, |a, cx| a.focus_pane(1, w, cx)));
    for (key, readonly) in [("f3", true), ("f4", false)] {
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).active, 1));
        cx.simulate_keystrokes(key);
        wait(cx, |a| a.pane_document(0).is_some());
        cx.update(|_, cx| {
            let a = app.read(cx);
            let d = &a.documents[&a.pane_document(0).unwrap()];
            assert_eq!(d.readonly, readonly);
            assert!(matches!(
                &d.path,
                super::Location::Provider(p) if p.mount_root() == Some(mount.clone())
            ));
            assert_eq!(d.input.read(cx).selection_offsets()[0].1, 2);
        });
        cx.update(|w, cx| app.update(cx, |a, cx| a.focus_pane(1, w, cx)));
    }
    let draft = cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            let id = a.pane_document(0).unwrap();
            a.documents[&id]
                .input
                .update(cx, |editor, cx| editor.insert("draft ", w, cx));
            assert!(a.filesystems.reset_mount(&mount));
            a.filesystems.install_test_connection(
                &mount,
                dotdir_remote::Connection(std::sync::Arc::new(remote_fixture::Tree::default())),
            );
            a.reload(listing);
            id
        })
    });
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            let index = a.panes[0]
                .tabs
                .iter()
                .position(|t| t.id() == listing)
                .unwrap();
            a.set_tab(0, index, w, cx);
        })
    });
    wait(cx, |a| a.directory(0).is_some_and(|d| !d.loading));
    cx.update(|_, cx| {
        let a = app.read(cx);
        let d = a.directory(0).unwrap();
        assert!(d.error.is_none());
        assert_eq!(d.entries[d.cursor].path, selected);
        let doc = &a.documents[&draft];
        assert!(doc.dirty());
        assert_eq!(doc.input.read(cx).text().to_string(), "x\ndraft find");
    });
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            a.set_tab(1, 0, w, cx);
            a.set_tab(0, 0, w, cx)
        })
    });
    cx.dispatch_action(command("compare-panels"));
    wait(cx, |a| {
        let pane = &a.panes[a.active];
        matches!(
            pane.tabs[pane.active].content,
            super::TabContent::GitDiff(_)
        )
    });
}

#[gpui_kit::test]
#[ignore = "isolated process locale required"]
fn interaction_split_editor_layout(cx: &mut TestAppContext) {
    dotdir_i18n::initialize(&std::env::var("DOTDIR_LOCALE").unwrap_or_else(|_| "en".into()));
    let profile = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let root = files.path().canonicalize().unwrap();
    std::fs::write(root.join("a.txt"), "target").unwrap();
    std::fs::write(root.join("b.txt"), "source").unwrap();
    let (app, cx) = cx.add_window_view(|w, cx| {
        gpui_kit::init(cx);
        crate::commands::bind(cx, &profile.path().join("keybindings.json"));
        let workspace = Workspace::load(profile.path().join("settings.json"), cx);
        let mut session = workspace.startup_sessions().remove(0);
        session.open_initial_path(root.clone());
        DotDir::new(workspace, session, None, w, cx)
    });
    let wait = |cx: &mut gpui_kit::VisualTestContext, ready: fn(&DotDir) -> bool| {
        wait_for(&app, cx, ready)
    };
    wait(cx, |a| {
        (0..2).all(|p| a.directory(p).is_some_and(|d| d.entries.len() == 3))
    });
    let close = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    cx.simulate_keystrokes(close);
    wait(cx, |a| {
        matches!(
            a.panes[0].tabs[0].content,
            super::TabContent::Welcome { .. }
        )
    });
    let reopen = cx.debug_bounds("welcome-reopen-0").unwrap();
    cx.simulate_click(reopen.center(), Default::default());
    wait(cx, |a| a.directory(0).is_some_and(|d| d.entries.len() == 3));
    let opposite = cx.update(|_, cx| {
        app.update(cx, |a, _| {
            assert_eq!(a.panes[0].tabs.len(), 1);
            assert_eq!(a.pane_location(0).local().unwrap(), root);
            a.settings.panel_split = 0.41;
            a.panes[0].tabs[0].id()
        })
    });
    // A saved binary presentation takes a different path when its pinned
    // viewer is reopened. Both paths should enter the same F3 layout.
    cx.update(|_, cx| {
        app.update(cx, |a, _| {
            a.settings
                .viewer_presentations
                .insert(".txt".into(), super::ViewerPresentation::Dump);
        })
    });
    cx.simulate_keystrokes("tab end f3");
    wait(cx, |a| {
        a.active_hex().is_some() && a.maximized_pane() == Some(1)
    });
    cx.dispatch_action(crate::commands::RunCommand {
        id: "keep-preview".into(),
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    wait(cx, |a| {
        a.directory(1).is_some() && a.maximized_pane().is_none()
    });
    cx.update(|_, cx| assert_eq!(app.read(cx).panes[1].tabs.len(), 2));
    cx.simulate_keystrokes("f3");
    wait(cx, |a| {
        a.active_hex().is_some() && a.maximized_pane() == Some(1)
    });
    cx.update(|_, cx| assert_eq!(app.read(cx).panes[1].tabs.len(), 2));
    cx.simulate_keystrokes(close);
    wait(cx, |a| {
        a.directory(1).is_some() && a.maximized_pane().is_none()
    });
    cx.simulate_keystrokes("f4");
    wait(cx, |a| a.maximized_pane() == Some(1));
    assert!(cx.debug_bounds("file-pane-0").is_none());
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            a.open_definition_preview(1, root.join("a.txt").into(), None, w, cx);
        })
    });
    wait(cx, |a| {
        a.active_document()
            .is_some_and(|id| a.documents[&id].path.label() == "a.txt")
    });
    cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            assert_eq!(a.maximized_pane(), Some(1));
            assert_eq!(a.panes[1].tabs.len(), 3);
            assert!(!a.panes[1].tabs[1].preview);
            assert!(a.panes[1].tabs[2].preview);
            a.show_modal(super::Modal::Search, w, cx);
            a.search_content
                .update(cx, |s, cx| s.set_value("target", w, cx));
            a.begin_search(w, cx);
        })
    });
    wait(cx, |a| {
        let p = &a.panes[0];
        matches!(&p.tabs[p.active].content,super::TabContent::References(page) if page.result_count()==1)
    });
    cx.update(|w, cx| {
        app.update(cx, |a, _| {
            let [left, right] = a.pane_widths(w);
            assert!(left < right);
            a.resize_panel_split(0.37);
            assert_eq!(a.settings.panel_split, 0.41);
        })
    });
    cx.simulate_keystrokes("escape");
    wait(cx, |a| a.maximized_pane() == Some(1));
    let edited = cx.update(|w, cx| {
        app.update(cx, |a, cx| {
            let id = a.active_document().unwrap();
            a.documents[&id]
                .input
                .update(cx, |s, cx| s.insert("draft ", w, cx));
            id
        })
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    wait(cx, |a| {
        a.maximized_pane().is_none() && a.directory(1).is_some()
    });
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.panes[0].tabs.len(), 1);
        assert_eq!(a.panes[0].tabs[0].id(), opposite);
        assert_eq!(a.directory(1).unwrap().focused().unwrap().name, "b.txt");
        assert!(a.documents[&edited].dirty());
        assert_eq!(a.settings.panel_split, 0.41);
    });
}

#[gpui_kit::test]
#[ignore = "isolated process locale required"]
fn interaction_split_breadcrumbs(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, ScrollDelta, ScrollEvent};
    dotdir_i18n::initialize(&std::env::var("DOTDIR_LOCALE").unwrap_or_else(|_| "en".into()));
    let profile = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let root=files.path().join("many-levels-of-parent-folders/another-long-directory-name/a-third-long-directory-name/another-ancestor/last-visible-folder");
    std::fs::create_dir_all(&root).unwrap();
    let (app, cx) = cx.add_window_view(|w, cx| {
        gpui_kit::init(cx);
        crate::commands::bind(cx, &profile.path().join("keybindings.json"));
        let workspace = Workspace::load(profile.path().join("settings.json"), cx);
        let mut session = workspace.startup_sessions().remove(0);
        session.open_initial_path(root.clone());
        DotDir::new(workspace, session, None, w, cx)
    });
    cx.run_until_parked();
    let scroll = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            app.read(cx).breadcrumb_scrolls[0]
                .borrow()
                .scroll
                .handle
                .clone()
        })
    };
    let original = scroll(cx);
    assert!(original.max_offset().x > px(0.));
    assert!((original.offset().x + original.max_offset().x).abs() < px(1.));
    cx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.settings.panel_split = 0.31;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let handle = scroll(cx);
    assert!(handle.bounds().size.width < original.bounds().size.width);
    assert!((handle.offset().x + handle.max_offset().x).abs() < px(1.));
    let pos = point(
        handle.bounds().right() - px(25.),
        handle.bounds().center().y,
    );
    cx.simulate_mouse_move(pos, None, Default::default());
    cx.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Pixels(point(px(20.), px(0.))),
        ..Default::default()
    });
    let manual = handle.offset().x;
    assert!(manual > -handle.max_offset().x + px(1.));
    cx.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    let menu = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| app.read(cx).breadcrumb_scrolls[0].borrow().menu.is_some())
    };
    assert!(menu(cx));
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Default::default());
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(handle.offset().x, manual);
    cx.simulate_keystrokes("escape");
    assert!(!menu(cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(handle.offset().x, manual);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(
            !app.read(cx).breadcrumb_scrolls[0]
                .borrow()
                .scroll
                .manually_scrolled
        )
    });

    // The shared tab animation uses wall time. Drive frames until it settles.
    let deadline = Instant::now() + Duration::from_secs(2);
    while (handle.offset().x + handle.max_offset().x).abs() >= px(1.) {
        assert!(
            Instant::now() < deadline,
            "breadcrumb did not return to the end"
        );
        std::thread::sleep(Duration::from_millis(16));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    cx.simulate_mouse_move(pos, None, Default::default());
    cx.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    cx.simulate_keystrokes("down down down enter");
    cx.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()),
            Some(root.display().to_string())
        )
    });
}

pub(super) mod remote_fixture {
    use super::super::{CancelToken, Filesystems, ProviderPath};
    use anyhow::Result;
    use dotdir_remote::*;
    use std::sync::Arc;
    #[derive(Default)]
    pub struct Tree {
        pub cancel_on_read: bool,
        pub large: bool,
        pub reset_on_list: Option<Box<dyn Fn() + Send + Sync>>,
    }
    pub fn install(fs: &mut Filesystems, tree: Tree) -> ProviderPath {
        fs.set_remote_profiles(
            &[Profile {
                protocol: "sftp".into(),
                name: "mount".into(),
                fields: Default::default(),
                credential_id: None,
            }],
            std::path::Path::new("settings.json"),
        );
        let path = ProviderPath::root("sftp").child("mount".into());
        fs.install_test_connection(&path, Connection(Arc::new(tree)));
        path
    }
    impl EditTarget for Tree {
        fn save(&self, _: Vec<u8>, _: &CancelToken) -> Result<Arc<dyn EditTarget>> {
            unreachable!()
        }
    }
    impl Backend for Tree {
        fn upload_publication(&self) -> UploadPublication {
            UploadPublication::VersionCheckThenRename
        }
        fn entries(&self, path: &str, _: &CancelToken) -> Result<Vec<Entry>> {
            if let Some(reset) = &self.reset_on_list {
                reset()
            }
            let entry = |name: &str, directory| Entry {
                name: name.into(),
                directory,
                size: 6,
                modified_ms: 0,
            };
            Ok(match path {
                "" => ["offline", "large", "一", "二"]
                    .map(|n| entry(n, true))
                    .to_vec(),
                "一" | "二" => vec![entry("same.txt", false)],
                "large" if !self.large => vec![],
                "large" => (0..10000)
                    .map(|i| entry(&format!("{i}.dat"), false))
                    .collect(),
                "offline" => anyhow::bail!("connection lost"),
                _ => unreachable!("{path}"),
            })
        }
        fn open(&self, path: &str, cancel: &CancelToken) -> Result<RemoteFile> {
            if self.cancel_on_read {
                cancel.cancel()
            }
            if !path.ends_with("/same.txt") {
                anyhow::bail!("permission denied")
            }
            Ok(RemoteFile {
                size: 6,
                reader: Box::new(std::io::Cursor::new(b"x\nfind")),
            })
        }
        fn open_document(
            &self,
            path: &str,
            cancel: &CancelToken,
        ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
            Ok((self.open(path, cancel)?, Some(Arc::new(Tree::default()))))
        }
        fn create_dir(&self, _: &str, _: &CancelToken) -> Result<()> {
            unreachable!()
        }
        fn remove(&self, _: &str, _: &ObjectVersion, _: &CancelToken) -> Result<()> {
            unreachable!()
        }
    }
}
