use base64::Engine as _;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct OcrLineBox {
    pub text: String,
    /// Normalized [0..1] coordinates relative to the cropped selection box.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone)]
pub struct RawScreenCapture {
    pub width: u32,
    pub height: u32,
    pub display_id: u32,
    /// Top-down BGRA8 pixel buffer (4 bytes per pixel).
    pub bgra: Vec<u8>,
}

impl RawScreenCapture {
    /// Build a fast 2x-downsampled uncompressed 24-bit BMP data URL for the snip overlay backdrop.
    /// Zero DEFLATE/PNG compression -> ~5 ms even in Debug builds (vs ~2.5s for full-res PNG),
    /// while full-resolution `self.bgra` stays intact in memory for pixel-accurate WinRT OCR.
    pub fn to_fast_preview_data_url(&self) -> Result<String, String> {
        let step: u32 = if self.width >= 1600 { 2 } else { 1 };
        let pw = (self.width / step).max(1);
        let ph = (self.height / step).max(1);
        let row_bytes = (pw * 3) as usize;
        let row_padded = (row_bytes + 3) & !3;
        let pixel_bytes = row_padded * ph as usize;
        let file_size = 54 + pixel_bytes;

        let mut bmp = Vec::with_capacity(file_size);
        // BITMAPFILEHEADER (14 bytes)
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&54u32.to_le_bytes());
        // BITMAPINFOHEADER (40 bytes), negative height = top-down DIB
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(pw as i32).to_le_bytes());
        bmp.extend_from_slice(&(-(ph as i32)).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24u16.to_le_bytes()); // 24-bit BGR
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB (uncompressed)
        bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&2835u32.to_le_bytes());
        bmp.extend_from_slice(&2835u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());

        let src_stride = (self.width * 4) as usize;
        let pad = row_padded - row_bytes;
        for y in 0..ph {
            let src_row = (y * step) as usize * src_stride;
            for x in 0..pw {
                let idx = src_row + (x * step * 4) as usize;
                bmp.push(self.bgra[idx]); // B
                bmp.push(self.bgra[idx + 1]); // G
                bmp.push(self.bgra[idx + 2]); // R
            }
            for _ in 0..pad {
                bmp.push(0);
            }
        }

        let b64 = base64::engine::general_purpose::STANDARD.encode(bmp);
        Ok(format!("data:image/bmp;base64,{b64}"))
    }

    pub fn crop_normalized(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Result<Self, String> {
        let left = (x0.clamp(0.0, 1.0) * self.width as f64).floor() as u32;
        let top = (y0.clamp(0.0, 1.0) * self.height as f64).floor() as u32;
        let right = (x1.clamp(0.0, 1.0) * self.width as f64).ceil() as u32;
        let bottom = (y1.clamp(0.0, 1.0) * self.height as f64).ceil() as u32;

        let cw = right.saturating_sub(left);
        let ch = bottom.saturating_sub(top);
        if cw < 4 || ch < 4 {
            return Err("框选区域过小，请重新框选文字区域".to_string());
        }

        let mut cropped = Vec::with_capacity((cw * ch * 4) as usize);
        let stride = (self.width * 4) as usize;
        for row in top..bottom.min(self.height) {
            let start = row as usize * stride + (left * 4) as usize;
            let end = start + (cw * 4) as usize;
            if end <= self.bgra.len() {
                cropped.extend_from_slice(&self.bgra[start..end]);
            }
        }

        Ok(Self {
            width: cw,
            height: ch,
            display_id: self.display_id,
            bgra: cropped,
        })
    }
}

pub fn capture_primary_screen() -> Result<RawScreenCapture, String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        imp::capture_primary_screen()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Err("当前平台暂不支持原生截屏翻译".to_string())
    }
}

pub fn ocr_bgra_region_boxes(capture: &RawScreenCapture) -> Result<Vec<OcrLineBox>, String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        imp::ocr_bgra_region_boxes(capture)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = capture;
        Err("当前平台暂不支持原生离线 OCR".to_string())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{OcrLineBox, RawScreenCapture};
    use std::ffi::{c_char, c_int, CStr};

    #[repr(C)]
    struct CanOcrBox {
        text: *mut c_char,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    extern "C" {
        fn can_macos_capture_primary_screen(
            out_w: *mut u32,
            out_h: *mut u32,
            out_display_id: *mut u32,
            out_bgra: *mut *mut u8,
            out_len: *mut usize,
            out_err: *mut *mut c_char,
        ) -> c_int;
        fn can_macos_ocr_bgra(
            bgra: *const u8,
            width: u32,
            height: u32,
            out_boxes: *mut *mut CanOcrBox,
            out_count: *mut usize,
            out_err: *mut *mut c_char,
        ) -> c_int;
        fn can_macos_ocr_free_capture(bgra: *mut u8);
        fn can_macos_ocr_free_boxes(boxes: *mut CanOcrBox, count: usize);
        fn can_macos_ocr_free_str(s: *mut c_char);
    }

    fn take_err(err_ptr: *mut c_char, fallback: &str) -> String {
        if err_ptr.is_null() {
            return fallback.to_string();
        }
        let s = unsafe { CStr::from_ptr(err_ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { can_macos_ocr_free_str(err_ptr) };
        s
    }

    pub fn capture_primary_screen() -> Result<RawScreenCapture, String> {
        let mut w: u32 = 0;
        let mut h: u32 = 0;
        let mut display_id: u32 = 0;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut len: usize = 0;
        let mut err_ptr: *mut c_char = std::ptr::null_mut();

        let ok = unsafe {
            can_macos_capture_primary_screen(
                &mut w,
                &mut h,
                &mut display_id,
                &mut ptr,
                &mut len,
                &mut err_ptr,
            )
        };
        if ok == 0 || ptr.is_null() || len == 0 {
            if !ptr.is_null() {
                unsafe { can_macos_ocr_free_capture(ptr) };
            }
            return Err(take_err(err_ptr, "macOS 截屏失败"));
        }

        let bgra = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { can_macos_ocr_free_capture(ptr) };

        Ok(RawScreenCapture {
            width: w,
            height: h,
            display_id,
            bgra,
        })
    }

    pub fn ocr_bgra_region_boxes(capture: &RawScreenCapture) -> Result<Vec<OcrLineBox>, String> {
        let mut boxes_ptr: *mut CanOcrBox = std::ptr::null_mut();
        let mut count: usize = 0;
        let mut err_ptr: *mut c_char = std::ptr::null_mut();

        let ok = unsafe {
            can_macos_ocr_bgra(
                capture.bgra.as_ptr(),
                capture.width,
                capture.height,
                &mut boxes_ptr,
                &mut count,
                &mut err_ptr,
            )
        };
        if ok == 0 || boxes_ptr.is_null() || count == 0 {
            if !boxes_ptr.is_null() {
                unsafe { can_macos_ocr_free_boxes(boxes_ptr, count) };
            }
            return Err(take_err(err_ptr, "Vision OCR 识别失败"));
        }

        let raw_boxes = unsafe { std::slice::from_raw_parts(boxes_ptr, count) };
        let mut out = Vec::with_capacity(count);
        for b in raw_boxes {
            if b.text.is_null() {
                continue;
            }
            let text = unsafe { CStr::from_ptr(b.text) }
                .to_string_lossy()
                .into_owned();
            if !text.trim().is_empty() {
                out.push(OcrLineBox {
                    text,
                    x: b.x,
                    y: b.y,
                    w: b.w,
                    h: b.h,
                });
            }
        }
        unsafe { can_macos_ocr_free_boxes(boxes_ptr, count) };
        if out.is_empty() {
            return Err("未在框选区域识别到清晰文字，请尝试框选更大的文字区域".to_string());
        }
        Ok(out)
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{OcrLineBox, RawScreenCapture};
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    pub fn capture_primary_screen() -> Result<RawScreenCapture, String> {
        unsafe {
            let width = GetSystemMetrics(SM_CXSCREEN);
            let height = GetSystemMetrics(SM_CYSCREEN);
            if width <= 0 || height <= 0 {
                return Err("无法获取屏幕分辨率".to_string());
            }

            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err("获取屏幕设备上下文失败".to_string());
            }

            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(None, screen_dc);
                return Err("创建兼容 DC 失败".to_string());
            }

            let hbmp = CreateCompatibleBitmap(screen_dc, width, height);
            if hbmp.is_invalid() {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return Err("创建截屏位图失败".to_string());
            }

            let old_obj = SelectObject(mem_dc, hbmp.into());
            let blt_ok =
                BitBlt(mem_dc, 0, 0, width, height, Some(screen_dc), 0, 0, SRCCOPY).is_ok();

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
            let lines = if blt_ok {
                GetDIBits(
                    mem_dc,
                    hbmp,
                    0,
                    height as u32,
                    Some(bgra.as_mut_ptr() as *mut _),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };

            SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(hbmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);

            if !blt_ok || lines == 0 {
                return Err("截取屏幕图像失败".to_string());
            }

            // Ensure alpha channel is 255 for clean WinRT BitmapAlphaMode::Premultiplied
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }

            Ok(RawScreenCapture {
                width: width as u32,
                height: height as u32,
                display_id: 0,
                bgra,
            })
        }
    }

    pub fn ocr_bgra_region_boxes(capture: &RawScreenCapture) -> Result<Vec<OcrLineBox>, String> {
        let writer = DataWriter::new().map_err(|e| format!("初始化 OCR 缓冲区失败：{e}"))?;
        writer
            .WriteBytes(&capture.bgra)
            .map_err(|e| format!("写入像素数据失败：{e}"))?;
        let ibuf = writer
            .DetachBuffer()
            .map_err(|e| format!("导出像素缓冲失败：{e}"))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &ibuf,
            BitmapPixelFormat::Bgra8,
            capture.width as i32,
            capture.height as i32,
        )
        .map_err(|e| format!("创建 WinRT 位图失败：{e}"))?;

        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
            format!("初始化 Windows 离线 OCR 引擎失败（请确保系统已安装语言包）：{e}")
        })?;

        let async_op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("启动 OCR 识别失败：{e}"))?;
        let result = async_op
            .join()
            .map_err(|e| format!("等待 OCR 识别结果失败：{e}"))?;

        let lines = result
            .Lines()
            .map_err(|e| format!("读取 OCR 行结果失败：{e}"))?;

        let cw = capture.width.max(1) as f64;
        let ch = capture.height.max(1) as f64;
        let mut boxes = Vec::new();

        for i in 0..lines.Size().unwrap_or(0) {
            if let Ok(line) = lines.GetAt(i) {
                let text = line.Text().map(|t| t.to_string()).unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                let mut min_x = f64::MAX;
                let mut min_y = f64::MAX;
                let mut max_x = 0.0f64;
                let mut max_y = 0.0f64;
                if let Ok(words) = line.Words() {
                    for w_idx in 0..words.Size().unwrap_or(0) {
                        if let Ok(word) = words.GetAt(w_idx) {
                            if let Ok(rect) = word.BoundingRect() {
                                let x0 = rect.X as f64;
                                let y0 = rect.Y as f64;
                                let x1 = x0 + rect.Width as f64;
                                let y1 = y0 + rect.Height as f64;
                                min_x = min_x.min(x0);
                                min_y = min_y.min(y0);
                                max_x = max_x.max(x1);
                                max_y = max_y.max(y1);
                            }
                        }
                    }
                }
                if min_x < max_x && min_y < max_y {
                    boxes.push(OcrLineBox {
                        text: text.trim().to_string(),
                        x: (min_x / cw).clamp(0.0, 1.0),
                        y: (min_y / ch).clamp(0.0, 1.0),
                        w: ((max_x - min_x) / cw).clamp(0.02, 1.0),
                        h: ((max_y - min_y) / ch).clamp(0.02, 1.0),
                    });
                }
            }
        }

        if boxes.is_empty() {
            return Err("未在框选区域识别到清晰文字，请尝试框选更大的文字区域".to_string());
        }

        Ok(boxes)
    }
}
