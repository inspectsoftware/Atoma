//! Windows notifications (ADR 0026; the owner approved the `windows` crate, already in the
//! lock file through eframe's dependencies, and its `unsafe` on 2026-11-19). Atoma Code
//! names itself with an AppUserModelID, which the installer's shortcuts carry too: Windows
//! shows a desktop program's toasts only under a shortcut with that id.

/// The id the program and its Start menu shortcut share.
pub const AUMID: &str = "Atoma.AtomaCode";

/// Called once at start: the taskbar and the toasts know the program by [`AUMID`].
pub fn init() {
    #[cfg(windows)]
    {
        let id = windows::core::HSTRING::from(AUMID);
        // SAFETY: the HSTRING outlives the call, which copies the id.
        let _ = unsafe { windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&id) };
    }
}

/// Text for a toast's XML.
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The toast's XML.
pub fn xml(title: &str, body: &str) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>\
         </binding></visual></toast>",
        escape(title),
        escape(body)
    )
}

/// Shows a toast on a thread of its own; a failure (no shortcut with the id, notifications
/// off) is silent, as the taskbar flash still says it.
pub fn show(title: &str, body: &str) {
    #[cfg(windows)]
    {
        let text = xml(title, body);
        std::thread::spawn(move || {
            use windows::Data::Xml::Dom::XmlDocument;
            use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
            use windows::core::HSTRING;
            let shown = (|| -> windows::core::Result<()> {
                let doc = XmlDocument::new()?;
                doc.LoadXml(&HSTRING::from(text))?;
                let toast = ToastNotification::CreateToastNotification(&doc)?;
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?
                    .Show(&toast)
            })();
            let _ = shown;
        });
    }
    #[cfg(not(windows))]
    let _ = (title, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_text_is_escaped() {
        let x = xml("A & B", "<done>");
        assert!(x.contains("A &amp; B") && x.contains("&lt;done&gt;"));
    }
}
