//! Draws scenes with GDI, and knows the current theme.

use std::collections::HashMap;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush,
    GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HBITMAP, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

use crate::raster::{self, Pixels};
use crate::scene::{Align, Area, Font, Scene, Shape, Tone};
use crate::win::wide;

/// Whether Windows is set to dark mode for apps.
pub fn is_dark() -> bool {
    !uses_light("AppsUseLightTheme")
}

/// Whether the taskbar is dark, which is a separate setting.
pub fn is_taskbar_dark() -> bool {
    !uses_light("SystemUsesLightTheme")
}

fn uses_light(setting: &str) -> bool {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide(setting);
    let (mut light, mut bytes) = (1u32, 4u32);
    // SAFETY: `bytes` matches the u32, and both strings are null-terminated.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut light).cast(),
            &mut bytes,
        );
    }
    light != 0
}

/// 0xRRGGBB to the order GDI wants.
pub fn gdi_color(rgb: u32) -> u32 {
    (rgb & 0xFF) << 16 | (rgb & 0xFF00) | rgb >> 16
}

pub struct Fonts {
    pub scale: f32,
    handles: HashMap<Font, HFONT>,
    measuring: HDC,
}

impl Fonts {
    pub fn new(dpi: u32) -> Self {
        let scale = dpi.max(96) as f32 / 96.0;
        let handles = [Font::Small, Font::Body, Font::Strong, Font::Title, Font::Icon]
            .into_iter()
            .map(|font| (font, create_font(font, scale)))
            .collect();
        // SAFETY: a memory device context, freed on drop.
        let measuring = unsafe { CreateCompatibleDC(null_mut()) };
        Fonts { scale, handles, measuring }
    }

    pub fn handle(&self, font: Font) -> HFONT {
        self.handles[&font]
    }

    /// Text width at 100% scaling.
    pub fn measure(&self, text: &str, font: Font) -> f32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: the length passed matches the text, and the old font is put back.
        unsafe {
            let old = SelectObject(self.measuring, self.handle(font));
            GetTextExtentPoint32W(self.measuring, text.as_ptr(), text.len() as i32, &mut size);
            SelectObject(self.measuring, old);
        }
        size.cx as f32 / self.scale
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        // SAFETY: these are owned here and no longer selected anywhere.
        unsafe {
            DeleteDC(self.measuring);
            for &font in self.handles.values() {
                DeleteObject(font);
            }
        }
    }
}

fn create_font(font: Font, scale: f32) -> HFONT {
    let (height, weight) = font.metrics();
    let face = wide(if font == Font::Icon { "Segoe MDL2 Assets" } else { "Segoe UI" });
    // SAFETY: the face name is null-terminated and short enough.
    unsafe {
        CreateFontW(
            -(height * scale).round() as i32,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        )
    }
}

/// An off-screen picture, so that nothing flickers.
pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let (width, height) = (width.max(1), height.max(1));
        let mut bits = null_mut();
        // SAFETY: the header describes a top-down 32-bit bitmap, and failure is checked.
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Canvas { dc, bitmap, previous, bits: bits.cast(), width, height })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap holds width x height pixels and lives as long as `self`.
        // GdiFlush finishes any drawing first.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        }
    }

    /// Draws a scene, moved up by `scroll`.
    pub fn draw<A>(&mut self, scene: &Scene<A>, scroll: f32, fonts: &Fonts, dark: bool) {
        self.pixels().fill(Tone::Surface.color(dark));
        let scale = fonts.scale;
        let place = |a: &Area| {
            // Whole pixels keep thin lines sharp.
            let (left, top) = ((a.x * scale).round(), ((a.y - scroll) * scale).round());
            let (right, bottom) = ((a.right() * scale).round(), ((a.bottom() - scroll) * scale).round());
            Area { x: left, y: top, w: right - left, h: bottom - top }
        };
        for shape in &scene.shapes {
            match shape {
                Shape::Box { area, radius, fill, outline } => {
                    let width = self.width as usize;
                    let line = scale.floor().max(1.0);
                    Pixels { data: self.pixels(), width }.rounded_box(
                        place(area),
                        radius * scale,
                        fill.map(|tone| tone.color(dark)),
                        outline.map(|tone| (tone.color(dark), line)),
                    );
                }
                Shape::Text { area, text, font, tone, align } => {
                    let at = place(area);
                    self.text(at, text, fonts.handle(*font), tone.color(dark), *align);
                }
            }
        }
    }

    fn text(&mut self, at: Area, text: &str, font: HFONT, color: u32, align: Align) {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            left: at.x as i32,
            top: at.y as i32,
            right: at.right() as i32,
            bottom: at.bottom() as i32,
        };
        let align = match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let format = align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        // SAFETY: the length matches the text, which this format never modifies in place.
        unsafe {
            let old = SelectObject(self.dc, font);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, gdi_color(color));
            DrawTextW(self.dc, text.as_ptr().cast_mut(), text.len() as i32, &mut rect, format);
            SelectObject(self.dc, old);
        }
    }

    /// Makes everything outside a fully rounded shape transparent, with smooth edges.
    pub fn cut_out_pill(&mut self) {
        let (width, height) = (self.width as usize, self.height);
        let whole = Area { x: 0.0, y: 0.0, w: width as f32, h: height as f32 };
        for (i, pixel) in self.pixels().iter_mut().enumerate() {
            let alpha = raster::coverage(i % width, i / width, whole, whole.h / 2.0);
            let part = |shift: u32| (((*pixel >> shift & 0xFF) as f32 * alpha).round() as u32) << shift;
            *pixel = ((alpha * 255.0).round() as u32) << 24 | part(16) | part(8) | part(0);
        }
    }

    pub fn copy_to(&self, dc: HDC) {
        // SAFETY: both device contexts are valid, and the size is this bitmap's.
        unsafe { BitBlt(dc, 0, 0, self.width, self.height, self.dc, 0, 0, SRCCOPY) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the bitmap is deselected before it is freed.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
