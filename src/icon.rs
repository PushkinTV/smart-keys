//! Рисует иконки программы. Отдельных картинок нет: одна и та же клавиатура нужна в
//! трее каждой системы, в разных размерах и в двух состояниях.

/// Клавиатура для трея.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tray {
    /// Зелёная.
    On,
    /// Серая.
    Paused,
    /// Чёрный рисунок на прозрачном: его цвет система подбирает сама (macOS).
    Template,
    TemplatePaused,
}

type Rgba = [f32; 4];

const GREEN: Rgba = [0.086, 0.639, 0.290, 1.0];
const GREEN_TOP: Rgba = [0.161, 0.784, 0.392, 1.0];
const GREEN_BOTTOM: Rgba = [0.067, 0.478, 0.227, 1.0];
const GREY: Rgba = [0.392, 0.455, 0.545, 1.0];
const WHITE: Rgba = [1.0; 4];
const BLACK: Rgba = [0.0, 0.0, 0.0, 1.0];

/// Прямоугольник со скруглёнными углами.
#[derive(Clone, Copy)]
struct Slab {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl Slab {
    fn contains(&self, x: f32, y: f32) -> bool {
        let r = self.r.min(self.w / 2.0).min(self.h / 2.0);
        let dx = (self.x + r - x).max(x - (self.x + self.w - r)).max(0.0);
        let dy = (self.y + r - y).max(y - (self.y + self.h - r)).max(0.0);
        if x < self.x || y < self.y || x > self.x + self.w || y > self.y + self.h {
            return false;
        }
        dx * dx + dy * dy <= r * r + 1e-6
    }
}

/// Закрашивает холст функцией «цвет в точке», сглаживая края.
fn render(size: u32, color_at: impl Fn(f32, f32) -> Rgba) -> Vec<u8> {
    const GRID: u32 = 6;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0f32; 4];
            for sy in 0..GRID {
                for sx in 0..GRID {
                    let at = |p: u32, s: u32| p as f32 + (s as f32 + 0.5) / GRID as f32;
                    let c = color_at(at(x, sx), at(y, sy));
                    // Прозрачные точки не должны подмешивать свой цвет.
                    (0..3).for_each(|i| sum[i] += c[i] * c[3]);
                    sum[3] += c[3];
                }
            }
            let alpha = sum[3];
            for part in &sum[..3] {
                out.push(if alpha > 0.0 { (part / alpha * 255.0).round() as u8 } else { 0 });
            }
            out.push((alpha / (GRID * GRID) as f32 * 255.0).round() as u8);
        }
    }
    out
}

/// Клавиатура по целым точкам: в трее каждая на счету, и размытые края заметны.
/// Размер → сторона клавиши, промежуток, поля сбоку и сверху, просвет над пробелом.
const TRAY_GRIDS: [(u32, [u32; 5]); 7] = [
    (16, [2, 1, 2, 2, 2]),
    (18, [2, 2, 2, 3, 2]),
    (20, [2, 2, 2, 3, 2]),
    (22, [3, 2, 2, 3, 2]),
    (24, [3, 2, 2, 3, 2]),
    (28, [4, 2, 3, 3, 2]),
    (32, [4, 2, 4, 4, 4]),
];

fn tray_shapes(size: u32) -> (Slab, Vec<Slab>) {
    let (base, grid) = TRAY_GRIDS
        .into_iter()
        .rev()
        .find(|(base, _)| size % base == 0)
        .unwrap_or_else(|| TRAY_GRIDS.into_iter().rev().find(|(base, _)| *base <= size).unwrap_or(TRAY_GRIDS[0]));
    let k = size as f32 / base as f32;
    let [key, gap, side, top, space] = grid.map(|v| v as f32 * k);
    let s = size as f32;
    let row = 4.0 * key + 3.0 * gap;
    let (w, h) = (row + 2.0 * side, 2.0 * top + 2.0 * key + space);
    let (x, y) = (((s - w) / 2.0 / k).floor() * k, ((s - h) / 2.0 / k).floor() * k);
    let r = s * 0.02;
    let mut keys: Vec<Slab> = (0..4)
        .map(|i| Slab { x: x + side + i as f32 * (key + gap), y: y + top, w: key, h: key, r })
        .collect();
    keys.push(Slab { x: x + side + key, y: y + top + key + space, w: row - 2.0 * key, h: key, r });
    (Slab { x, y, w, h, r: s * 0.15 }, keys)
}

pub fn tray(size: u32, look: Tray) -> Vec<u8> {
    let (body, keys) = tray_shapes(size);
    let border = Slab {
        x: body.x + size as f32 / 16.0,
        y: body.y + size as f32 / 16.0,
        w: body.w - size as f32 / 8.0,
        h: body.h - size as f32 / 8.0,
        r: body.r - size as f32 / 16.0,
    };
    render(size, |x, y| {
        if !body.contains(x, y) {
            return [0.0; 4];
        }
        let key = keys.iter().any(|k| k.contains(x, y));
        match look {
            Tray::On if key => WHITE,
            Tray::On => GREEN,
            Tray::Paused if key => WHITE,
            Tray::Paused => GREY,
            // Работает — залитая клавиатура, пауза — только контур.
            Tray::Template if key => [0.0; 4],
            Tray::Template => BLACK,
            Tray::TemplatePaused if key || !border.contains(x, y) => BLACK,
            Tray::TemplatePaused => [0.0; 4],
        }
    })
}

/// Искра с четырьмя лучами: |x|^p + |y|^p < r^p при p < 1.
fn in_spark(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    let (dx, dy) = (((x - cx) / r).abs(), ((y - cy) / r).abs());
    dx < 1.0 && dy < 1.0 && dx.powf(0.55) + dy.powf(0.55) < 1.0
}

/// Иконка самой программы: белая клавиатура с искрой на зелёном.
pub fn app(size: u32) -> Vec<u8> {
    let s = size as f32;
    let plate = Slab { x: 0.04, y: 0.04, w: 0.92, h: 0.92, r: 0.21 };
    let body = Slab { x: 0.16, y: 0.36, w: 0.68, h: 0.42, r: 0.075 };
    let mut keys = Vec::new();
    let (key, gap) = (0.078, 0.038);
    for row in 0..2 {
        for i in 0..5 {
            let x = 0.5 - (5.0 * key + 4.0 * gap) / 2.0 + i as f32 * (key + gap);
            keys.push(Slab { x, y: 0.425 + row as f32 * (key + gap), w: key, h: key, r: 0.02 });
        }
    }
    keys.push(Slab { x: 0.335, y: 0.425 + 2.0 * (key + gap), w: 0.33, h: 0.07, r: 0.02 });
    render(size, |px, py| {
        let (x, y) = (px / s, py / s);
        if !plate.contains(x, y) {
            return [0.0; 4];
        }
        let t = ((y - plate.y) / plate.h).clamp(0.0, 1.0);
        let mut back = [0.0; 4];
        (0..4).for_each(|i| back[i] = GREEN_TOP[i] + (GREEN_BOTTOM[i] - GREEN_TOP[i]) * t);
        let white = (body.contains(x, y) && !keys.iter().any(|k| k.contains(x, y)))
            || in_spark(x, y, 0.70, 0.215, 0.125)
            || in_spark(x, y, 0.545, 0.265, 0.062);
        if white { WHITE } else { back }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn tray_icons_differ_and_have_clear_corners() {
        for size in [16, 20, 24, 32, 44, 64] {
            let (on, off) = (tray(size, Tray::On), tray(size, Tray::Paused));
            assert_eq!(on.len(), (size * size * 4) as usize);
            assert_ne!(on, off);
            assert_eq!(at(&on, size, 0, 0)[3], 0, "угол прозрачный");
            assert_eq!(at(&on, size, size / 2, size / 4)[3], 255, "тело сплошное");
        }
    }

    #[test]
    fn app_icon_is_green_with_white() {
        let icon = app(64);
        assert_eq!(at(&icon, 64, 0, 0)[3], 0);
        let [r, g, b, a] = at(&icon, 64, 8, 32);
        assert!(g > r && g > b && a == 255);
        assert!(icon.chunks(4).any(|p| p == [255, 255, 255, 255]));
    }
}
