//! Жидкое стекло, общее с Outlook Widget: преломляет снимок экрана за окном.
//! Чистые вычисления без WinAPI.

/// Свойства одного пикселя линзы, зависящие только от формы карточки.
#[derive(Clone, Copy)]
struct Lens {
    cover: f32,  // доля пикселя внутри карточки
    shadow: f32, // тень снаружи
    bend: f32,   // 1 на самом краю, 0 в плоской середине
    nx: f32,     // нормаль края
    ny: f32,
    shine: f32,  // блик
}

/// Цветная волна при новом письме. `level` и `alpha` от 0 до 1.
#[derive(Clone, Copy)]
pub struct Wave { pub level: f32, pub alpha: f32, pub phase: f32, pub color: [f32; 3] }

pub struct Glass {
    pub w: usize,
    pub h: usize,
    scale: f32,
    margin: f32,
    card_h: f32,
    lens: Vec<Lens>,
    small: Vec<[f32; 3]>,
    tmp: Vec<[f32; 3]>,
}

const DOWN: usize = 4;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

fn rgb(p: u32) -> [f32; 3] {
    [(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32]
}

/// Расстояние до края скруглённого прямоугольника (внутри отрицательное).
fn distance(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let (qx, qy) = (px.abs() - hw + r, py.abs() - hh + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

impl Glass {
    /// Карточка и поле под тень в пикселях, скругление в точках при 96 DPI.
    pub fn new(card_w: usize, card_h: usize, margin: usize, radius: f32, scale: f32) -> Self {
        let (w, h) = (card_w + 2 * margin, card_h + 2 * margin);
        let (hw, hh, r) = (card_w as f32 / 2.0, card_h as f32 / 2.0, radius * scale);
        let mut lens = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (cx, cy) = (x as f32 + 0.5 - w as f32 / 2.0, y as f32 + 0.5 - h as f32 / 2.0);
                let d = distance(cx, cy, hw, hh, r);
                let gx = distance(cx + 0.5, cy, hw, hh, r) - distance(cx - 0.5, cy, hw, hh, r);
                let gy = distance(cx, cy + 0.5, hw, hh, r) - distance(cx, cy - 0.5, hw, hh, r);
                let len = gx.hypot(gy).max(1e-3);
                let (nx, ny) = (gx / len, gy / len);
                let inside = -d / scale;
                // Свет падает сверху слева; снизу справа видно его отражение изнутри.
                let light = -(nx * 0.55 + ny * 0.83);
                let facing = if light > 0.0 { light * light * 0.9 } else { light * light * 0.5 };
                let line = (-(inside - 0.9).powi(2) / 0.9).exp();
                let glow = (-inside.max(0.0) / 7.0).exp() * 0.22;
                // Тень чуть сдвинута вниз и гаснет к границе окна.
                let ds = distance(cx, cy - 5.0 * scale, hw, hh, r) / scale;
                let edge = (x.min(w - 1 - x).min(y).min(h - 1 - y)) as f32 / scale;
                lens.push(Lens {
                    cover: (0.5 - d).clamp(0.0, 1.0),
                    shadow: 0.34 * (1.0 - smooth(-8.0, margin as f32 / scale - 4.0, ds)).powi(2) * smooth(0.0, 6.0, edge),
                    bend: (1.0 - inside / 20.0).clamp(0.0, 1.0),
                    nx, ny,
                    shine: line * (0.22 + facing) + glow * facing,
                });
            }
        }
        let n = w.div_ceil(DOWN) * h.div_ceil(DOWN);
        Self { w, h, scale, margin: margin as f32, card_h: card_h as f32,
            lens, small: vec![[0.0; 3]; n], tmp: vec![[0.0; 3]; n] }
    }

    /// Размывает фон и возвращает его среднюю яркость (0..1).
    pub fn set_background(&mut self, bg: &[u32]) -> f32 {
        let (sw, sh) = (self.w.div_ceil(DOWN), self.h.div_ceil(DOWN));
        for sy in 0..sh {
            for sx in 0..sw {
                let (mut c, mut n) = ([0.0; 3], 0.0);
                for y in sy * DOWN..((sy + 1) * DOWN).min(self.h) {
                    for x in sx * DOWN..((sx + 1) * DOWN).min(self.w) {
                        let p = rgb(bg[y * self.w + x]);
                        for i in 0..3 { c[i] += p[i]; }
                        n += 1.0;
                    }
                }
                self.small[sy * sw + sx] = c.map(|v| v / n);
            }
        }
        let r = (13.0 * self.scale / DOWN as f32).round().max(1.0) as isize;
        for _ in 0..3 {
            blur(&self.small, &mut self.tmp, sw, sh, r, true);
            blur(&self.tmp, &mut self.small, sw, sh, r, false);
        }
        let sum: f32 = self.small.iter().map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).sum();
        sum / self.small.len() as f32 / 255.0
    }

    fn soft(&self, x: f32, y: f32) -> [f32; 3] {
        let (sw, sh) = (self.w.div_ceil(DOWN), self.h.div_ceil(DOWN));
        let fx = ((x + 0.5) / DOWN as f32 - 0.5).clamp(0.0, sw as f32 - 1.001);
        let fy = ((y + 0.5) / DOWN as f32 - 0.5).clamp(0.0, sh as f32 - 1.001);
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let at = |x: usize, y: usize| self.small[y * sw + x];
        let (a, b, c, d) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
        std::array::from_fn(|i| mix(mix(a[i], b[i], tx), mix(c[i], d[i], tx), ty))
    }

    fn sharp(&self, bg: &[u32], x: f32, y: f32) -> [f32; 3] {
        let fx = x.clamp(0.0, self.w as f32 - 1.001);
        let fy = y.clamp(0.0, self.h as f32 - 1.001);
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let at = |x: usize, y: usize| rgb(bg[y * self.w + x]);
        let (a, b, c, d) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
        std::array::from_fn(|i| mix(mix(a[i], b[i], tx), mix(c[i], d[i], tx), ty))
    }

    /// Рисует стекло в `out` (непрозрачно). `dark`: 0 — светлое стекло, 1 — тёмное;
    /// `density`: доля собственного цвета стекла поверх фона.
    pub fn draw(&self, bg: &[u32], out: &mut [u32], dark: f32, density: f32, wave: Option<Wave>) {
        let tint: [f32; 3] = [mix(246.0, 34.0, dark), mix(248.0, 37.0, dark), mix(253.0, 46.0, dark)];
        for y in 0..self.h {
            let down = ((y as f32 - self.margin) / self.card_h).clamp(0.0, 1.0);
            for x in 0..self.w {
                let i = y * self.w + x;
                let l = self.lens[i];
                if l.cover == 0.0 { out[i] = 0; continue; }
                let (fx, fy) = (x as f32, y as f32);
                let mut c = self.soft(fx, fy);
                if l.bend > 0.0 {
                    // Кромка работает как линза: показывает фон из глубины карточки,
                    // а красный и синий преломляются чуть по-разному.
                    let push = 30.0 * self.scale * l.bend * l.bend * l.bend;
                    let clear = smooth(0.2, 1.0, l.bend) * 0.22;
                    for (k, spread) in [0.95, 1.0, 1.05].into_iter().enumerate() {
                        let (sx, sy) = (fx - l.nx * push * spread, fy - l.ny * push * spread);
                        c[k] = mix(self.soft(sx, sy)[k], self.sharp(bg, sx, sy)[k], clear);
                    }
                }
                let grey = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                let amount = density * (1.0 - 0.35 * l.bend * l.bend);
                let sheen = (1.0 - down / 0.55).max(0.0) * mix(0.22, 0.08, dark);
                for k in 0..3 {
                    c[k] = (grey + (c[k] - grey) * 1.3).clamp(0.0, 255.0);
                    c[k] = mix(c[k], tint[k], amount);
                    c[k] = mix(c[k], 255.0, sheen);
                }
                if let Some(v) = wave {
                    let u = fx / self.w as f32;
                    let crest = 1.0 - v.level * 1.15
                        + 0.035 * (u * 9.0 + v.phase * 7.0).sin() + 0.02 * (u * 17.0 - v.phase * 9.0).sin();
                    let a = smooth(crest - 0.01, crest + 0.02, down) * v.alpha
                        * (0.55 + 0.45 * (-(down - crest).abs() * 5.0).exp());
                    for k in 0..3 { c[k] = mix(c[k], v.color[k], a); }
                }
                let s = l.shine.min(1.0) * mix(1.0, 0.75, dark);
                let q = c.map(|v| mix(v, 255.0, s).clamp(0.0, 255.0) as u32);
                out[i] = 0xFF00_0000 | q[0] << 16 | q[1] << 8 | q[2];
            }
        }
    }

    /// Вырезает карточку по форме и добавляет тень (premultiplied alpha).
    pub fn finish(&self, out: &mut [u32]) {
        for (p, l) in out.iter_mut().zip(&self.lens) {
            if l.cover == 1.0 { *p |= 0xFF00_0000; continue; }
            let a = l.cover + l.shadow * (1.0 - l.cover);
            let c = rgb(*p).map(|v| (v * l.cover) as u32);
            *p = ((a * 255.0) as u32) << 24 | c[0] << 16 | c[1] << 8 | c[2];
        }
    }
}

fn blur(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: isize, horizontal: bool) {
    let (lines, len, step, stride) = if horizontal { (h, w, 1, w) } else { (w, h, w, 1) };
    let k = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let at = |i: isize| src[line * stride + i.clamp(0, len as isize - 1) as usize * step];
        let mut sum = [0.0f32; 3];
        for i in -r..=r { for c in 0..3 { sum[c] += at(i)[c]; } }
        for i in 0..len as isize {
            dst[line * stride + i as usize * step] = sum.map(|v| v * k);
            let (add, sub) = (at(i + r + 1), at(i - r));
            for c in 0..3 { sum[c] += add[c] - sub[c]; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_transparent_and_centre_is_opaque() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut g = Glass::new((270.0 * scale) as usize, (161.0 * scale) as usize, (22.0 * scale) as usize, 24.0, scale);
            let bg = vec![0xFF336699; g.w * g.h];
            let mut out = vec![0; g.w * g.h];
            g.set_background(&bg);
            g.draw(&bg, &mut out, 0.0, 0.6, None);
            g.finish(&mut out);
            assert_eq!(out[0], 0);
            assert_eq!(out[g.h / 2 * g.w + g.w / 2] >> 24, 255);
            // premultiplied: цвет не ярче альфы
            assert!(out.iter().all(|p| rgb(*p).iter().all(|c| *c as u32 <= (p >> 24) + 1)));
        }
    }

    #[test]
    fn reports_background_brightness() {
        let mut g = Glass::new(270, 160, 22, 24.0, 1.0);
        let n = g.w * g.h;
        assert!(g.set_background(&vec![0xFFFFFFFF; n]) > 0.99);
        assert!(g.set_background(&vec![0xFF000000; n]) < 0.01);
    }

    /// С PREVIEW_DIR сохраняет стекло на искусственных обоях: снять виджет с экрана нельзя.
    #[test]
    fn draws_over_wallpaper() {
        for (name, dark) in [("glass-dark", 1.0), ("glass-light", 0.0)] {
            let mut g = Glass::new(270, 470, 22, 24.0, 1.0);
            let bg: Vec<u32> = (0..g.w * g.h).map(|i| {
                let (x, y) = ((i % g.w) as f32 / g.w as f32, (i / g.w) as f32 / g.w as f32);
                let s = (x * 4.0 + (y * 3.0).sin() * 1.6).sin() * 0.5 + 0.5;
                let c = if dark > 0.5 { [24.0 + 70.0 * s, 34.0 + 50.0 * (1.0 - s), 84.0 + 90.0 * (1.0 - s)] } else { [250.0 - 70.0 * s, 205.0 + 25.0 * s, 190.0 + 60.0 * s] };
                0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
            }).collect();
            let light = g.set_background(&bg);
            assert_eq!(light < 0.5, dark > 0.5);
            let mut out = vec![0; g.w * g.h];
            g.draw(&bg, &mut out, dark, 0.64, None);
            g.finish(&mut out);
            if let Ok(dir) = std::env::var("PREVIEW_DIR") {
                let rgb: Vec<u8> = out.iter().zip(&bg).flat_map(|(f, b)| {
                    let (f_, b_, k) = (rgb(*f), rgb(*b), 1.0 - (f >> 24) as f32 / 255.0);
                    [0, 1, 2].map(|i| (f_[i] + b_[i] * k).min(255.0) as u8)
                }).collect();
                let file = std::fs::File::create(format!("{dir}/{name}.png")).unwrap();
                let mut png = png::Encoder::new(file, g.w as u32, g.h as u32);
                png.set_color(png::ColorType::Rgb);
                png.write_header().unwrap().write_image_data(&rgb).unwrap();
            }
        }
    }
}
