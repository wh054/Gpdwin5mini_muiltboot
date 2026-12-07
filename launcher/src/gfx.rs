//! 软渲染画布 + UEFI GOP 显示输出（支持 0/90/180/270° 旋转、像素混合、抗锯齿圆角与椭圆）。

use alloc::vec;
use alloc::vec::Vec;
use uefi::boot::{self, OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol};
use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion, GraphicsOutput, PixelFormat};

use crate::config::Resolution;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    #[inline]
    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    #[inline]
    pub const fn from_u32(v: u32) -> Self {
        Self {
            r: ((v >> 16) & 0xff) as u8,
            g: ((v >> 8) & 0xff) as u8,
            b: (v & 0xff) as u8,
        }
    }

    #[inline]
    pub fn blend(fg: Self, bg: Self, alpha: u8) -> Self {
        if alpha == 0 {
            return bg;
        }
        if alpha == 255 {
            return fg;
        }
        let a = alpha as u32;
        let inv = 255 - a;
        Self {
            r: ((fg.r as u32 * a + bg.r as u32 * inv + 127) / 255) as u8,
            g: ((fg.g as u32 * a + bg.g as u32 * inv + 127) / 255) as u8,
            b: ((fg.b as u32 * a + bg.b as u32 * inv + 127) / 255) as u8,
        }
    }
}

pub struct Display {
    pub gop: ScopedProtocol<GraphicsOutput>,
    pub phys_w: usize,
    pub phys_h: usize,
    pub stride: usize,
    pub format: PixelFormat,
    pub rotation: u32,
}

impl Display {
    pub fn init(res_cfg: Resolution, rotation: u32) -> Option<Self> {
        let handle = boot::get_handle_for_protocol::<GraphicsOutput>().ok()?;
        // 使用 GetProtocol 而非 Exclusive，避免影响子引导程序（如 Windows bootmgfw/winload）接管 GOP
        let mut gop = unsafe {
            boot::open_protocol::<GraphicsOutput>(
                OpenProtocolParams {
                    handle,
                    agent: boot::image_handle(),
                    controller: None,
                },
                OpenProtocolAttributes::GetProtocol,
            )
        }
        .ok()?;

        match res_cfg {
            Resolution::Keep => {}
            Resolution::Max => {
                let mut best = None;
                let mut best_area = 0usize;
                for m in gop.modes() {
                    let (w, h) = m.info().resolution();
                    let fmt = m.info().pixel_format();
                    if fmt == PixelFormat::BltOnly {
                        continue;
                    }
                    let area = w.saturating_mul(h);
                    if area > best_area {
                        best_area = area;
                        best = Some(m);
                    }
                }
                if let Some(m) = best {
                    let _ = gop.set_mode(&m);
                }
            }
            Resolution::Fixed(tw, th) => {
                let target = gop
                    .modes()
                    .find(|m| m.info().resolution() == (tw, th));
                if let Some(m) = target {
                    let _ = gop.set_mode(&m);
                }
            }
        }

        let info = gop.current_mode_info();
        let (phys_w, phys_h) = info.resolution();
        Some(Self {
            gop,
            phys_w,
            phys_h,
            stride: info.stride(),
            format: info.pixel_format(),
            rotation,
        })
    }

    pub fn logical_size(&self) -> (usize, usize) {
        if self.rotation == 90 || self.rotation == 270 {
            (self.phys_h, self.phys_w)
        } else {
            (self.phys_w, self.phys_h)
        }
    }
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// 存储为 `0x00RRGGBB`
    pub buf: Vec<u32>,
    row_scratch: Vec<u32>,
    blt_scratch: Vec<BltPixel>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            buf: vec![0; w.saturating_mul(h)],
            row_scratch: Vec::new(),
            blt_scratch: Vec::new(),
        }
    }

    pub fn clear(&mut self, c: Color) {
        self.buf.fill(c.to_u32());
    }

    #[inline]
    pub fn put_pixel(&mut self, x: i32, y: i32, c: Color) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.buf[y as usize * self.w + x as usize] = c.to_u32();
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, c: Color, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let idx = y as usize * self.w + x as usize;
            if alpha == 255 {
                self.buf[idx] = c.to_u32();
            } else {
                let bg = Color::from_u32(self.buf[idx]);
                self.buf[idx] = Color::blend(c, bg, alpha).to_u32();
            }
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.w as i32).max(0) as usize;
        let y1 = (y + h).min(self.h as i32).max(0) as usize;
        let packed = c.to_u32();
        for yy in y0..y1 {
            let row = yy * self.w;
            self.buf[row + x0..row + x1].fill(packed);
        }
    }

    pub fn hline(&mut self, x: i32, y: i32, w: i32, c: Color) {
        self.fill_rect(x, y, w, 1, c);
    }

    pub fn vline(&mut self, x: i32, y: i32, h: i32, c: Color) {
        self.fill_rect(x, y, 1, h, c);
    }

    /// 带圆角的实心矩形（简单 SDF 抗锯齿边缘）。
    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.min(w / 2).min(h / 2).max(0);
        if r == 0 {
            self.fill_rect(x, y, w, h, c);
            return;
        }
        // 中间直条快速填充
        self.fill_rect(x, y + r, w, h - 2 * r, c);
        self.fill_rect(x + r, y, w - 2 * r, r, c);
        self.fill_rect(x + r, y + h - r, w - 2 * r, r, c);

        let rf = r as f32;
        for dy in 0..r {
            for dx in 0..r {
                let fx = (r - dx) as f32 - 0.5;
                let fy = (r - dy) as f32 - 0.5;
                let dist = libm::sqrtf(fx * fx + fy * fy);
                let cov = (rf + 0.5 - dist).clamp(0.0, 1.0);
                let a = (cov * 255.0) as u8;
                if a > 0 {
                    self.blend_pixel(x + dx, y + dy, c, a);
                    self.blend_pixel(x + w - 1 - dx, y + dy, c, a);
                    self.blend_pixel(x + dx, y + h - 1 - dy, c, a);
                    self.blend_pixel(x + w - 1 - dx, y + h - 1 - dy, c, a);
                }
            }
        }
    }

    /// 圆角矩形描边。
    pub fn stroke_rounded_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        thickness: i32,
        c: Color,
    ) {
        if w <= 0 || h <= 0 || thickness <= 0 {
            return;
        }
        let t = thickness.min(w / 2).min(h / 2);
        let r = r.min(w / 2).min(h / 2).max(0);
        // 四条直边
        self.fill_rect(x + r, y, w - 2 * r, t, c);
        self.fill_rect(x + r, y + h - t, w - 2 * r, t, c);
        self.fill_rect(x, y + r, t, h - 2 * r, c);
        self.fill_rect(x + w - t, y + r, t, h - 2 * r, c);

        if r == 0 {
            return;
        }
        let r_out = r as f32;
        let r_in = (r - t).max(0) as f32;
        for dy in 0..r {
            for dx in 0..r {
                let fx = (r - dx) as f32 - 0.5;
                let fy = (r - dy) as f32 - 0.5;
                let dist = libm::sqrtf(fx * fx + fy * fy);
                let cov_out = (r_out + 0.5 - dist).clamp(0.0, 1.0);
                let cov_in = if t >= r {
                    0.0
                } else {
                    (r_in + 0.5 - dist).clamp(0.0, 1.0)
                };
                let cov = (cov_out - cov_in).clamp(0.0, 1.0);
                let a = (cov * 255.0) as u8;
                if a > 0 {
                    self.blend_pixel(x + dx, y + dy, c, a);
                    self.blend_pixel(x + w - 1 - dx, y + dy, c, a);
                    self.blend_pixel(x + dx, y + h - 1 - dy, c, a);
                    self.blend_pixel(x + w - 1 - dx, y + h - 1 - dy, c, a);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        let rf = r as f32;
        for dy in -r..=r {
            for dx in -r..=r {
                let d = libm::sqrtf((dx * dx + dy * dy) as f32);
                let cov = (rf + 0.5 - d).clamp(0.0, 1.0);
                let a = (cov * 255.0) as u8;
                if a > 0 {
                    self.blend_pixel(cx + dx, cy + dy, c, a);
                }
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        let rf = r as f32;
        for dy in -(r + 1)..=(r + 1) {
            for dx in -(r + 1)..=(r + 1) {
                let d = libm::sqrtf((dx * dx + dy * dy) as f32);
                let diff = libm::fabsf(d - rf);
                let cov = (1.1 - diff).clamp(0.0, 1.0);
                let a = (cov * 255.0) as u8;
                if a > 0 {
                    self.blend_pixel(cx + dx, cy + dy, c, a);
                }
            }
        }
    }

    /// 绘制旋转后的椭圆轮廓（用于右侧星轨装饰）。
    pub fn draw_tilted_ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        angle_rad: f32,
        c: Color,
    ) {
        let steps = 360;
        let cos_a = libm::cosf(angle_rad);
        let sin_a = libm::sinf(angle_rad);
        for i in 0..steps {
            let t = (i as f32 / steps as f32) * core::f32::consts::TAU;
            let lx = rx * libm::cosf(t);
            let ly = ry * libm::sinf(t);
            let px = cx + lx * cos_a - ly * sin_a;
            let py = cy + lx * sin_a + ly * cos_a;
            self.blend_pixel(libm::roundf(px) as i32, libm::roundf(py) as i32, c, 210);
        }
    }

    /// 仅把指定逻辑矩形区域提交到物理显存（用于 60fps+ 滑动动画时的极速局部刷新）。
    pub fn present_rect(&mut self, disp: &mut Display, rx: i32, ry: i32, rw: i32, rh: i32) {
        // 旋转或 Bitmask/BltOnly 场景直接退回全屏提交
        if disp.rotation != 0
            || !matches!(disp.format, PixelFormat::Bgr | PixelFormat::Rgb)
        {
            self.present_with_brightness(disp, 255);
            return;
        }
        let pw = disp.phys_w;
        let ph = disp.phys_h;
        let lw = self.w;
        let lh = self.h;
        let x0 = rx.max(0) as usize;
        let y0 = ry.max(0) as usize;
        let x1 = (rx + rw).max(0) as usize;
        let y1 = (ry + rh).max(0) as usize;
        let x1 = x1.min(pw).min(lw);
        let y1 = y1.min(ph).min(lh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let copy_w = x1 - x0;
        let is_rgb = disp.format == PixelFormat::Rgb;
        let stride = disp.stride;
        let mut fb = disp.gop.frame_buffer();
        let fb_ptr = fb.as_mut_ptr() as *mut u32;
        let fb_u32_len = fb.size() / 4;

        if !is_rgb {
            for py in y0..y1 {
                let row_off = py * stride + x0;
                if row_off + copy_w > fb_u32_len {
                    break;
                }
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        self.buf.as_ptr().add(py * lw + x0),
                        fb_ptr.add(row_off),
                        copy_w,
                    );
                }
            }
        } else {
            if self.row_scratch.len() < copy_w {
                self.row_scratch.resize(copy_w, 0);
            }
            for py in y0..y1 {
                let row_off = py * stride + x0;
                if row_off + copy_w > fb_u32_len {
                    break;
                }
                let src = &self.buf[py * lw + x0..py * lw + x1];
                for (i, &v) in src.iter().enumerate() {
                    self.row_scratch[i] =
                        ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
                }
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        self.row_scratch.as_ptr(),
                        fb_ptr.add(row_off),
                        copy_w,
                    );
                }
            }
        }
    }

    /// 把逻辑画布呈现到物理屏幕（处理旋转与 GOP 像素格式）。
    pub fn present(&mut self, disp: &mut Display) {
        self.present_with_brightness(disp, 255);
    }

    /// 以指定亮度系数（0=纯黑，255=原亮度）呈现画布到物理屏幕，用于 60fps 平滑淡入/淡出。
    pub fn present_with_brightness(&mut self, disp: &mut Display, brightness: u8) {
        let pw = disp.phys_w;
        let ph = disp.phys_h;
        let rot = disp.rotation;
        let lw = self.w;
        let lh = self.h;

        #[inline(always)]
        fn scale_rgb(v: u32, mul: u32) -> u32 {
            let r = (((v >> 16) & 0xff) * mul) >> 8;
            let g = (((v >> 8) & 0xff) * mul) >> 8;
            let b = ((v & 0xff) * mul) >> 8;
            (r << 16) | (g << 8) | b
        }

        let map_pixel = |buf: &[u32], px: usize, py: usize| -> u32 {
            let (lx, ly) = match rot {
                90 => (py, lh.saturating_sub(1 + px)),
                180 => (lw.saturating_sub(1 + px), lh.saturating_sub(1 + py)),
                270 => (lw.saturating_sub(1 + py), px),
                _ => (px, py),
            };
            if lx < lw && ly < lh {
                buf[ly * lw + lx]
            } else {
                0
            }
        };

        match disp.format {
            PixelFormat::Bgr | PixelFormat::Rgb => {
                let is_rgb = disp.format == PixelFormat::Rgb;
                let stride = disp.stride;
                let mut fb = disp.gop.frame_buffer();
                let fb_ptr = fb.as_mut_ptr() as *mut u32;
                let fb_u32_len = fb.size() / 4;

                if brightness == 0 {
                    for py in 0..ph {
                        let row_off = py * stride;
                        if row_off + pw > fb_u32_len {
                            break;
                        }
                        unsafe {
                            core::ptr::write_bytes(fb_ptr.add(row_off), 0, pw);
                        }
                    }
                    return;
                }

                if rot == 0 && !is_rgb && brightness == 255 {
                    if stride == pw && self.buf.len() <= fb_u32_len {
                        unsafe {
                            core::ptr::copy_nonoverlapping(self.buf.as_ptr(), fb_ptr, self.buf.len());
                        }
                        return;
                    }
                    let copy_w = pw.min(lw);
                    for py in 0..ph.min(lh) {
                        let row_off = py * stride;
                        if row_off + copy_w > fb_u32_len {
                            break;
                        }
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                self.buf.as_ptr().add(py * lw),
                                fb_ptr.add(row_off),
                                copy_w,
                            );
                        }
                    }
                    return;
                }

                if self.row_scratch.len() != pw {
                    self.row_scratch.resize(pw, 0);
                }
                let mul = (brightness as u32) + 1;
                let do_fade = brightness < 255;

                for py in 0..ph {
                    let row_off = py * stride;
                    if row_off + pw > fb_u32_len {
                        break;
                    }
                    if rot == 0 && py < lh {
                        let src_row = &self.buf[py * lw..(py * lw + pw.min(lw))];
                        for (px, &raw) in src_row.iter().enumerate() {
                            let v = if do_fade { scale_rgb(raw, mul) } else { raw };
                            self.row_scratch[px] = if is_rgb {
                                ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff)
                            } else {
                                v
                            };
                        }
                        for px in src_row.len()..pw {
                            self.row_scratch[px] = 0;
                        }
                    } else {
                        for px in 0..pw {
                            let raw = map_pixel(&self.buf, px, py);
                            let v = if do_fade { scale_rgb(raw, mul) } else { raw };
                            self.row_scratch[px] = if is_rgb {
                                ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff)
                            } else {
                                v
                            };
                        }
                    }
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            self.row_scratch.as_ptr(),
                            fb_ptr.add(row_off),
                            pw,
                        );
                    }
                }
            }
            PixelFormat::Bitmask | PixelFormat::BltOnly => {
                if brightness == 0 {
                    let _ = disp.gop.blt(BltOp::VideoFill {
                        color: BltPixel::new(0, 0, 0),
                        dest: (0, 0),
                        dims: (pw, ph),
                    });
                    return;
                }
                let total = pw * ph;
                if self.blt_scratch.len() != total {
                    self.blt_scratch.resize(total, BltPixel::new(0, 0, 0));
                }
                let mul = (brightness as u32) + 1;
                let do_fade = brightness < 255;
                for py in 0..ph {
                    for px in 0..pw {
                        let raw = map_pixel(&self.buf, px, py);
                        let v = if do_fade { scale_rgb(raw, mul) } else { raw };
                        let c = Color::from_u32(v);
                        self.blt_scratch[py * pw + px] = BltPixel::new(c.r, c.g, c.b);
                    }
                }
                let _ = disp.gop.blt(BltOp::BufferToVideo {
                    buffer: &self.blt_scratch,
                    src: BltRegion::Full,
                    dest: (0, 0),
                    dims: (pw, ph),
                });
            }
        }
    }
}
