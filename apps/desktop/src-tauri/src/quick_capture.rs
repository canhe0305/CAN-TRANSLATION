use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    Selection,
    Clipboard,
    Manual,
}

#[derive(Debug, Clone, Serialize)]
pub struct CapturedText {
    pub text: String,
    pub capture_mode: CaptureMode,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{CaptureMode, CapturedText};
    use std::ptr::copy_nonoverlapping;
    use std::thread;
    use std::time::Duration;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_C,
        VK_CONTROL, VK_MENU, VK_SHIFT, VK_V,
    };

    const CF_UNICODETEXT_FMT: u32 = 13;

    fn read_clipboard_text() -> Option<String> {
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let result = (|| {
                let handle = GetClipboardData(CF_UNICODETEXT_FMT).ok()?;
                let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(HGLOBAL(handle.0));
                Some(text)
            })();
            let _ = CloseClipboard();
            result
        }
    }

    fn write_clipboard_text(text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
                let _ = CloseClipboard();
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                let _ = CloseClipboard();
                return false;
            }
            copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            let ok = SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0))).is_ok();
            let _ = CloseClipboard();
            ok
        }
    }

    fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_ctrl_combo(key: VIRTUAL_KEY) {
        // Release Shift and Alt in case the global shortcut included them,
        // so the target app receives a clean Ctrl+C / Ctrl+V.
        let inputs = [
            key_input(VK_SHIFT, true),
            key_input(VK_MENU, true),
            key_input(VK_CONTROL, false),
            key_input(key, false),
            key_input(key, true),
            key_input(VK_CONTROL, true),
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn capture_selection_or_clipboard() -> CapturedText {
        let backup = read_clipboard_text();
        let sentinel = "__CAN_TRANSLATE_EMPTY__";
        let _ = write_clipboard_text(sentinel);

        send_ctrl_combo(VK_C);
        thread::sleep(Duration::from_millis(95));

        let copied = read_clipboard_text();
        if let Some(prev) = &backup {
            let _ = write_clipboard_text(prev);
        }

        if let Some(text) = copied {
            if text != sentinel && !text.trim().is_empty() {
                return CapturedText {
                    text,
                    capture_mode: CaptureMode::Selection,
                };
            }
        }

        if let Some(prev) = backup {
            if !prev.trim().is_empty() {
                return CapturedText {
                    text: prev,
                    capture_mode: CaptureMode::Clipboard,
                };
            }
        }

        CapturedText {
            text: String::new(),
            capture_mode: CaptureMode::Manual,
        }
    }

    pub fn replace_selection(text: &str) {
        let backup = read_clipboard_text();
        if write_clipboard_text(text) {
            thread::sleep(Duration::from_millis(60));
            send_ctrl_combo(VK_V);
            thread::sleep(Duration::from_millis(120));
            if let Some(prev) = backup {
                let _ = write_clipboard_text(&prev);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{CaptureMode, CapturedText};
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    fn read_clipboard() -> Option<String> {
        let out = Command::new("pbpaste").output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn write_clipboard(text: &str) {
        if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
    }

    pub fn capture_selection_or_clipboard() -> CapturedText {
        let backup = read_clipboard();
        let sentinel = "__CAN_TRANSLATE_EMPTY__";
        write_clipboard(sentinel);

        let _ = Command::new("osascript")
            .args([
                "-e",
                r#"tell application "System Events" to keystroke "c" using {command down}"#,
            ])
            .output();
        thread::sleep(Duration::from_millis(110));

        let copied = read_clipboard();
        if let Some(prev) = &backup {
            write_clipboard(prev);
        }

        if let Some(text) = copied {
            if text != sentinel && !text.trim().is_empty() {
                return CapturedText {
                    text,
                    capture_mode: CaptureMode::Selection,
                };
            }
        }

        if let Some(prev) = backup {
            if !prev.trim().is_empty() {
                return CapturedText {
                    text: prev,
                    capture_mode: CaptureMode::Clipboard,
                };
            }
        }

        CapturedText {
            text: String::new(),
            capture_mode: CaptureMode::Manual,
        }
    }

    pub fn replace_selection(text: &str) {
        let backup = read_clipboard();
        write_clipboard(text);
        thread::sleep(Duration::from_millis(60));
        let _ = Command::new("osascript")
            .args([
                "-e",
                r#"tell application "System Events" to keystroke "v" using {command down}"#,
            ])
            .output();
        thread::sleep(Duration::from_millis(120));
        if let Some(prev) = backup {
            write_clipboard(&prev);
        }
    }
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
mod imp {
    use super::{CaptureMode, CapturedText};

    pub fn capture_selection_or_clipboard() -> CapturedText {
        CapturedText {
            text: String::new(),
            capture_mode: CaptureMode::Manual,
        }
    }

    pub fn replace_selection(_text: &str) {}
}

pub fn capture_selection_or_clipboard() -> CapturedText {
    imp::capture_selection_or_clipboard()
}

pub fn replace_selection(text: &str) {
    imp::replace_selection(text);
}
