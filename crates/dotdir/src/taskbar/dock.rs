use super::{Jobs, Progress};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBox, NSBoxType, NSColor, NSImageView, NSTitlePosition, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::{cell::RefCell, collections::HashMap, time::Instant};

struct Dock {
    windows: HashMap<u64, Jobs>,
    start: Instant,
    last: (Option<Progress>, u8),
}

thread_local! {
    static DOCK: RefCell<Dock> = RefCell::new(Dock {
        windows: HashMap::new(), start: Instant::now(), last: (None, 0)
    });
}

pub(crate) fn active() -> bool {
    #[cfg(test)]
    if MainThreadMarker::new().is_none() {
        return true;
    }
    NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).isActive()
}

pub(crate) fn update(id: u64, jobs: Option<Jobs>) {
    #[cfg(test)]
    if MainThreadMarker::new().is_none() {
        return;
    }
    let frame = DOCK.with_borrow_mut(|dock| {
        if let Some(jobs) = jobs.filter(|j| j.busy || j.failed) {
            dock.windows.insert(id, jobs);
        } else {
            dock.windows.remove(&id);
        }
        let progress = dock
            .windows
            .values()
            .copied()
            .fold(Jobs::default(), Jobs::merge)
            .progress();
        // Only animate unknown totals, at ten frames per second.
        let phase = if progress == Some(Progress::Running(None)) {
            ((dock.start.elapsed().as_millis() / 100) % 24) as u8
        } else {
            0
        };
        let frame = (progress, phase);
        (std::mem::replace(&mut dock.last, frame) != frame).then_some(frame)
    });
    if let Some((progress, phase)) = frame {
        draw(progress, phase);
    }
}

fn rounded(parent: &NSView, frame: NSRect, color: &NSColor, mtm: MainThreadMarker) {
    let view = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    view.setBoxType(NSBoxType::Custom);
    view.setTitlePosition(NSTitlePosition::NoTitle);
    view.setBorderWidth(0.);
    view.setCornerRadius(frame.size.height.min(frame.size.width) / 2.);
    view.setFillColor(color);
    parent.addSubview(&view);
}

fn draw(progress: Option<Progress>, phase: u8) {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    let tile = app.dockTile();
    if let Some(progress) = progress {
        let size = tile.size();
        let root = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            NSRect::new(NSPoint::new(0., 0.), size),
        );
        root.setImage(app.applicationIconImage().as_deref());
        let width = size.width * 0.68;
        let height = size.height * 0.065;
        let rect = |offset: f64, length: f64| {
            NSRect::new(
                NSPoint::new((size.width - width) / 2. + offset, size.height * 0.21),
                NSSize::new(length, height),
            )
        };
        rounded(
            &root,
            rect(0., width),
            &NSColor::colorWithWhite_alpha(0.35, 1.),
            mtm,
        );
        let (color, value) = match progress {
            Progress::Running(n) => (NSColor::systemGreenColor(), n),
            Progress::Warning(n) => (NSColor::systemYellowColor(), Some(n)),
            Progress::Error(n) => (NSColor::systemRedColor(), Some(n)),
        };
        let fill = match value {
            Some(n) => rect(0., (width * f64::from(n) / 100.).max(height)),
            None => rect(
                width * 0.72 * f64::from(phase.abs_diff(12)) / 12.,
                width * 0.28,
            ),
        };
        rounded(&root, fill, &color, mtm);
        // Draw the badge in the tile so it also appears when system
        // notification badges are disabled. Leave the OS badge untouched.
        if matches!(progress, Progress::Error(_)) {
            let d = size.width * 0.34;
            let x = size.width - d;
            let y = size.height - d;
            let badge = |left: f64, bottom: f64, w: f64, h: f64| {
                NSRect::new(
                    NSPoint::new(x + left * d, y + bottom * d),
                    NSSize::new(w * d, h * d),
                )
            };
            rounded(&root, badge(0., 0., 1., 1.), &color, mtm);
            let white = NSColor::whiteColor();
            rounded(&root, badge(0.43, 0.39, 0.14, 0.43), &white, mtm);
            rounded(&root, badge(0.43, 0.17, 0.14, 0.14), &white, mtm);
        }
        tile.setContentView(Some(&root));
    } else {
        tile.setContentView(None);
    }
    tile.display();
}
