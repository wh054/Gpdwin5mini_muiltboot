//! 文字渲染器：优先使用 ESP 上的 TTF 字体（支持中文，ab_glyph 栅格化并缓存），
//! 若找不到字体文件则自动退回到内置的 8x8 ASCII 位图字体。

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use font8x8::{BASIC_FONTS, UnicodeFonts};

use crate::gfx::{Canvas, Color};
use crate::plog;

struct CachedGlyph {
    w: u16,
    h: u16,
    x_off: i16,
    y_off: i16,
    advance: i16,
    alpha: Vec<u8>,
}

pub struct TextRenderer {
    font: Option<FontVec>,
    cache: BTreeMap<(char, u16), CachedGlyph>,
}

impl TextRenderer {
    pub fn new(ttf_bytes: Option<Vec<u8>>) -> Self {
        let font = match ttf_bytes {
            Some(bytes) => match FontVec::try_from_vec(bytes) {
                Ok(f) => {
                    plog!("text: loaded TTF font");
                    Some(f)
                }
                Err(_) => {
                    plog!("text: failed to parse TTF font, falling back to 8x8");
                    None
                }
            },
            None => {
                plog!("text: no TTF font found, using built-in 8x8 fallback");
                None
            }
        };
        Self {
            font,
            cache: BTreeMap::new(),
        }
    }

    pub fn has_ttf(&self) -> bool {
        self.font.is_some()
    }

    fn rasterize(&mut self, ch: char, px_u16: u16) -> Option<&CachedGlyph> {
        let key = (ch, px_u16);
        if !self.cache.contains_key(&key) {
            let font = self.font.as_ref()?;
            let scale = PxScale::from(px_u16 as f32);
            let scaled = font.as_scaled(scale);
            let gid = font.glyph_id(ch);
            let advance = libm::roundf(scaled.h_advance(gid)) as i16;
            let ascent = scaled.ascent();
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(0.0, ascent));

            let entry = if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let w = bounds.width().max(0.0) as u16;
                let h = bounds.height().max(0.0) as u16;
                let mut alpha = alloc::vec![0u8; (w as usize) * (h as usize)];
                if w > 0 && h > 0 {
                    outlined.draw(|gx, gy, cov| {
                        let idx = (gy as usize) * (w as usize) + (gx as usize);
                        if idx < alpha.len() {
                            alpha[idx] = (cov.clamp(0.0, 1.0) * 255.0) as u8;
                        }
                    });
                }
                CachedGlyph {
                    w,
                    h,
                    x_off: bounds.min.x as i16,
                    y_off: bounds.min.y as i16,
                    advance,
                    alpha,
                }
            } else {
                CachedGlyph {
                    w: 0,
                    h: 0,
                    x_off: 0,
                    y_off: 0,
                    advance,
                    alpha: Vec::new(),
                }
            };
            self.cache.insert(key, entry);
        }
        self.cache.get(&key)
    }

    pub fn measure_width(&mut self, text: &str, px: f32) -> i32 {
        let px_u16 = (libm::roundf(px) as i32).clamp(8, 128) as u16;
        if self.font.is_some() {
            let mut w = 0i32;
            for ch in text.chars() {
                if let Some(g) = self.rasterize(ch, px_u16) {
                    w += g.advance as i32;
                }
            }
            w
        } else {
            let scale = ((px_u16 / 8).max(1)) as i32;
            (text.chars().count() as i32) * 8 * scale
        }
    }

    pub fn draw_text(&mut self, canvas: &mut Canvas, x: i32, y: i32, text: &str, px: f32, color: Color) {
        let px_u16 = (libm::roundf(px) as i32).clamp(8, 128) as u16;
        if self.font.is_some() {
            let mut pen_x = x;
            for ch in text.chars() {
                if let Some(g) = self.rasterize(ch, px_u16) {
                    let gx = pen_x + g.x_off as i32;
                    let gy = y + g.y_off as i32;
                    let gw = g.w as usize;
                    let gh = g.h as usize;
                    for row in 0..gh {
                        for col in 0..gw {
                            let a = g.alpha[row * gw + col];
                            if a > 0 {
                                canvas.blend_pixel(gx + col as i32, gy + row as i32, color, a);
                            }
                        }
                    }
                    pen_x += g.advance as i32;
                }
            }
        } else {
            let scale = ((px_u16 / 8).max(1)) as i32;
            let mut pen_x = x;
            for ch in text.chars() {
                let glyph = BASIC_FONTS.get(ch).unwrap_or_else(|| {
                    BASIC_FONTS.get('?').unwrap_or([0; 8])
                });
                for (row, bits) in glyph.iter().enumerate() {
                    for col in 0..8 {
                        if (bits >> col) & 1 != 0 {
                            canvas.fill_rect(
                                pen_x + (col as i32) * scale,
                                y + (row as i32) * scale,
                                scale,
                                scale,
                                color,
                            );
                        }
                    }
                }
                pen_x += 8 * scale;
            }
        }
    }

    /// 简单自动换行绘制（按像素宽度折行，支持中英文混排）。
    pub fn draw_wrapped(
        &mut self,
        canvas: &mut Canvas,
        x: i32,
        y: i32,
        max_w: i32,
        text: &str,
        px: f32,
        line_h: i32,
        color: Color,
    ) {
        let mut cy = y;
        for para in text.lines() {
            let mut line = alloc::string::String::new();
            for ch in para.chars() {
                line.push(ch);
                if self.measure_width(&line, px) > max_w && line.chars().count() > 1 {
                    line.pop();
                    self.draw_text(canvas, x, cy, &line, px, color);
                    cy += line_h;
                    line.clear();
                    line.push(ch);
                }
            }
            if !line.is_empty() {
                self.draw_text(canvas, x, cy, &line, px, color);
                cy += line_h;
            }
        }
    }
}
