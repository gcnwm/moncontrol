//! Screen burn-in exposure map, ported from Candela (MIT): each minute the monitor's image is
//! reduced to a 24 × 10 grid of mean relative luminance, and the grid is accumulated weighted by
//! the time it was shown.

#[cfg(not(target_arch = "wasm32"))]
pub mod capture;

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const COLS: usize = 24;
pub const ROWS: usize = 10;
pub const CELLS: usize = COLS * ROWS;
/// Samples before the map is shown.
pub const MIN_SAMPLES: u64 = 30;
pub const SAMPLE_SECS: u64 = 60;
const SCHEMA: u32 = 1;

pub type Grid = [f64; CELLS];

/// sRGB 8-bit → linear light.
static LINEAR: LazyLock<[f64; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let c = i as f64 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
});

/// Mean relative luminance per cell of an RGBA8 image (row-major). Column `i` covers pixels
/// `i*w/24 .. (i+1)*w/24`, rows likewise; every 4th pixel in each direction is sampled.
/// `None` for a portrait or empty image.
pub fn grid_from_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<Grid> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || h > w || rgba.len() < w * h * 4 {
        return None;
    }
    let lut = &*LINEAR;
    let mut grid = [0.0; CELLS];
    for row in 0..ROWS {
        let (y0, y1) = (row * h / ROWS, (row + 1) * h / ROWS);
        for col in 0..COLS {
            let (x0, x1) = (col * w / COLS, (col + 1) * w / COLS);
            let (mut sum, mut n) = (0.0, 0u32);
            for y in (y0..y1).step_by(4) {
                for x in (x0..x1).step_by(4) {
                    let p = (y * w + x) * 4;
                    sum += 0.2126 * lut[rgba[p] as usize] + 0.7152 * lut[rgba[p + 1] as usize] + 0.0722 * lut[rgba[p + 2] as usize];
                    n += 1;
                }
            }
            grid[row * COLS + col] = if n == 0 { 0.0 } else { sum / f64::from(n) };
        }
    }
    Some(grid)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExposureMap {
    pub schema: u32,
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<f64>,
    pub sample_count: u64,
    pub first_sample_unix_ms: Option<u64>,
    pub last_sample_unix_ms: Option<u64>,
}

impl Default for ExposureMap {
    fn default() -> Self {
        Self { schema: SCHEMA, cols: COLS, rows: ROWS, cells: vec![0.0; CELLS], sample_count: 0, first_sample_unix_ms: None, last_sample_unix_ms: None }
    }
}

impl ExposureMap {
    /// A stored map of another shape is discarded.
    pub fn is_valid(&self) -> bool {
        self.schema == SCHEMA && self.cols == COLS && self.rows == ROWS && self.cells.len() == CELLS
    }

    pub fn add(&mut self, grid: &Grid, secs: u64, now_ms: u64) {
        for (c, g) in self.cells.iter_mut().zip(grid) {
            *c += g * secs as f64;
        }
        self.sample_count += 1;
        self.first_sample_unix_ms.get_or_insert(now_ms);
        self.last_sample_unix_ms = Some(now_ms);
    }

    /// Cells scaled to 0..=1 by the maximum; all 0 when nothing was recorded.
    pub fn normalized(&self) -> Vec<f64> {
        normalized(&self.cells)
    }

    /// Hottest cell relative to the mean (1.0 for a uniform or empty map).
    pub fn hottest_ratio(&self) -> f64 {
        hottest_ratio(&self.cells)
    }
}

pub fn normalized(cells: &[f64]) -> Vec<f64> {
    let max = cells.iter().copied().fold(0.0, f64::max);
    if max <= 0.0 { vec![0.0; cells.len()] } else { cells.iter().map(|c| c / max).collect() }
}

pub fn hottest_ratio(cells: &[f64]) -> f64 {
    let max = cells.iter().copied().fold(0.0, f64::max);
    let mean = cells.iter().sum::<f64>() / cells.len().max(1) as f64;
    if mean <= 0.0 { 1.0 } else { max / mean }
}

/// The heatmap's four anchors (the `heatmap-0..3` theme tokens), sRGB 0..1.
pub const RAMP: [[f32; 3]; 4] = [[0.13, 0.15, 0.32], [0.47, 0.18, 0.44], [0.83, 0.33, 0.27], [0.98, 0.75, 0.24]];

/// Position of `t` (0..=1) on a ramp of `anchors`: linear between neighbours.
pub fn ramp_with(anchors: &[[f32; 3]; 4], t: f64) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0) as f32 * 3.0;
    let i = (t.floor() as usize).min(2);
    let f = t - i as f32;
    let (a, b) = (anchors[i], anchors[i + 1]);
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
}

pub fn ramp(t: f64) -> [f32; 3] {
    ramp_with(&RAMP, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, px: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = px(x, y);
                v.extend_from_slice(&[c, c, c, 255]);
            }
        }
        v
    }

    #[test]
    fn white_is_one_everywhere() {
        let g = grid_from_rgba(480, 200, &image(480, 200, |_, _| 255)).unwrap();
        assert!(g.iter().all(|c| (c - 1.0).abs() < 1e-9));
    }

    #[test]
    fn left_white_right_black() {
        let g = grid_from_rgba(480, 200, &image(480, 200, |x, _| if x < 240 { 255 } else { 0 })).unwrap();
        for row in 0..ROWS {
            for col in 0..COLS {
                let want = if col < 12 { 1.0 } else { 0.0 };
                assert!((g[row * COLS + col] - want).abs() < 1e-9, "cell {row},{col}");
            }
        }
    }

    #[test]
    fn portrait_is_refused() {
        assert!(grid_from_rgba(100, 200, &image(100, 200, |_, _| 0)).is_none());
    }

    #[test]
    fn ramp_hits_anchors() {
        for (i, a) in RAMP.iter().enumerate() {
            assert_eq!(ramp(i as f64 / 3.0), *a);
        }
    }

    #[test]
    fn accumulates_and_normalizes() {
        let mut m = ExposureMap::default();
        let mut g = [0.0; CELLS];
        g[0] = 1.0;
        g[1] = 0.5;
        m.add(&g, 60, 1);
        m.add(&g, 60, 2);
        assert_eq!(m.sample_count, 2);
        assert_eq!((m.first_sample_unix_ms, m.last_sample_unix_ms), (Some(1), Some(2)));
        let n = m.normalized();
        assert_eq!((n[0], n[1], n[2]), (1.0, 0.5, 0.0));
        assert!((m.hottest_ratio() - 1.0 / (1.5 / CELLS as f64)).abs() < 1e-9);
        assert_eq!(ExposureMap::default().normalized(), vec![0.0; CELLS]);
    }
}
