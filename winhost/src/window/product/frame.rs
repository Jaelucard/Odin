use super::*;
use windows_sys::Win32::Storage::Xps::{PrintWindow, PW_CLIENTONLY};

impl Window {
    pub fn workspace_frame(&self) -> Result<Value, String> {
        let (width, height) = self.product.as_ref().ok_or("Full window required")?.size;
        let count = width
            .checked_mul(height)
            .filter(|&n| n > 0 && n <= 33_554_432)
            .ok_or("Invalid capture dimensions")? as usize;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let mut pixels = Vec::with_capacity(count * 4);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(error());
            }
            let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                let message = error();
                if !dib.is_null() {
                    DeleteObject(dib);
                }
                DeleteDC(dc);
                return Err(message);
            }
            let old = SelectObject(dc, dib);
            let success =
                !old.is_null() && PrintWindow(self.hwnd, dc, PW_CLIENTONLY) != 0 && GdiFlush() != 0;
            if success {
                pixels.extend_from_slice(std::slice::from_raw_parts(bits.cast::<u8>(), count * 4));
            }
            SelectObject(dc, old);
            DeleteObject(dib);
            DeleteDC(dc);
            if !success {
                return Err("Odin client capture failed".into());
            }
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        Bitmap::new(Frame {
            width: width as u32,
            height: height as u32,
            rgba: pixels,
        })
        .capture()
    }
}
