//! Native window materials.
//!
//! macOS gets an overlay titlebar with the sidebar rendered on a vibrancy
//! material. Other platforms keep their stock chrome — the frontend mirrors
//! this split via the `data-platform` attribute.

#[cfg(target_os = "macos")]
pub fn configure(window: &tauri::WebviewWindow) {
    use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

    // `Sidebar` is the material Finder and Mail use for their source lists.
    // Failure here is not fatal: the window still works, it is just opaque,
    // so log rather than panic.
    if let Err(err) = apply_vibrancy(
        window,
        NSVisualEffectMaterial::Sidebar,
        Some(NSVisualEffectState::Active),
        None,
    ) {
        eprintln!("vibrancy unavailable, falling back to opaque window: {err}");
    }
}

#[cfg(not(target_os = "macos"))]
pub fn configure(_window: &tauri::WebviewWindow) {}

#[cfg(test)]
mod tests {
    /// The window has no title bar of its own on macOS, so the toolbar's
    /// `data-tauri-drag-region` is the only way to move it — and that region is
    /// inert without this permission, which `core:default` does not grant. The
    /// symptom is a window that simply cannot be dragged, with nothing logged.
    #[test]
    fn the_capability_lets_the_webview_start_a_window_drag() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("the capability file must be valid JSON");

        let permissions = capability["permissions"]
            .as_array()
            .expect("permissions must be a list");

        assert!(
            permissions
                .iter()
                .any(|value| value == "core:window:allow-start-dragging"),
            "core:window:allow-start-dragging is missing; the window cannot be moved"
        );
    }

    /// Vibrancy composites behind a transparent webview, and Tauri only makes
    /// the window transparent on macOS when the private API is enabled. With the
    /// flag off the material is hidden behind an opaque webview and the build
    /// logs a warning nobody reads.
    #[test]
    fn transparency_is_backed_by_the_private_api_flag() {
        let base: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json must be valid JSON");
        let macos: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.macos.conf.json"))
                .expect("tauri.macos.conf.json must be valid JSON");

        let transparent = macos["app"]["windows"][0]["transparent"].as_bool() == Some(true);
        if transparent {
            assert_eq!(
                base["app"]["macOSPrivateApi"].as_bool(),
                Some(true),
                "a transparent macOS window needs app.macOSPrivateApi and the \
                 macos-private-api cargo feature"
            );
        }
    }
}
