use crate::managed::Frame;
use base64::prelude::*;
use serde_json::{json, Value};
use windows_sys::Win32::Graphics::Gdi::{
    StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, SRCCOPY,
};

pub struct Bitmap {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl Bitmap {
    pub fn update(previous: Option<Self>, frame: Frame<'_>) -> Self {
        let (width, height, rgba) = frame.pixels();
        Self::from_rgba(previous, width, height, rgba)
    }

    fn from_rgba(previous: Option<Self>, width: u32, height: u32, rgba: &[u8]) -> Self {
        let mut bgra = previous
            .filter(|image| image.bgra.len() == rgba.len())
            .map(|image| image.bgra)
            .unwrap_or_default();
        bgra.clear();
        bgra.extend_from_slice(rgba);
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Self::from_bgra(width, height, bgra)
    }

    pub fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Self {
        assert_eq!(width as usize * height as usize * 4, bgra.len());
        Self {
            width,
            height,
            bgra,
        }
    }

    pub fn paint(&self, dc: HDC, x: i32, y: i32, width: i32, height: i32) {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width as i32,
                biHeight: -(self.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            StretchDIBits(
                dc,
                x,
                y,
                width,
                height,
                0,
                0,
                self.width as i32,
                self.height as i32,
                self.bgra.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    pub fn capture(&self) -> Result<Value, String> {
        let mut bytes = Vec::new();
        let mut rgba = self.bgra.clone();
        let mut ink = 0;
        for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.swap(0, 2);
            let x = index as u32 % self.width;
            let y = index as u32 / self.width;
            if x.is_multiple_of(6)
                && y.is_multiple_of(6)
                && pixel[3] > 127
                && pixel[..3].iter().any(|&v| v < 179)
            {
                ink += 1;
            }
        }
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&rgba)
            .map_err(|e| e.to_string())?;
        if bytes.len() >= 2_900_000 {
            return Err("Invalid fixture frame".into());
        }
        Ok(
            json!({"width":self.width,"height":self.height,"ink":ink,"png":BASE64_STANDARD.encode(bytes)}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repaint_reuses_pixels_but_a_smaller_view_drops_the_large_buffer() {
        let initial = Bitmap::from_rgba(None, 128, 64, &vec![0; 128 * 64 * 4]);
        let storage = initial.bgra.as_ptr();
        let replacement = Bitmap::from_rgba(Some(initial), 128, 64, &vec![19; 128 * 64 * 4]);
        assert_eq!(replacement.bgra.as_ptr(), storage);
        assert!(replacement.bgra.iter().all(|&v| v == 19));
        let small = Bitmap::from_rgba(Some(replacement), 1, 1, &[1, 2, 3, 255]);
        assert!(small.bgra.capacity() < 128 * 64 * 4);
        assert_eq!(small.bgra, [3, 2, 1, 255]);
    }

    #[test]
    fn gdi_and_png_use_the_right_channel_order() {
        let source = [217, 92, 45, 255, 40, 129, 210, 249];
        let bitmap = Bitmap::from_rgba(None, 2, 1, &source);
        assert_eq!(bitmap.bgra, [45, 92, 217, 255, 210, 129, 40, 249]);
        let info = bitmap.capture().unwrap();
        assert_eq!(info["ink"], 1);
        let png = BASE64_STANDARD
            .decode(info["png"].as_str().unwrap())
            .unwrap();
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut output = [0u8; 8];
        decoder.next_frame(&mut output).unwrap();
        assert_eq!(output, source);
    }
}
