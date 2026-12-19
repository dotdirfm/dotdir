use super::{DotDir, Duration, Instant, Workspace};
use gpui_kit::{Focusable, TestAppContext, point, px};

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
    let (app, cx) = cx.add_window_view(|w, cx| {
        gpui_kit::init(cx);
        crate::commands::bind(cx, &profile.join("keybindings.json"));
        let workspace = Workspace::load(profile.join("settings.json"), cx);
        let mut session = workspace.startup_sessions().remove(0);
        session.open_initial_path(root.clone());
        DotDir::new(workspace, session, None, w, cx)
    });
    let wait = |cx: &mut gpui_kit::VisualTestContext, ready: fn(&DotDir) -> bool| {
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
        assert!(d.input.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(d.path.local().unwrap(), root.join("sample.txt"));
    });
    let close = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    cx.simulate_keystrokes(close);
    wait(cx, |a| a.directory(a.active).is_some());
    cx.simulate_keystrokes("up f4");
    wait(cx, |a| a.active_document().is_some());
    cx.update(|w, cx| {
        let a = app.read(cx);
        let d = &a.documents[&a.active_document().unwrap()];
        assert!(!d.readonly);
        assert_eq!(d.path.local().unwrap(), root.join("other.txt"));
        assert!(d.input.read(cx).focus_handle(cx).is_focused(w));
    });
    cx.simulate_keystrokes(close);
    wait(cx, |a| a.directory(a.active).is_some());
    let command = |id: &str| crate::commands::RunCommand { id: id.into() };
    cx.dispatch_action(command("ssh-connect"));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&crate::tr!("dialogs-render-modal-cancel"));
    cx.run_until_parked();
    cx.update(|w, cx| assert!(app.read(cx).focus.is_focused(w)));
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
