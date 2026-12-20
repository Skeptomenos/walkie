use crate::{focus, indicator::SIZE};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen, NSWorkspace};
use rune::OverlayPlacement;

const GAP: f32 = 8.;

fn layout(
    screen: f32,
    top: f32,
    left: f32,
    height: f32,
    menu: Option<f32>,
    width: f32,
) -> (OverlayPlacement, bool) {
    let right = left - GAP;
    let dock = height >= SIZE.1 && menu.is_some_and(|end| end + GAP + width <= right);
    let (x, y) = if dock {
        (right - SIZE.0, ((height - SIZE.1) / 2.).floor())
    } else {
        ((screen - SIZE.0) / 2., top.max(height) + GAP)
    };
    (
        OverlayPlacement::Rect {
            x,
            y,
            width: SIZE.0,
            height: SIZE.1,
        },
        dock,
    )
}

pub fn position(width: f32) -> Option<(OverlayPlacement, bool)> {
    let screens = NSScreen::screens(MainThreadMarker::new()?);
    let mouse = NSEvent::mouseLocation();
    for i in 0..screens.count() {
        let screen = screens.objectAtIndex(i);
        let f = screen.frame();
        let x = mouse.x - f.origin.x;
        let y = mouse.y - f.origin.y;
        if x < 0. || x >= f.size.width || y < 0. || y >= f.size.height {
            continue;
        }
        let visible = screen.visibleFrame();
        let top = f.origin.y + f.size.height - visible.origin.y - visible.size.height;
        let area = if objc2::available!(macos = 12.0) {
            screen.auxiliaryTopLeftArea()
        } else {
            Default::default()
        };
        // AX menu positions are global and refer to the primary menu bar.
        let menu = if i == 0 && area.size.height >= f64::from(SIZE.1) {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|app| focus::menu_end(app.processIdentifier()).ok())
        } else {
            None
        };
        return Some(layout(
            f.size.width as f32,
            top as f32,
            area.size.width as f32,
            area.size.height as f32,
            menu,
            width,
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_clearance_accounts_for_each_style() {
        let place = |menu, width| layout(1800., 39., 790., 38., menu, width);
        let (OverlayPlacement::Rect { x, y, .. }, true) = place(Some(419.), 208.) else {
            panic!()
        };
        assert_eq!((x + SIZE.0, y), (782., 5.));
        assert!(place(Some(600.), 162.).1);
        for menu in [Some(600.), None] {
            let (OverlayPlacement::Rect { x, y, .. }, false) = place(menu, 208.) else {
                panic!()
            };
            assert_eq!((x, y), (750., 47.));
        }
        assert!(!layout(1920., 24., 0., 0., Some(300.), 162.).1);
    }
}
