//! The agent window's browser (ADR 0026; the owner approved `wry` on 2026-11-19): a
//! WebView2 view laid over a rectangle of the agent window, for previews and for agents'
//! `browser_` tools. It keeps its own profile in the state folder, apart from the user's
//! own browser: no logins of the user's are in it.

use std::sync::mpsc::Sender;

/// What a page's script handed back, as JSON text.
pub type Reply = Sender<Result<String, String>>;

/// `example.com` becomes `https://example.com`; `localhost:3000` gets `http://`.
pub fn normalize(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") || u.starts_with("about:") {
        u.to_owned()
    } else if u.starts_with("localhost") || u.starts_with("127.0.0.1") {
        format!("http://{u}")
    } else {
        format!("https://{u}")
    }
}

#[cfg(windows)]
mod imp {
    use super::{Reply, normalize};
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};

    pub struct Browser {
        view: wry::WebView,
        _context: wry::WebContext,
        /// The address last navigated to, as the view reported it.
        pub url: String,
        navigated: Receiver<String>,
        shown: bool,
    }

    /// A window handle borrowed from Win32, for wry to put its view in.
    struct Parent(std::num::NonZeroIsize);

    impl wry::raw_window_handle::HasWindowHandle for Parent {
        fn window_handle(
            &self,
        ) -> Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError>
        {
            use wry::raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
            // SAFETY: the handle is of a window that exists now (FindWindowW just found it), and
            // the Browser built on it is dropped before that window closes (App::close_agent_window).
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    /// The top-level window with this exact title.
    fn find_window(title: &str) -> Option<std::num::NonZeroIsize> {
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
        let h = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(
                std::ptr::null(),
                wide.as_ptr(),
            )
        };
        std::num::NonZeroIsize::new(h as isize)
    }

    fn bounds(rect: [f32; 4]) -> wry::Rect {
        wry::Rect {
            position: wry::dpi::PhysicalPosition::new(rect[0] as i32, rect[1] as i32).into(),
            size: wry::dpi::PhysicalSize::new(rect[2].max(1.0) as u32, rect[3].max(1.0) as u32)
                .into(),
        }
    }

    impl Browser {
        /// A view over `rect` (physical pixels, from the window's top left) of the window
        /// titled `parent`, at `url`.
        pub fn open(
            parent: &str,
            profile: PathBuf,
            url: &str,
            rect: [f32; 4],
        ) -> Result<Browser, String> {
            let hwnd = find_window(parent).ok_or("The agent window isn't open")?;
            let mut context = wry::WebContext::new(Some(profile));
            let (tx, navigated) = channel();
            let view = wry::WebViewBuilder::new_with_web_context(&mut context)
                .with_url(normalize(url))
                .with_bounds(bounds(rect))
                .with_navigation_handler(move |u| {
                    let _ = tx.send(u);
                    true
                })
                .build_as_child(&Parent(hwnd))
                .map_err(|e| format!("Couldn't start the browser (WebView2): {e}"))?;
            Ok(Browser {
                view,
                _context: context,
                url: normalize(url),
                navigated,
                shown: true,
            })
        }

        /// Follows navigation; call once a frame.
        pub fn poll(&mut self) {
            while let Ok(u) = self.navigated.try_recv() {
                self.url = u;
            }
        }

        pub fn place(&mut self, rect: [f32; 4]) {
            let _ = self.view.set_bounds(bounds(rect));
            if !self.shown {
                let _ = self.view.set_visible(true);
                self.shown = true;
            }
        }

        pub fn hide(&mut self) {
            if self.shown {
                let _ = self.view.set_visible(false);
                self.shown = false;
            }
        }

        pub fn load(&mut self, url: &str) -> Result<(), String> {
            let u = normalize(url);
            self.view.load_url(&u).map_err(|e| e.to_string())?;
            self.url = u;
            Ok(())
        }

        pub fn back(&self) {
            let _ = self.view.go_back();
        }

        pub fn reload(&self) {
            let _ = self.view.reload();
        }

        /// Runs `js` in the page; its value comes back on `reply` as JSON.
        pub fn eval(&self, js: &str, reply: Reply) {
            let r = reply.clone();
            if let Err(e) = self.view.evaluate_script_with_callback(js, move |v| {
                // A script's string value comes JSON-encoded: hand over the text.
                let text = serde_json::from_str::<String>(&v).unwrap_or(v);
                let _ = r.send(Ok(text));
            }) {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }
}

pub use imp::Browser;

#[cfg(not(windows))]
mod imp {
    use super::Reply;
    use std::path::PathBuf;

    /// No browser outside Windows, for now.
    pub struct Browser {
        pub url: String,
    }

    impl Browser {
        pub fn open(_: &str, _: PathBuf, _: &str, _: [f32; 4]) -> Result<Browser, String> {
            Err("The browser works on Windows only, for now".into())
        }
        pub fn poll(&mut self) {}
        pub fn place(&mut self, _: [f32; 4]) {}
        pub fn hide(&mut self) {}
        pub fn load(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        pub fn back(&self) {}
        pub fn reload(&self) {}
        pub fn eval(&self, _: &str, reply: Reply) {
            let _ = reply.send(Err("No browser".into()));
        }
    }
}

/// The page's address, title and text, at most 40,000 characters of it, as JSON.
pub const READ_PAGE: &str = "JSON.stringify({url: location.href, title: document.title, \
     text: (document.body ? document.body.innerText : '').slice(0, 40000)})";

/// A click on the first element `selector` matches; the script's value says what happened.
pub fn click_script(selector: &str) -> String {
    let s = serde_json::to_string(selector).unwrap_or_default();
    format!(
        "(() => {{ const e = document.querySelector({s}); if (!e) return 'No element matches'; \
         e.scrollIntoView({{block: 'center'}}); e.click(); return 'Clicked'; }})()"
    )
}

/// Types `text` into the first element `selector` matches, as input events.
pub fn type_script(selector: &str, text: &str) -> String {
    let (s, t) = (
        serde_json::to_string(selector).unwrap_or_default(),
        serde_json::to_string(text).unwrap_or_default(),
    );
    format!(
        "(() => {{ const e = document.querySelector({s}); if (!e) return 'No element matches'; \
         e.focus(); e.value = (e.value || '') + {t}; \
         e.dispatchEvent(new Event('input', {{bubbles: true}})); \
         e.dispatchEvent(new Event('change', {{bubbles: true}})); return 'Typed'; }})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_scripts() {
        assert_eq!(normalize("example.com"), "https://example.com");
        assert_eq!(normalize("localhost:3000/a"), "http://localhost:3000/a");
        assert_eq!(normalize("http://x"), "http://x");
        // A selector with quotes stays one string in the script.
        assert!(click_script(r#"a[href="x"]"#).contains(r#""a[href=\"x\"]""#));
        assert!(type_script("#q", "it's").contains(r#""it's""#));
    }
}
