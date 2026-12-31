//! macOS window chrome helpers.

/// Vertical center (points from the top of the window) and right edge of the
/// traffic-light buttons, read from AppKit so the custom top bar lines up
/// exactly on every macOS version. `Some(None)` in full screen: the buttons
/// then live in a separate title-bar window that slides in from the top, and
/// their position says nothing about ours.
pub fn traffic_lights(frame: &eframe::Frame) -> Option<Option<(f32, f32)>> {
    use objc2_app_kit::{NSView, NSWindowButton};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = frame.window_handle().ok()?;
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return None };
    // SAFETY: winit hands out a valid NSView for the lifetime of the window,
    // and eframe calls us on the main thread.
    let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
    let window = view.window()?;
    let content = window.contentView()?;
    let height = content.frame().size.height;
    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let zoom = window.standardWindowButton(NSWindowButton::ZoomButton)?;
    if close.window().as_deref().map(std::ptr::from_ref) != Some(std::ptr::from_ref(&*window)) {
        return Some(None);
    }
    let c = close.convertRect_toView(close.bounds(), None);
    let z = zoom.convertRect_toView(zoom.bounds(), None);
    let center_from_top = height - (c.origin.y + c.size.height / 2.0);
    Some(Some((center_from_top as f32, (z.origin.x + z.size.width) as f32)))
}

/// Replaces the Dock tile image (PNG bytes). Must run on the main thread.
pub fn set_dock_icon(png: &[u8]) {
    use objc2::MainThreadMarker;
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let data = NSData::with_bytes(png);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else { return };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

/// Whether the app has Full Disk Access. macOS has no API to ask for it or
/// to check it: reading a file that only Full Disk Access opens is the usual
/// test, and it never brings up a prompt.
pub fn has_full_disk_access() -> bool {
    std::fs::File::open("/Library/Application Support/com.apple.TCC/TCC.db").is_ok()
}

/// Opens System Settings on Privacy & Security → Full Disk Access.
pub fn open_full_disk_access_settings() {
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").spawn();
}

/// Updates winit's existing AppKit app menu without replacing its selectors,
/// key equivalents, separators or Services submenu. Call only at app startup
/// (after winit initialized its menu) and on an application-language change.
/// The six bits confirm the actual titles were applied, for hosted native QA.
pub fn localize_main_menu(code: &str) -> u8 {
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return 0 };
    let app = NSApplication::sharedApplication(mtm);
    let Some(menu) = app.mainMenu().and_then(|m| m.itemAtIndex(0)).and_then(|item| item.submenu()) else { return 0 };
    let services = app.servicesMenu();
    let titles = super::menu_labels::titles(code);
    let mut found = 0;
    for i in 0..menu.numberOfItems() {
        let Some(item) = menu.itemAtIndex(i) else { continue };
        let action = item.action();
        let index = if action == Some(sel!(orderFrontStandardAboutPanel:)) { Some(0) }
        else if action == Some(sel!(hide:)) { Some(2) }
        else if action == Some(sel!(hideOtherApplications:)) { Some(3) }
        else if action == Some(sel!(unhideAllApplications:)) { Some(4) }
        else if action == Some(sel!(terminate:)) { Some(5) }
        else if let (Some(submenu), Some(registered)) = (item.submenu(), services.as_ref()) {
            if std::ptr::eq(&*submenu, &**registered) {
                submenu.setTitle(&NSString::from_str(titles[1]));
                Some(1)
            } else { None }
        } else { None };
        let Some(index) = index else { continue };
        let shortcut = item.keyEquivalent();
        let modifiers = item.keyEquivalentModifierMask();
        let title = NSString::from_str(titles[index]);
        item.setTitle(&title);
        if item.title().to_string() == titles[index]
            && item.action() == action
            && item.keyEquivalent().to_string() == shortcut.to_string()
            && item.keyEquivalentModifierMask() == modifiers
        {
            found |= 1 << index;
        }
    }
    found
}

/// An opt-in, demo-only hosted test of the actual winit-created app menu.
/// Exit before any disk or other initialization; no real file scan or settings
/// write. Production launches never set the QA variable.
pub fn verify_menu_if_requested(language: &str) {
    if !crate::scan::demo::enabled() { return; }
    let Some(path) = std::env::var_os("SQD_NATIVE_MENU_REPORT") else { return };
    let mut report = String::new();
    let mut success = true;
    for code in [language, "en", "ru", "fr", language] {
        let mask = localize_main_menu(code);
        success &= mask == 0b11_1111;
        report.push_str(&format!("{code}: {mask:06b} {}\n", super::menu_labels::titles(code).join(" | ")));
    }
    success &= std::fs::write(path, report).is_ok();
    std::process::exit(if success { 0 } else { 1 });
}
