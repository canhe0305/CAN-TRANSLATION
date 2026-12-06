use base64::Engine as _;

#[derive(Clone)]
pub struct RawScreenCapture {
    pub width: u32,
    pub height: u32,
    /// Top-down BGRA8 pixel buffer (4 bytes per pixel).
    pub bgra: Vec<u8>,
}

impl RawScreenCapture {
    pub fn to_png_data_url(&self) -> Result<String, String> {
        let mut rgba = Vec::with_capacity(self.bgra.len());
        for px in self.bgra.chunks_exact(4) {
            rgba.push(px[2]); // R
            rgba.push(px[1]); // G
            rgba.push(px[0]); // B
            rgba.push(255);   // A
        }
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder
                .write_header()
                .map_err(|e| format!("PNG 编码头失败：{e}"))?;
            writer
                .write_image_data(&rgba)
                .map_err(|e| format!("PNG 编码像素失败：{e}"))?;
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
        Ok(format!("data:image/png;base64,{b64}"))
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
            bgra: cropped,
        })
    }
}

pub fn capture_primary_screen() -> Result<RawScreenCapture, String> {
    #[cfg(target_os = "windows")]
    {
        imp::capture_primary_screen()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("当前截屏翻译已原生支持 Windows，macOS 截屏 OCR 将在下一版补齐".to_string())
    }
}

pub fn ocr_bgra_region(capture: &RawScreenCapture) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        imp::ocr_bgra_region(capture)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = capture;
        Err("当前离线 OCR 已原生支持 Windows WinRT".to_string())
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::RawScreenCapture;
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
            let blt_ok = BitBlt(mem_dc, 0, 0, width, height, Some(screen_dc), 0, 0, SRCCOPY).is_ok();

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
                bgra,
            })
        }
    }

    pub fn ocr_bgra_region(capture: &RawScreenCapture) -> Result<String, String> {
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

        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| format!("初始化 Windows 离线 OCR 引擎失败（请确保系统已安装语言包）：{e}"))?;

        let async_op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("启动 OCR 识别失败：{e}"))?;
        let result = async_op
            .join()
            .map_err(|e| format!("等待 OCR 识别结果失败：{e}"))?;

        let lines = result
            .Lines()
            .map_err(|e| format!("读取 OCR 行结果失败：{e}"))?;

        let mut out_lines = Vec::new();
        for i in 0..lines.Size().unwrap_or(0) {
            if let Ok(line) = lines.GetAt(i) {
                if let Ok(text) = line.Text() {
                    let s = text.to_string();
                    if !s.trim().is_empty() {
                        out_lines.push(s);
                    }
                }
            }
        }

        if out_lines.is_empty() {
            let fallback = result.Text().map(|t| t.to_string()).unwrap_or_default();
            if fallback.trim().is_empty() {
                return Err("未在框选区域识别到清晰文字，请尝试框选更大的文字区域".to_string());
            }
            return Ok(fallback.trim().to_string());
        }

        Ok(out_lines.join("\n"))
    }
}
