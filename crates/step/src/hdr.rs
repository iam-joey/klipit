//! A phone's HDR of the PQ kind (SMPTE 2084, which many Android phones film) brought to the usual colours. Its numbers say how
//! much light there is, not what an ordinary screen should show, so read as usual colours they look washed out. They are
//! mapped through a table made here, which any ffmpeg can draw with (`lut3d`).

use std::fmt::Write as _;

/// Points along each side of the table.
const SIDE: usize = 33;
/// The light of white paper in HDR video, in nits (ITU-R BT.2408).
const WHITE: f64 = 203.0;
/// Up to this share of that white the light is left as it is; above it, it is eased towards full white and never passes it.
const KNEE: f64 = 0.6;

/// The light, in nits, that a PQ value from 0 to 1 stands for.
fn light(value: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
    let root = value.powf(1.0 / m2);
    10_000.0 * ((root - c1).max(0.0) / (c2 - c3 * root)).powf(1.0 / m1)
}

/// What an ordinary screen is to show (BT.709, from 0 to 1) for the PQ colour `rgb` (BT.2020).
fn usual(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|value| light(value) / WHITE);
    // To the narrower colours of BT.709 (ITU-R BT.2087, the other way round).
    let narrow = [1.6605 * r - 0.5876 * g - 0.0728 * b, -0.1246 * r + 1.1329 * g - 0.0083 * b, -0.0182 * r - 0.1006 * g + 1.1187 * b].map(|one| one.max(0.0));
    // The brightest of the three is eased and the others with it, so that a colour keeps its hue.
    let most = narrow.into_iter().fold(0.0, f64::max);
    let (over, room) = (most - KNEE, 1.0 - KNEE);
    let scale = if over > 0.0 { (KNEE + over / (1.0 + over / room)) / most } else { 1.0 };
    narrow.map(|one| (one * scale).min(1.0).powf(1.0 / 2.4))
}

/// The table, as `lut3d` reads it: red changes fastest, then green, then blue.
pub fn table() -> String {
    let mut table = format!("LUT_3D_SIZE {SIDE}\n");
    for point in 0..SIDE.pow(3) {
        let at = [point % SIDE, point / SIDE % SIDE, point / (SIDE * SIDE)].map(|index| index as f64 / (SIDE - 1) as f64);
        let [r, g, b] = usual(at);
        let _ = writeln!(table, "{r:.5} {g:.5} {b:.5}");
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pq_light_is_eased_into_what_a_screen_shows() {
        // Points of the standard: 100 nits is coded 0.508, 1000 nits 0.752, and 1 is 10,000.
        for (value, nits) in [(0.0, 0.0), (0.508, 100.0), (0.5806, 203.0), (0.7518, 1000.0), (1.0, 10_000.0)] {
            assert!((light(value) - nits).abs() <= nits * 0.01, "{value}: {}", light(value));
        }
        let grey = |value: f64| usual([value; 3]);
        assert_eq!(grey(0.0), [0.0; 3]);
        // Below the knee the light is as it was.
        assert!((grey(0.508)[0] - (100.0_f64 / WHITE).powf(1.0 / 2.4)).abs() < 0.002);
        // Brighter stays brighter, up to just under full white, and grey stays grey.
        let shown: Vec<f64> = [0.5806, 0.7518, 1.0].map(|value| grey(value)[0]).to_vec();
        assert!(shown[0] > 0.88 && shown[0] < 0.94 && shown[1] > shown[0] + 0.05 && shown[2] > shown[1] && shown[2] <= 1.0, "{shown:?}");
        assert!(grey(0.6).windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.001));
        // A colour outside BT.709 is held within it.
        let red = usual([0.6, 0.0, 0.0]);
        assert!(red[0] > 0.8 && red[1] == 0.0 && red[2] == 0.0, "{red:?}");
        assert_eq!(table().lines().count(), 1 + SIDE.pow(3));
    }
}
