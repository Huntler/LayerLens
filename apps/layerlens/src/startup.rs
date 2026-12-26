//! A start that fails. A GUI started from a launcher or Explorer has nowhere to show stderr, so a system dialog
//! says it as well. It is the system's own: there may be no GPU to draw ours with.

use std::ffi::OsString;

/// What the dialog says.
fn text(problem: &str) -> String {
    let problem = problem.trim_end_matches('.');
    format!(
        "{problem}.\n\nLayerLens needs a graphics card with a working Vulkan (Linux, Windows), Metal (macOS) or DirectX 12 \
         (Windows) driver. Updating the graphics driver often helps."
    )
}

/// Whether a dialog could be seen. Without a display on Linux there is nobody to close it.
fn has_display(var: impl Fn(&str) -> Option<OsString>) -> bool {
    !cfg!(all(unix, not(target_os = "macos")))
        || ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|v| var(v).is_some_and(|v| !v.is_empty()))
}

/// Tells the user, on stderr and in a dialog when one can be shown.
pub fn report(title: &str, problem: &str) {
    eprintln!("{title}: {}.", problem.trim_end_matches('.'));
    if !has_display(|v| std::env::var_os(v)) {
        return;
    }
    // Without zenity this returns at once, and stderr has said it.
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(title).set_description(text(problem)).show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_says_what_is_needed() {
        let said = text("No suitable adapter found.");
        assert!(said.starts_with("No suitable adapter found.\n") && !said.contains(".."), "{said}");
        for api in ["Vulkan", "Metal", "DirectX 12"] {
            assert!(said.contains(api), "{said}");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn without_a_display_there_is_no_dialog() {
        assert!(!has_display(|_| None) && !has_display(|_| Some(OsString::new())));
        assert!(has_display(|v| (v == "WAYLAND_DISPLAY").then(|| "wayland-0".into())));
    }
}
