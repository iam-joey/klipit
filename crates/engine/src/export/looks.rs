//! The colour looks that are lookup tables (`looks/*.cube`, our own, made by `scripts/looks.py`), and the filters that
//! put one on the picture at a strength: each point of the table is moved that share of the way from its own colour to
//! the look's, the result is written where ffmpeg can read it, and `lut3d` draws with it.

use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The tables, by the look's name (`clips::LOOKS`).
pub const LUTS: [(&str, &str); 7] = [
    ("warm_film", include_str!("looks/warm_film.cube")),
    ("teal_orange", include_str!("looks/teal_orange.cube")),
    ("clean", include_str!("looks/clean.cube")),
    ("moody", include_str!("looks/moody.cube")),
    ("mono", include_str!("looks/mono.cube")),
    ("vintage", include_str!("looks/vintage.cube")),
    ("cinema", include_str!("looks/cinema.cube")),
];

/// The table with every point `share` (0 to 1) of the way from the colour it is for to the look's.
fn at_strength(cube: &str, share: f64) -> String {
    let size: usize = cube.lines().find_map(|line| line.strip_prefix("LUT_3D_SIZE ")).and_then(|size| size.trim().parse().ok()).unwrap_or(2);
    let step = (size.max(2) - 1) as f64;
    let mut out = String::with_capacity(cube.len());
    let mut point = 0;
    for line in cube.lines() {
        let values: Vec<f64> = line.split_whitespace().map_while(|value| value.parse().ok()).collect();
        if let [red, green, blue] = values[..] {
            // Red changes fastest, then green, then blue.
            let own = [point % size, point / size % size, point / (size * size)].map(|index| index as f64 / step);
            let mixed = |own: f64, look: f64| own + (look - own) * share;
            let _ = writeln!(out, "{:.5} {:.5} {:.5}", mixed(own[0], red), mixed(own[1], green), mixed(own[2], blue));
            point += 1;
        } else {
            let _ = writeln!(out, "{line}");
        }
    }
    out
}

/// The file of the look at `strength`, in `folder`; written if it is not there as it should be. `None` for a name with no
/// table.
fn file(name: &str, strength: f64, folder: &Path) -> Result<Option<PathBuf>> {
    let Some((_, cube)) = LUTS.iter().find(|(look, _)| *look == name) else {
        return Ok(None);
    };
    let percent = (strength.clamp(0.0, 1.0) * 100.0).round();
    let text = if percent >= 100.0 { (*cube).to_string() } else { at_strength(cube, percent / 100.0) };
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    // The name says what is in it: the pieces of a draft are kept by their ffmpeg arguments.
    let path = folder.join(format!("{name}-{percent:.0}-{:016x}.cube", hash.finish()));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let part = folder.join(format!("{}-{:?}.part", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&part, &text))
            .and_then(|()| std::fs::rename(&part, &path))
            .with_context(|| format!("the colour look could not be written in {}", folder.display()))?;
    }
    Ok(Some(path))
}

/// A path as a filter's option in a filter graph: escaped once for the filter's options and once for the graph.
pub fn escaped(path: &str) -> String {
    let escape = |text: &str, special: &[char]| text.chars().flat_map(|c| special.contains(&c).then_some('\\').into_iter().chain([c])).collect::<String>();
    escape(&escape(path, &['\\', '\'', ':']), &['\\', '\'', '[', ']', ',', ';'])
}

/// The filters that draw the look on a `yuv420p` picture coded with `matrix` ("bt709" or "bt601"): to RGB, through the
/// table, and back. The middle one is the table's, which an `enable` can be put on. `None` for a name with no table.
pub fn filters(name: &str, strength: f64, matrix: &str) -> Result<Option<[String; 3]>> {
    let folder = std::env::temp_dir().join("clipkit-looks");
    // The tests of a run have theirs to themselves, and it goes when they do.
    #[cfg(test)]
    let folder = crate::testdir::removed_at_the_end(folder.with_file_name(format!("clipkit-looks-test-{}", std::process::id())));
    filters_in(name, strength, matrix, &folder)
}

fn filters_in(name: &str, strength: f64, matrix: &str, folder: &Path) -> Result<Option<[String; 3]>> {
    Ok(file(name, strength, folder)?.map(|path| {
        [
            format!("scale=in_color_matrix={matrix}:in_range=tv,format=gbrp"),
            format!("lut3d=file={}:interp=tetrahedral", escaped(&path.to_string_lossy())),
            format!("scale=out_color_matrix={matrix}:out_range=tv,format=yuv420p"),
        ]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// A skin colour taken through ffmpeg as an export takes it: coded, put through `filters`, and read back as RGB.
    fn drawn(filters: &str) -> [i32; 3] {
        let ffmpeg = crate::tools::find("ffmpeg").expect("ffmpeg");
        let out = Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "color=c=0xC89B73:s=64x64:d=0.04:r=25"])
            .args(["-vf", &format!("scale=out_color_matrix=bt709:out_range=tv,format=yuv420p{filters},scale=in_color_matrix=bt709:in_range=tv,format=rgb24")])
            .args(["-frames:v", "1", "-f", "rawvideo", "-"])
            .output()
            .expect("ffmpeg runs");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        [0, 1, 2].map(|channel| i32::from(out.stdout[(64 * 32 + 32) * 3 + channel]))
    }

    #[test]
    fn a_look_is_drawn_at_its_strength_from_a_folder_with_any_name() {
        let folder = crate::process::scratch("looks").join("it's a, [folder]; 1:2");
        let at = |strength| {
            let filters = filters_in("warm_film", strength, "bt709", &folder).unwrap().unwrap();
            drawn(&format!(",{}", filters.join(",")))
        };
        let (plain, none, half, full) = (drawn(""), at(0.0), at(0.5), at(1.0));
        // Going through the table with nothing in it changes nothing to see.
        assert!(plain.iter().zip(none).all(|(a, b)| (a - b).abs() <= 2), "{plain:?} {none:?}");
        // Warm: more red against blue, and half as much at half.
        let warmth = |colour: [i32; 3]| colour[0] - colour[2] - (none[0] - none[2]);
        assert!(warmth(full) >= 6 && (warmth(half) - warmth(full) / 2).abs() <= 3, "{none:?} {half:?} {full:?}");
        assert!(filters_in("sepia", 1.0, "bt709", &folder).unwrap().is_none());
    }

    #[test]
    fn every_table_is_a_whole_cube_of_colours() {
        for (name, cube) in LUTS {
            assert!(crate::clips::LOOKS.contains(&name), "{name}");
            let size: usize = cube.lines().find_map(|line| line.strip_prefix("LUT_3D_SIZE ")).unwrap().parse().unwrap();
            let points: Vec<&str> = at_strength(cube, 0.0).leak().lines().filter(|line| line.starts_with(|c: char| c.is_ascii_digit())).collect();
            assert_eq!(points.len(), size.pow(3), "{name}");
            assert_eq!((points[0], points[1], points[size.pow(3) - 1]), ("0.00000 0.00000 0.00000", "0.06250 0.00000 0.00000", "1.00000 1.00000 1.00000"), "{name}");
        }
    }
}
