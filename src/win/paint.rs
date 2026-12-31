//! A picture with smooth edges and transparency, through GDI+. Lengths are at 96 DPI and are scaled here.
use super::wide;
use std::{ptr::null_mut, sync::Once};
use windows_sys::Win32::{
    Graphics::{Gdi::*, GdiPlus::*},
    UI::WindowsAndMessaging::HICON,
};

/// 32 bits per pixel, colours already multiplied by alpha, as UpdateLayeredWindow wants them.
const PARGB: i32 = 0x000E_200B;

/// 0xAARRGGBB
pub type Colour = u32;

pub const fn alpha(c: Colour, percent: u32) -> Colour {
    c & 0xFF_FFFF | (255 * percent / 100) << 24
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn has(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
    /// From the top left, over several lines.
    Wrap,
}

pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    /// Holds the bitmap, for BitBlt and UpdateLayeredWindow.
    pub dc: HDC,
    /// Bold text is really bold, for the very small digits in the tray.
    pub heavy: bool,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    image: *mut GpBitmap,
    graphics: *mut GpGraphics,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all of it was made in `new` and is used by nobody else.
        unsafe {
            GdipDeleteGraphics(self.graphics);
            GdipDisposeImage(self.image.cast());
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Canvas {
    /// Transparent at first. None if Windows is out of memory for pictures.
    pub fn new(width: i32, height: i32, scale: f32) -> Option<Self> {
        static START: Once = Once::new();
        // SAFETY: `bits` holds width * height pixels and lives as long as the bitmap, which outlives `image`.
        unsafe {
            START.call_once(|| {
                let mut input: GdiplusStartupInput = std::mem::zeroed();
                input.GdiplusVersion = 1;
                let mut token = 0;
                GdiplusStartup(&mut token, &input, null_mut());
            });
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let before = SelectObject(dc, bitmap);
            let (mut image, mut graphics) = (null_mut(), null_mut());
            GdipCreateBitmapFromScan0(width, height, width * 4, PARGB, bits.cast(), &mut image);
            GdipGetImageGraphicsContext(image.cast(), &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
            Some(Self { width, height, scale, dc, heavy: false, bitmap, before, image, graphics })
        }
    }

    /// Waits until everything is in the bitmap, for those who take it from `dc`.
    pub fn finish(&self) {
        // SAFETY: `graphics` is ours.
        unsafe { GdipFlush(self.graphics, FlushIntentionSync) };
    }

    fn brush(c: Colour, work: impl FnOnce(*mut GpBrush)) {
        let mut b = null_mut();
        // SAFETY: made and released here.
        unsafe {
            GdipCreateSolidFill(c, &mut b);
            work(b.cast());
            GdipDeleteBrush(b.cast());
        }
    }

    pub fn fill(&self, a: Area, c: Colour) {
        // To whole pixels, so that the edges are sharp.
        let p = |v: f32| (v * self.scale).round();
        let (x, y) = (p(a.x), p(a.y));
        // SAFETY: plain calls with objects of our own.
        Self::brush(c, |b| unsafe {
            GdipFillRectangle(
                self.graphics,
                b,
                x,
                y,
                (p(a.x + a.w) - x).max(1.0),
                (p(a.y + a.h) - y).max(1.0),
            );
        });
    }

    /// With round corners.
    pub fn round(&self, a: Area, radius: f32, c: Colour) {
        let s = self.scale;
        let (x, y, w, h) = (a.x * s, a.y * s, a.w * s, a.h * s);
        let d = (radius * 2.0 * s).min(w).min(h);
        // SAFETY: the path is made and released here.
        Self::brush(c, |b| unsafe {
            let mut path = null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            GdipFillPath(self.graphics, b, path);
            GdipDeletePath(path);
        });
    }

    fn points(&self, p: &[(f32, f32)]) -> Vec<PointF> {
        p.iter().map(|(x, y)| PointF { X: x * self.scale, Y: y * self.scale }).collect()
    }

    pub fn lines(&self, points: &[(f32, f32)], width: f32, c: Colour) {
        if let [(x, y)] = *points {
            // A single reading between two gaps would not be seen as a line.
            return self.round(Area::new(x - width / 2.0, y - width / 2.0, width, width), width / 2.0, c);
        }
        if points.is_empty() {
            return;
        }
        let p = self.points(points);
        // SAFETY: the pen is made and released here, and the count is that of the points.
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(c, width * self.scale, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.graphics, pen, p.as_ptr(), p.len() as i32);
            GdipDeletePen(pen);
        }
    }

    pub fn shape(&self, points: &[(f32, f32)], c: Colour) {
        let p = self.points(points);
        // SAFETY: the count is that of the points.
        Self::brush(c, |b| unsafe {
            GdipFillPolygon(self.graphics, b, p.as_ptr(), p.len() as i32, FillModeAlternate);
        });
    }

    fn with_font<T>(
        &self,
        px: f32,
        bold: bool,
        align: Align,
        work: impl FnOnce(*mut GpFont, *mut GpStringFormat) -> T,
    ) -> T {
        let name = wide(if bold && !self.heavy { "Segoe UI Semibold" } else { "Segoe UI" });
        let (mut family, mut font, mut plain, mut format) = (null_mut(), null_mut(), null_mut(), null_mut());
        // SAFETY: made and released here, except `plain`, which belongs to GDI+.
        unsafe {
            if GdipCreateFontFamilyFromName(name.as_ptr(), null_mut(), &mut family) != 0 {
                GdipGetGenericFontFamilySansSerif(&mut family);
            }
            GdipCreateFont(
                family,
                px * self.scale,
                if bold && self.heavy { FontStyleBold } else { FontStyleRegular },
                UnitPixel,
                &mut font,
            );
            GdipStringFormatGetGenericTypographic(&mut plain);
            GdipCloneStringFormat(plain, &mut format);
            if align == Align::Wrap {
                GdipSetStringFormatFlags(format, 0);
                GdipSetStringFormatTrimming(format, StringTrimmingEllipsisWord);
            } else {
                GdipSetStringFormatFlags(
                    format,
                    StringFormatFlagsNoWrap
                        | StringFormatFlagsNoClip
                        | StringFormatFlagsMeasureTrailingSpaces,
                );
                GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
                GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
                let a = match align {
                    Align::Centre => StringAlignmentCenter,
                    Align::Right => StringAlignmentFar,
                    _ => StringAlignmentNear,
                };
                GdipSetStringFormatAlign(format, a);
            }
            let result = work(font, format);
            GdipDeleteStringFormat(format);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
            result
        }
    }

    /// In the middle of the area's height, unless it wraps.
    pub fn text(&self, s: &str, a: Area, px: f32, bold: bool, c: Colour, align: Align) {
        let w = wide(s);
        let k = self.scale;
        self.with_font(px, bold, align, |font, format| {
            let r = RectF { X: (a.x * k).round(), Y: (a.y * k).round(), Width: a.w * k, Height: a.h * k };
            // SAFETY: the text ends with a zero, and everything outlives the call.
            Self::brush(c, |b| unsafe {
                GdipDrawString(self.graphics, w.as_ptr(), -1, font, &r, format, b);
            });
        });
    }

    pub fn text_width(&self, s: &str, px: f32, bold: bool) -> f32 {
        let w = wide(s);
        let all = RectF { X: 0.0, Y: 0.0, Width: 10_000.0, Height: 1000.0 };
        let mut found = all;
        self.with_font(px, bold, Align::Left, |font, format| {
            // SAFETY: as in `text`; the counts are not asked for.
            unsafe {
                GdipMeasureString(
                    self.graphics,
                    w.as_ptr(),
                    -1,
                    font,
                    &all,
                    format,
                    &mut found,
                    null_mut(),
                    null_mut(),
                );
            }
        });
        found.Width / self.scale
    }

    pub fn icon(&self) -> HICON {
        self.finish();
        let mut icon = null_mut();
        // SAFETY: the caller gets the icon and destroys it.
        unsafe { GdipCreateHICONFromBitmap(self.image, &mut icon) };
        icon
    }

    #[cfg(test)]
    pub fn png(&self, file: &std::path::Path) {
        let png = windows_sys::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        self.finish();
        // SAFETY: as in `text`.
        let e = unsafe {
            GdipSaveImageToFile(
                self.image.cast(),
                wide(file.to_str().unwrap()).as_ptr(),
                &png,
                std::ptr::null(),
            )
        };
        assert_eq!(e, 0);
    }
    /// Puts another picture on this one, in pixels.
    pub fn put(&self, other: &Canvas, x: i32, y: i32) {
        other.finish();
        // SAFETY: both images are alive.
        unsafe { GdipDrawImageRectI(self.graphics, other.image.cast(), x, y, other.width, other.height) };
    }

    /// The same, larger, with its pixels to be seen.
    #[cfg(test)]
    pub fn put_large(&self, other: &Canvas, x: i32, y: i32, times: i32) {
        other.finish();
        // SAFETY: as in `put`.
        unsafe {
            GdipSetInterpolationMode(self.graphics, InterpolationModeNearestNeighbor);
            GdipDrawImageRectI(
                self.graphics,
                other.image.cast(),
                x,
                y,
                other.width * times,
                other.height * times,
            );
        }
    }
}
