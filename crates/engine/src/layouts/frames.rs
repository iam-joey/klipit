//! Small helpers for pictures held as bytes: scaling, grey, and cutting a patch out.

/// The size, in whole even pixels, of a picture `width` x `height` scaled to be `target` wide (or no wider than it is).
pub fn even_grid(target: u32, width: u32, height: u32) -> (usize, usize) {
    let wide = (target.min(width.max(2)) as usize) & !1;
    let high =
        (((wide as f64 * f64::from(height) / f64::from(width.max(1))) / 2.0).round() as usize * 2)
            .max(2);
    (wide, high)
}

/// The middle of `values`: the one that has as many below it as above it. 0 when there are none.
pub fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// A picture of 3 bytes (red, green, blue) for each pixel, row after row.
pub struct Rgb<'a> {
    pub width: usize,
    pub height: usize,
    pub data: &'a [u8],
}

impl Rgb<'_> {
    /// The picture scaled to `width` x `height`. Halving it exactly averages each four pixels.
    pub fn scaled(&self, width: usize, height: usize) -> Vec<u8> {
        let mut out = vec![0u8; width * height * 3];
        let (sx, sy) = (
            self.width as f32 / width as f32,
            self.height as f32 / height as f32,
        );
        for y in 0..height {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (self.height - 1) as f32);
            let (y0, ty) = (fy.floor() as usize, fy.fract());
            let y1 = (y0 + 1).min(self.height - 1);
            for x in 0..width {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (self.width - 1) as f32);
                let (x0, tx) = (fx.floor() as usize, fx.fract());
                let x1 = (x0 + 1).min(self.width - 1);
                for c in 0..3 {
                    let at =
                        |px: usize, py: usize| f32::from(self.data[(py * self.width + px) * 3 + c]);
                    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
                    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
                    out[(y * width + x) * 3 + c] = (top * (1.0 - ty) + bottom * ty + 0.5) as u8;
                }
            }
        }
        out
    }

    /// The brightness of the pixel at (`x`, `y`), 0 to 255, with the picture's edge repeated beyond it.
    fn grey_at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (
            x.round().clamp(0.0, (self.width - 1) as f32) as usize,
            y.round().clamp(0.0, (self.height - 1) as f32) as usize,
        );
        let at = (y * self.width + x) * 3;
        (0.299 * f32::from(self.data[at])
            + 0.587 * f32::from(self.data[at + 1])
            + 0.114 * f32::from(self.data[at + 2]))
        .min(255.0)
    }

    /// A `columns` x `rows` grid of brightnesses sampled over the box with corner (`x`, `y`) and size `width` x `height`,
    /// made to have no overall brightness and the same contrast, so that two of them can be compared whatever the light.
    pub fn patch(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        columns: usize,
        rows: usize,
    ) -> Vec<f32> {
        let mut grid = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                let (px, py) = (
                    x + (column as f32 + 0.5) * width / columns as f32,
                    y + (row as f32 + 0.5) * height / rows as f32,
                );
                grid.push(self.grey_at(px, py));
            }
        }
        let mean = grid.iter().sum::<f32>() / grid.len() as f32;
        let spread = (grid.iter().map(|value| (value - mean).powi(2)).sum::<f32>()
            / grid.len() as f32)
            .sqrt()
            .max(4.0);
        grid.iter().map(|value| (value - mean) / spread).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages_each_four_pixels() {
        // 2 x 2 pixels, red channel 0, 100, 100, 200 -> one pixel of 100.
        let data: Vec<u8> = [0u8, 100, 100, 200]
            .iter()
            .flat_map(|&value| [value, 0, 0])
            .collect();
        let small = Rgb {
            width: 2,
            height: 2,
            data: &data,
        }
        .scaled(1, 1);
        assert_eq!(small, [100, 0, 0]);
    }

    #[test]
    fn a_patch_does_not_depend_on_the_light() {
        let picture = |gain: f32, lift: f32| -> Vec<u8> {
            (0..16 * 16)
                .flat_map(|i| [((i % 16) as f32 * gain + lift) as u8; 3])
                .collect()
        };
        let (dim, bright) = (picture(4.0, 10.0), picture(8.0, 60.0));
        let a = Rgb {
            width: 16,
            height: 16,
            data: &dim,
        }
        .patch(0.0, 0.0, 16.0, 16.0, 8, 4);
        let b = Rgb {
            width: 16,
            height: 16,
            data: &bright,
        }
        .patch(0.0, 0.0, 16.0, 16.0, 8, 4);
        let difference: f32 =
            a.iter().zip(&b).map(|(p, q)| (p - q).abs()).sum::<f32>() / a.len() as f32;
        assert!(difference < 0.05, "{difference}");
    }
}
