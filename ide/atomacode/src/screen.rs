//! Computer use and App Snap (ADR 0026; the owner approved this `unsafe` on 2026-11-19):
//! a picture of the screen or of one window, the visible windows, and mouse and keyboard
//! input, through Win32. Windows only; elsewhere every call says so.
//!
//! shortcut: the primary monitor only, with its coordinates; upgrade to the virtual screen
//! when a second monitor is asked for.

/// An RGBA picture.
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Shot {
    /// The picture as PNG, scaled down to at most `max_w` wide; and the scale used.
    pub fn png(&self, max_w: u32) -> Result<(Vec<u8>, f32), String> {
        let img = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .ok_or("A picture of the wrong size")?;
        let scale = if self.width > max_w {
            max_w as f32 / self.width as f32
        } else {
            1.0
        };
        let img = if scale < 1.0 {
            image::imageops::resize(
                &img,
                (self.width as f32 * scale) as u32,
                (self.height as f32 * scale) as u32,
                image::imageops::FilterType::Triangle,
            )
        } else {
            img
        };
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok((png, scale))
    }
}

/// A visible top-level window: its handle (as a number), title and screen rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub id: isize,
    pub title: String,
    pub rect: (i32, i32, i32, i32),
}

#[cfg(windows)]
mod win {
    use super::{Shot, Window};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetSystemMetrics, GetWindowRect, GetWindowTextW, IsWindowVisible, SM_CXSCREEN,
        SM_CYSCREEN, SetCursorPos,
    };

    /// The screen's area `(x, y, w, h)` as RGBA.
    pub fn capture(x: i32, y: i32, w: i32, h: i32) -> Result<Shot, String> {
        if w <= 0 || h <= 0 {
            return Err("Nothing to capture".into());
        }
        // SAFETY: every handle is checked before use and released on every path below;
        // GetDIBits writes at most w*h*4 bytes into `buf`, which has exactly that size, as
        // the 32-bit top-down BITMAPINFO asks.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return Err("Couldn't read the screen".into());
            }
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            if mem.is_null() || bmp.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                if !mem.is_null() {
                    DeleteDC(mem);
                }
                ReleaseDC(std::ptr::null_mut(), screen);
                return Err("Couldn't read the screen".into());
            }
            let old = SelectObject(mem, bmp);
            let copied = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY) != 0;
            SelectObject(mem, old);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let lines = GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                buf.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            );
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            if !copied || lines == 0 {
                return Err("Couldn't read the screen".into());
            }
            // BGRA to RGBA, opaque.
            for px in buf.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            Ok(Shot {
                width: w as u32,
                height: h as u32,
                rgba: buf,
            })
        }
    }

    pub fn screen_size() -> (i32, i32) {
        // SAFETY: GetSystemMetrics reads a value and touches no memory of ours.
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }

    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `list` is the `&mut Vec<Window>` that `windows` passed to EnumWindows,
        // alive for the whole call; the title buffer and RECT are ours and sized as given.
        unsafe {
            let list = &mut *(list as *mut Vec<Window>);
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut title = [0u16; 256];
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            let mut r = RECT::default();
            if n <= 0 || GetWindowRect(hwnd, &mut r) == 0 {
                return 1;
            }
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w < 40 || h < 40 {
                return 1;
            }
            list.push(Window {
                id: hwnd as isize,
                title: String::from_utf16_lossy(&title[..n as usize]),
                rect: (r.left, r.top, w, h),
            });
            1
        }
    }

    pub fn windows() -> Vec<Window> {
        let mut list: Vec<Window> = Vec::new();
        // SAFETY: `each` only reads the windows and pushes into `list`, which outlives the
        // call; EnumWindows calls it on this thread before returning.
        unsafe { EnumWindows(Some(each), &mut list as *mut Vec<Window> as LPARAM) };
        list
    }

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        // SAFETY: `inputs` is a valid slice of INPUT for the length and size given.
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("Windows didn't take the input (another program may block it)".into())
        }
    }

    fn mouse(flags: u32, data: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    mouseData: data as u32,
                    ..Default::default()
                },
            },
        }
    }

    fn key(vk: u16, scan: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    }

    pub fn click(x: i32, y: i32, right: bool, double: bool) -> Result<(), String> {
        // SAFETY: SetCursorPos takes two integers.
        if unsafe { SetCursorPos(x, y) } == 0 {
            return Err("Couldn't move the mouse".into());
        }
        let (down, up) = if right {
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        } else {
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        };
        let one = [mouse(down, 0), mouse(up, 0)];
        send(&one)?;
        if double {
            send(&one)?;
        }
        Ok(())
    }

    pub fn scroll(x: i32, y: i32, notches: i32) -> Result<(), String> {
        // SAFETY: SetCursorPos takes two integers.
        unsafe { SetCursorPos(x, y) };
        send(&[mouse(MOUSEEVENTF_WHEEL, notches * 120)])
    }

    pub fn type_text(text: &str) -> Result<(), String> {
        let mut inputs = Vec::new();
        for u in text.encode_utf16() {
            inputs.push(key(0, u, KEYEVENTF_UNICODE));
            inputs.push(key(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        send(&inputs)
    }

    pub fn press(vks: &[u16]) -> Result<(), String> {
        let mut inputs: Vec<INPUT> = vks.iter().map(|&v| key(v, 0, 0)).collect();
        inputs.extend(vks.iter().rev().map(|&v| key(v, 0, KEYEVENTF_KEYUP)));
        send(&inputs)
    }
}

/// A key name as Windows' virtual-key code: `ctrl`, `shift`, `alt`, `win`, `enter`, `tab`,
/// `esc`, `backspace`, `delete`, `space`, `up`/`down`/`left`/`right`, `home`, `end`,
/// `pageup`, `pagedown`, `f1`–`f12`, a letter or a digit.
pub fn vk(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    Some(match n.as_str() {
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" => 0x12,
        "win" | "meta" | "cmd" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "space" => 0x20,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        _ => {
            if let Some(f) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok())
                && (1..=12).contains(&f)
            {
                return Some(0x6F + f);
            }
            let mut c = n.chars();
            match (c.next(), c.next()) {
                (Some(ch), None) if ch.is_ascii_alphanumeric() => ch.to_ascii_uppercase() as u16,
                _ => return None,
            }
        }
    })
}

#[cfg(windows)]
pub use win::{click, press, scroll, type_text, windows};

/// The whole primary screen.
#[cfg(windows)]
pub fn screen() -> Result<Shot, String> {
    let (w, h) = win::screen_size();
    win::capture(0, 0, w, h)
}

/// One window, as it shows on the screen now (what covers it shows too).
#[cfg(windows)]
pub fn window(w: &Window) -> Result<Shot, String> {
    let (x, y, cw, ch) = w.rect;
    let (sw, sh) = win::screen_size();
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = ((x + cw).min(sw), (y + ch).min(sh));
    win::capture(x0, y0, x1 - x0, y1 - y0)
}

#[cfg(not(windows))]
mod other {
    use super::{Shot, Window};
    const NO: &str = "Computer use works on Windows only, for now";
    pub fn screen() -> Result<Shot, String> {
        Err(NO.into())
    }
    pub fn window(_: &Window) -> Result<Shot, String> {
        Err(NO.into())
    }
    pub fn windows() -> Vec<Window> {
        Vec::new()
    }
    pub fn click(_: i32, _: i32, _: bool, _: bool) -> Result<(), String> {
        Err(NO.into())
    }
    pub fn scroll(_: i32, _: i32, _: i32) -> Result<(), String> {
        Err(NO.into())
    }
    pub fn type_text(_: &str) -> Result<(), String> {
        Err(NO.into())
    }
    pub fn press(_: &[u16]) -> Result<(), String> {
        Err(NO.into())
    }
}
#[cfg(not(windows))]
pub use other::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_become_virtual_keys() {
        assert_eq!(vk("Ctrl"), Some(0x11));
        assert_eq!(vk("s"), Some(b'S' as u16));
        assert_eq!(vk("7"), Some(b'7' as u16));
        assert_eq!(vk("f5"), Some(0x74));
        assert_eq!(vk("f13"), None);
        assert_eq!(vk("nope"), None);
    }

    /// A real capture of this machine's screen and its windows (needs a desktop).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_screen_and_its_windows_are_read() {
        let s = screen().unwrap();
        assert!(s.width > 0 && s.rgba.len() == (s.width * s.height * 4) as usize);
        let (png, scale) = s.png(1280).unwrap();
        assert!(png.starts_with(b"\x89PNG") && scale <= 1.0);
        assert!(!windows().is_empty());
    }
}
