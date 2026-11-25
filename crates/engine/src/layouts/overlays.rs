//! Graphics the source show lays over its own picture: a channel logo or watermark that stays in a corner, and a pop-up (a "Subscribe"
//! card, a lower third) that is on for a few seconds. They are found from the pictures the scan already reads for faces, with no pass of
//! their own: each look is boiled down to a small grid, and when the scan has read them all the grids tell what stayed put.
//!
//! * A logo is a place that is exactly the same in nearly every look, through camera cuts and whatever moves in front, and has hard edges
//!   (flat black wall that never changes is not a logo), small, and in a corner.
//! * A pop-up is a block that is not what its camera shot shows for most of the time, holds still for a moment, is a filled rectangle
//!   of the right size at the edge of the picture, and goes away again.
//!
//! What is found is kept in the scan; `patches` turns it into what the clip file asks the render to patch over.

use serde::{Deserialize, Serialize};

use super::frames::Rgb;
use super::scan::Face;
use crate::clips::{Patch, Rect};

/// A graphic that is not part of the scene, in pixels of the scanned video. A pop-up has the seconds of the video it is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
}

/// Too few looks to tell a logo from a quiet wall, or a pop-up from a shot.
const MIN_LOOKS: usize = 40;
/// A look is boiled down to cells this many pixels across for logos, and to cells twice that for pop-ups.
const CELL: usize = 4;

/// A logo's cell is the same (give or take this much of 255) in at least this share of the looks, through the camera cuts...
const SAME: u8 = 10;
const LOOKS_SAME: f32 = 0.9;
/// ...and sits at an edge: a neighbour two cells away is this much lighter or darker.
const EDGE: f32 = 40.0;
/// Edge cells within this many cells of each other are one logo.
const JOIN: usize = 2;
/// A logo has at least this many edge cells (a speck is noise), and is at most this share of the picture's width and height.
const LEAST_EDGES: usize = 40;
const LOGO_WIDEST: f32 = 0.22;
const LOGO_TALLEST: f32 = 0.28;
/// A logo's box is grown by this share of its longer side.
const LOGO_GROW: f32 = 0.25;
/// The corners are the outer 12% of the width and the top 22% of the height.
const SIDE: f32 = 0.12;
const TOP: f32 = 0.22;

/// Whether the place (a share of the picture's width and height) is in a top corner. Logos sit there; at the bottom a still picture
/// has a table, a plant, a laptop that no one could tell from one.
fn in_a_corner(x: f32, y: f32) -> bool {
    (x < SIDE || x > 1.0 - SIDE) && y < TOP
}

/// A pop-up block differs from its shot's usual picture by this much, and from itself a moment ago and ahead by less than `HELD`.
const POP_DIFF: i32 = 50;
const HELD: i32 = 14;
/// A shot with fewer looks has no usual picture to compare with.
const SHOT_LOOKS: usize = 8;
/// A pop-up is still the same one after this many looks in which nothing was seen of it (the picture behind it moved).
const GAP: usize = 6;
/// A pop-up card is light (the show's own cards are white).
const LIGHT: f32 = 130.0;
/// A pop-up is on for 4 looks at least and 12 seconds at most.
const POP_LOOKS: usize = 4;
const POP_LONGEST: f64 = 12.0;
/// A pop-up's box is filled by at least this share (a card, not a person's outline).
const FILLED: f32 = 0.55;
/// The pop-up slides in and out: it is covered this long before it holds and after it goes.
const SLIDE_IN: f64 = 0.8;
const SLIDE_OUT: f64 = 1.4;
/// A card is at least this share of the picture's width.
const CARD_WIDTH: f32 = 0.18;
/// Two pop-up boxes this many pixels apart are one.
const MEET: f32 = 8.0;
/// A box this close to an edge (of the picture's size) is taken to slide in from it, and reaches it.
const SNAP: f32 = 0.12;

/// What the scan keeps of each look, and from all of them, the overlays.
pub struct Watcher {
    width: usize,
    height: usize,
    fine: (usize, usize),
    coarse: (usize, usize),
    /// The brightness of each look in fine cells, and its picture in coarse cells (red, green, blue).
    bright: Vec<Vec<u8>>,
    looks: Vec<Vec<u8>>,
}

/// A box of cells: its corner and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cells {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Cells {
    fn area(&self) -> f32 {
        (self.width * self.height) as f32
    }

    /// The share of this box (its cells `scale` pixels across) that the `face` (x, y, width, height in pixels) covers.
    fn share_in(&self, face: &[f32; 4], scale: f32) -> f32 {
        let (x0, y0) = (
            (self.x as f32 * scale).max(face[0]),
            (self.y as f32 * scale).max(face[1]),
        );
        let x1 = (((self.x + self.width) as f32) * scale).min(face[0] + face[2]);
        let y1 = (((self.y + self.height) as f32) * scale).min(face[1] + face[3]);
        (x1 - x0).max(0.0) * (y1 - y0).max(0.0) / (self.area() * scale * scale)
    }

    /// How much of the smaller of the two boxes is in the other.
    fn overlap(&self, other: &Cells) -> f32 {
        let x = (self.x + self.width)
            .min(other.x + other.width)
            .saturating_sub(self.x.max(other.x));
        let y = (self.y + self.height)
            .min(other.y + other.height)
            .saturating_sub(self.y.max(other.y));
        let shared = (x * y) as f32;
        shared / self.area().min(other.area())
    }
}

impl Watcher {
    pub fn new(width: usize, height: usize) -> Self {
        let fine = (width / CELL, height / CELL);
        Self {
            width,
            height,
            fine,
            coarse: (fine.0 / 2, fine.1 / 2),
            bright: Vec::new(),
            looks: Vec::new(),
        }
    }

    /// Takes in the next look.
    pub fn look(&mut self, picture: &Rgb) {
        let (fw, fh) = self.fine;
        let (cw, ch) = self.coarse;
        if picture.width != self.width || picture.height != self.height {
            return;
        }
        let mut fine = vec![0u16; fw * fh * 3];
        let mut bright = vec![0u8; fw * fh];
        for fy in 0..fh {
            for fx in 0..fw {
                let mut total = [0u32; 3];
                for dy in 0..CELL {
                    let row = ((fy * CELL + dy) * self.width + fx * CELL) * 3;
                    for pixel in picture.data[row..row + CELL * 3].chunks_exact(3) {
                        total[0] += u32::from(pixel[0]);
                        total[1] += u32::from(pixel[1]);
                        total[2] += u32::from(pixel[2]);
                    }
                }
                let at = fy * fw + fx;
                let share = (CELL * CELL) as u32;
                for c in 0..3 {
                    fine[at * 3 + c] = (total[c] / share) as u16;
                }
                let luma =
                    (0.299 * total[0] as f32 + 0.587 * total[1] as f32 + 0.114 * total[2] as f32)
                        / share as f32;
                bright[at] = luma as u8;
            }
        }
        let mut coarse = vec![0u8; cw * ch * 3];
        for y in 0..ch {
            for x in 0..cw {
                for c in 0..3 {
                    let at = |dx: usize, dy: usize| {
                        u32::from(fine[((y * 2 + dy) * fw + x * 2 + dx) * 3 + c])
                    };
                    coarse[(y * cw + x) * 3 + c] =
                        ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8;
                }
            }
        }
        self.bright.push(bright);
        self.looks.push(coarse);
    }

    /// The overlays seen over all the looks. `times` is when each look was (seconds of the video), `cuts` the times of the camera cuts, and
    /// `faces` the faces of each look in pixels of the pictures looked at, which no overlay is allowed to cover. The boxes are in pixels
    /// of those pictures as well.
    pub fn finish(&self, times: &[f64], cuts: &[f64], faces: &[Vec<[f32; 4]>]) -> Vec<Overlay> {
        if self.looks.len() < MIN_LOOKS || times.len() != self.looks.len() {
            return Vec::new();
        }
        let mut found = tidy(self.logos(faces));
        // A card can be found in pieces: it is the whole of them that has to be as wide as a card.
        let cards = merged(self.pop_ups(times, cuts, faces));
        found.extend(
            cards
                .into_iter()
                .filter(|card| card.width >= CARD_WIDTH * self.width as f32),
        );
        found
    }

    fn logos(&self, faces: &[Vec<[f32; 4]>]) -> Vec<Overlay> {
        let (fw, fh) = self.fine;
        // What each cell shows most of the time, and the share of looks it shows that (give or take `SAME`), round the corners only.
        let mut usual = vec![0u8; fw * fh];
        let mut kept = vec![0f32; fw * fh];
        let mut values = vec![0u8; self.bright.len()];
        for y in 0..fh {
            for x in 0..fw {
                let (px, py) = ((x as f32 + 0.5) / fw as f32, (y as f32 + 0.5) / fh as f32);
                if (SIDE * 2.0..1.0 - SIDE * 2.0).contains(&px) || py > TOP * 1.6 {
                    continue;
                }
                let at = y * fw + x;
                for (slot, look) in values.iter_mut().zip(&self.bright) {
                    *slot = look[at];
                }
                let middle = values.len() / 2;
                let median = *values.select_nth_unstable(middle).1;
                usual[at] = median;
                let same = values
                    .iter()
                    .filter(|&&value| value.abs_diff(median) <= SAME)
                    .count();
                kept[at] = same as f32 / values.len() as f32;
            }
        }
        let mut marked = vec![false; fw * fh];
        for y in 2..fh.saturating_sub(2) {
            for x in 2..fw.saturating_sub(2) {
                let at = y * fw + x;
                if kept[at] < LOOKS_SAME {
                    continue;
                }
                let step = [(2, 0), (-2, 0), (0, 2), (0, -2)]
                    .iter()
                    .map(|&(dx, dy): &(i32, i32)| {
                        let other = (y as i32 + dy) as usize * fw + (x as i32 + dx) as usize;
                        usual[at].abs_diff(usual[other])
                    })
                    .max()
                    .unwrap_or(0);
                marked[at] = f32::from(step) >= EDGE;
            }
        }
        let mut out = Vec::new();
        for (boxed, edges) in blobs(&marked, fw, fh, JOIN) {
            let (w, h) = (
                boxed.width as f32 / fw as f32,
                boxed.height as f32 / fh as f32,
            );
            let (cx, cy) = (
                (boxed.x as f32 + boxed.width as f32 / 2.0) / fw as f32,
                (boxed.y as f32 + boxed.height as f32 / 2.0) / fh as f32,
            );
            let in_corner = in_a_corner(cx, cy);
            if edges < LEAST_EDGES
                || w > LOGO_WIDEST
                || h > LOGO_TALLEST
                || boxed.width < 3
                || boxed.height < 3
                || !in_corner
            {
                continue;
            }
            // A graphic that people keep walking in front of is not on top of them.
            if self.on_a_face(&boxed, faces, 0.2, 0..faces.len(), CELL as f32) > 0.15 {
                continue;
            }
            // Only the edges that stay put are found, which is less than the whole logo: the box is grown to hold the rest.
            let grow = ((boxed.width.max(boxed.height) as f32 * LOGO_GROW).ceil() as usize).max(2);
            out.push(self.overlay(&boxed, CELL as f32, grow, None));
        }
        out
    }

    fn pop_ups(&self, times: &[f64], cuts: &[f64], faces: &[Vec<[f32; 4]>]) -> Vec<Overlay> {
        let (cw, ch) = self.coarse;
        let scale = (CELL * 2) as f32;
        let shot_of = |time: f64| cuts.iter().filter(|&&cut| cut <= time + 1e-6).count();
        let mut seen: Vec<(usize, Cells)> = Vec::new();
        let mut first = 0;
        while first < self.looks.len() {
            let shot = shot_of(times[first]);
            let mut end = first;
            while end < self.looks.len() && shot_of(times[end]) == shot {
                end += 1;
            }
            if end - first >= SHOT_LOOKS {
                let usual = self.usual(first, end);
                for look in first..end {
                    let mask = majority(&self.unusual(look, (first, end), &usual), cw, ch);
                    for boxed in blobs_filled(&mask, cw, ch) {
                        if self.fits_a_pop_up(&boxed, look, faces, scale) {
                            seen.push((look, boxed));
                        }
                    }
                }
            }
            first = end;
        }
        // Boxes in looks next to each other that sit on one another are one pop-up.
        let mut tracks: Vec<Vec<(usize, Cells)>> = Vec::new();
        for (look, boxed) in seen {
            match tracks.iter_mut().find(|track| {
                let &(last, was) = track.last().expect("a track has a box");
                look <= last + GAP && look > last && was.overlap(&boxed) > 0.5
            }) {
                Some(track) => track.push((look, boxed)),
                None => tracks.push(vec![(look, boxed)]),
            }
        }
        let mut out = Vec::new();
        for track in tracks.iter().filter(|track| track.len() >= POP_LOOKS) {
            let (from, to) = (times[track[0].0], times[track[track.len() - 1].0]);
            if to - from > POP_LONGEST {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (cw, ch, 0, 0);
            for (_, boxed) in track {
                x0 = x0.min(boxed.x);
                y0 = y0.min(boxed.y);
                x1 = x1.max(boxed.x + boxed.width);
                y1 = y1.max(boxed.y + boxed.height);
            }
            let union = Cells {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            };
            let mut overlay =
                self.overlay(&union, scale, 1, Some((from - SLIDE_IN, to + SLIDE_OUT)));
            // Slides in and out from the nearest edge: it covers the way there.
            let (w, h) = ((self.width) as f32, (self.height) as f32);
            if overlay.y + overlay.height > h * (1.0 - SNAP) {
                overlay.height = h - overlay.y;
            }
            if overlay.y < h * SNAP {
                overlay.height += overlay.y;
                overlay.y = 0.0;
            }
            if overlay.x + overlay.width > w * (1.0 - SNAP) {
                overlay.width = w - overlay.x;
            }
            if overlay.x < w * SNAP {
                overlay.width += overlay.x;
                overlay.x = 0.0;
            }
            out.push(overlay);
        }
        out
    }

    /// The picture each cell has most of the time in looks `from` to `to`.
    fn usual(&self, from: usize, to: usize) -> Vec<u8> {
        let size = self.coarse.0 * self.coarse.1 * 3;
        let mut values = vec![0u8; to - from];
        (0..size)
            .map(|at| {
                for (slot, look) in values.iter_mut().zip(&self.looks[from..to]) {
                    *slot = look[at];
                }
                let middle = values.len() / 2;
                *values.select_nth_unstable(middle).1
            })
            .collect()
    }

    /// The cells of `look` that are not what the shot usually shows there, and are the same as a moment before and after.
    fn unusual(&self, look: usize, (first, end): (usize, usize), usual: &[u8]) -> Vec<bool> {
        let here = &self.looks[look];
        let near: Vec<&Vec<u8>> = [look.checked_sub(2), Some(look + 2)]
            .into_iter()
            .flatten()
            .filter(|other| (first..end).contains(other))
            .map(|other| &self.looks[other])
            .collect();
        let apart = |one: &[u8], other: &[u8]| {
            one.iter()
                .zip(other)
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                .max()
                .unwrap_or(0)
        };
        (0..here.len() / 3)
            .map(|cell| {
                let range = cell * 3..cell * 3 + 3;
                !near.is_empty()
                    && apart(&here[range.clone()], &usual[range.clone()]) > POP_DIFF
                    && near
                        .iter()
                        .all(|other| apart(&here[range.clone()], &other[range.clone()]) <= HELD)
            })
            .collect()
    }

    fn fits_a_pop_up(
        &self,
        boxed: &Cells,
        look: usize,
        faces: &[Vec<[f32; 4]>],
        scale: f32,
    ) -> bool {
        let (cw, ch) = (self.coarse.0 as f32, self.coarse.1 as f32);
        let (w, h) = (boxed.width as f32 / cw, boxed.height as f32 / ch);
        let (cx, cy) = (
            (boxed.x as f32 + boxed.width as f32 / 2.0) / cw,
            (boxed.y as f32 + boxed.height as f32 / 2.0) / ch,
        );
        let at_an_edge = cy > 0.65 || cy < 0.2 || cx < 0.2 || cx > 0.8;
        let size = w * h;
        // A card or a lower third: wide and flat and light, not a person's hand or a camera move.
        at_an_edge
            && self.light(boxed, look) >= LIGHT
            && w >= 0.08
            && boxed.height as f32 <= 0.8 * boxed.width as f32
            && boxed.height >= 3
            && (0.004..=0.12).contains(&size)
            && self.on_a_face(boxed, faces, 0.3, look..look + 1, scale) < 0.5
    }

    /// How light the box of `cells` is in `look`, on average (0 to 255).
    fn light(&self, boxed: &Cells, look: usize) -> f32 {
        let cw = self.coarse.0;
        let mut total = 0.0;
        for y in boxed.y..boxed.y + boxed.height {
            for x in boxed.x..boxed.x + boxed.width {
                let at = (y * cw + x) * 3;
                total += f32::from(self.looks[look][at]) * 0.299
                    + f32::from(self.looks[look][at + 1]) * 0.587
                    + f32::from(self.looks[look][at + 2]) * 0.114;
            }
        }
        total / boxed.area()
    }

    /// The share of looks in `looks` where a face covers at least `share` of the box of `cells` (each `scale` pixels across).
    fn on_a_face(
        &self,
        boxed: &Cells,
        faces: &[Vec<[f32; 4]>],
        share: f32,
        looks: std::ops::Range<usize>,
        scale: f32,
    ) -> f32 {
        let count = looks.len().max(1) as f32;
        let hit = looks
            .filter(|&look| {
                faces.get(look).is_some_and(|faces| {
                    faces
                        .iter()
                        .any(|face| boxed.share_in(face, scale) >= share)
                })
            })
            .count();
        hit as f32 / count
    }

    /// The box of `cells` in pixels, grown by `margin` cells.
    fn overlay(
        &self,
        boxed: &Cells,
        scale: f32,
        margin: usize,
        when: Option<(f64, f64)>,
    ) -> Overlay {
        let x0 = boxed.x.saturating_sub(margin) as f32 * scale;
        let y0 = boxed.y.saturating_sub(margin) as f32 * scale;
        let x1 = (((boxed.x + boxed.width + margin) as f32) * scale).min(self.width as f32);
        let y1 = (((boxed.y + boxed.height + margin) as f32) * scale).min(self.height as f32);
        Overlay {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
            from: when.map(|(from, _)| from),
            to: when.map(|(_, to)| to),
        }
    }
}

/// Groups the set cells of `mask` that are within `join` cells of each other (in a square) and gives the box of each group with how many
/// cells are set in it.
fn blobs(mask: &[bool], width: usize, height: usize, join: usize) -> Vec<(Cells, usize)> {
    let mut done = vec![false; mask.len()];
    let mut out = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || done[start] {
            continue;
        }
        let mut stack = vec![start];
        done[start] = true;
        let (mut x0, mut y0, mut x1, mut y1, mut count) = (width, height, 0, 0, 0);
        while let Some(at) = stack.pop() {
            let (x, y) = (at % width, at / width);
            count += 1;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            for ny in y.saturating_sub(join)..=(y + join).min(height - 1) {
                for nx in x.saturating_sub(join)..=(x + join).min(width - 1) {
                    let other = ny * width + nx;
                    if mask[other] && !done[other] {
                        done[other] = true;
                        stack.push(other);
                    }
                }
            }
        }
        out.push((
            Cells {
                x: x0,
                y: y0,
                width: x1 - x0 + 1,
                height: y1 - y0 + 1,
            },
            count,
        ));
    }
    out
}

impl Overlay {
    fn right(&self) -> f32 {
        self.x + self.width
    }

    fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// The share of the smaller of the two boxes that is inside the other, once each is grown by `by` pixels.
    fn inside(&self, other: &Overlay, by: f32) -> f32 {
        let x = (self.right() + by).min(other.right() + by) - (self.x - by).max(other.x - by);
        let y = (self.bottom() + by).min(other.bottom() + by) - (self.y - by).max(other.y - by);
        let smaller = (self.width * self.height)
            .min(other.width * other.height)
            .max(1.0);
        x.max(0.0) * y.max(0.0) / smaller
    }

    fn union(&self, other: &Overlay) -> Overlay {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Overlay {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
            from: self.from.zip(other.from).map(|(a, b)| a.min(b)),
            to: self.to.zip(other.to).map(|(a, b)| a.max(b)),
        }
    }
}

/// Of logos found one over another (a logo and the shelf beside it), the small one is the logo.
fn tidy(logos: Vec<Overlay>) -> Vec<Overlay> {
    logos
        .iter()
        .filter(|big| {
            !logos.iter().any(|small| {
                small != *big
                    && small.width * small.height < big.width * big.height
                    && small.inside(big, 0.0) > 0.8
            })
        })
        .copied()
        .collect()
}

/// Pop-ups that are on at the same time and touch are one (a card found as its two halves).
fn merged(pop_ups: Vec<Overlay>) -> Vec<Overlay> {
    let mut out: Vec<Overlay> = Vec::new();
    for pop_up in pop_ups {
        let near = out.iter().position(|other| {
            other
                .from
                .zip(pop_up.to)
                .is_some_and(|(from, to)| from < to)
                && pop_up
                    .from
                    .zip(other.to)
                    .is_some_and(|(from, to)| from < to)
                && other.inside(&pop_up, MEET) > 0.0
        });
        match near {
            Some(at) => out[at] = out[at].union(&pop_up),
            None => out.push(pop_up),
        }
    }
    out
}

/// The mask with each cell set when most of the 3 x 3 cells round it are: a card with holes in it (where what is behind it is as light as
/// it) is whole again, and specks and thin lines are gone.
fn majority(mask: &[bool], width: usize, height: usize) -> Vec<bool> {
    (0..mask.len())
        .map(|at| {
            let (x, y) = (at % width, at / width);
            let mut set = 0;
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    set += usize::from(mask[ny * width + nx]);
                }
            }
            set >= 5
        })
        .collect()
}

/// The boxes of the groups of touching cells of `mask` that fill their box (a card, not a person's outline).
fn blobs_filled(mask: &[bool], width: usize, height: usize) -> Vec<Cells> {
    blobs(mask, width, height, 2)
        .into_iter()
        .filter(|(boxed, count)| *count as f32 >= FILLED * (boxed.width * boxed.height) as f32)
        .map(|(boxed, _)| boxed)
        .collect()
}

/// What the clip file is to patch over: the overlays of `scan` in pixels of the video, which is `video_width` wide.
pub fn patches(overlays: &[Overlay], scanned_width: u32, video_width: u32) -> Vec<Patch> {
    let scale = f64::from(video_width) / f64::from(scanned_width.max(1));
    let pixels = |value: f32| (f64::from(value) * scale).round().max(0.0) as u32;
    overlays
        .iter()
        .map(|overlay| Patch {
            rect: Rect {
                x: pixels(overlay.x),
                y: pixels(overlay.y),
                width: pixels(overlay.width).max(2),
                height: pixels(overlay.height).max(2),
            },
            from: overlay.from,
            to: overlay.to,
        })
        .collect()
}

/// The faces of a look as boxes in pixels of the pictures looked at (`to_source` is how many pixels of the video one of those is).
pub fn face_boxes(faces: &[Face], to_source: f32) -> Vec<[f32; 4]> {
    faces
        .iter()
        .map(|face| {
            [
                face.x / to_source,
                face.y / to_source,
                face.width / to_source,
                face.height / to_source,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 320;
    const H: usize = 180;

    /// A picture whose scene is `scene(x, y, look)` with a logo (a white ring on black) at the top right and, from `card`, a white card.
    fn frames(
        count: usize,
        card: std::ops::Range<usize>,
        scene: impl Fn(usize, usize, usize) -> u8,
    ) -> Watcher {
        let mut watcher = Watcher::new(W, H);
        for look in 0..count {
            let mut data = vec![0u8; W * H * 3];
            for y in 0..H {
                for x in 0..W {
                    let mut value = scene(x, y, look);
                    // The logo: a white square outline with a white dot.
                    let (lx, ly) = (x as i32 - 266, y as i32 - 8);
                    if (0..50).contains(&lx) && (0..40).contains(&ly) {
                        value = if lx < 8
                            || lx >= 42
                            || ly < 8
                            || ly >= 32
                            || ((20..30).contains(&lx) && (14..26).contains(&ly))
                        {
                            250
                        } else {
                            5
                        };
                    }
                    if card.contains(&look) && (80..240).contains(&x) && (148..172).contains(&y) {
                        value = 245;
                    }
                    data[(y * W + x) * 3..(y * W + x) * 3 + 3].fill(value);
                }
            }
            watcher.look(&Rgb {
                width: W,
                height: H,
                data: &data,
            });
        }
        watcher
    }

    fn seconds(count: usize) -> Vec<f64> {
        (0..count).map(|look| look as f64 / 5.0).collect()
    }

    /// Two camera shots of a noisy room, one with a light left half, one with a light right half.
    fn room(x: usize, y: usize, look: usize) -> u8 {
        let shot = if look < 60 { 0 } else { 1 };
        let base = if (x < W / 2) == (shot == 0) { 150 } else { 40 };
        (base + ((x * 7 + y * 13 + look * 29) % 23)) as u8
    }

    #[test]
    fn a_logo_that_stays_through_a_camera_cut_is_found_and_the_scene_is_not() {
        let watcher = frames(120, 0..0, room);
        let found = watcher.finish(&seconds(120), &[12.0], &vec![Vec::new(); 120]);
        assert_eq!(found.len(), 1, "{found:?}");
        let logo = found[0];
        assert!(logo.from.is_none());
        assert!(logo.x <= 266.0 && logo.x + logo.width >= 316.0, "{logo:?}");
        assert!(logo.y <= 8.0 && logo.y + logo.height >= 48.0, "{logo:?}");
        assert!(logo.width < 90.0 && logo.height < 70.0, "{logo:?}");
    }

    #[test]
    fn a_card_that_holds_for_a_few_seconds_is_found_with_the_seconds_it_is_on() {
        let watcher = frames(120, 30..50, room);
        let found = watcher.finish(&seconds(120), &[12.0], &vec![Vec::new(); 120]);
        let card = found
            .iter()
            .find(|overlay| overlay.from.is_some())
            .expect("a pop-up");
        // On for looks 30 to 49: 6 to 9.8 seconds, with the slide before and after.
        assert!(
            (card.from.unwrap() - (6.0 - SLIDE_IN)).abs() < 0.5,
            "{card:?}"
        );
        assert!(
            (card.to.unwrap() - (9.8 + SLIDE_OUT)).abs() < 0.5,
            "{card:?}"
        );
        assert!(card.x <= 80.0 && card.x + card.width >= 240.0, "{card:?}");
        // It sits at the bottom, so the cover reaches the edge.
        assert!((card.y + card.height - H as f32).abs() < 1.0, "{card:?}");
        // The logo is found as well, and only once.
        assert_eq!(
            found
                .iter()
                .filter(|overlay| overlay.from.is_none())
                .count(),
            1
        );
    }

    #[test]
    fn a_quiet_picture_with_a_face_in_the_corner_or_too_few_looks_has_nothing() {
        let watcher = frames(120, 0..0, room);
        // A face over the logo's place in every look: a person, not a graphic.
        let faces = vec![vec![[250.0, 0.0, 70.0, 60.0]]; 120];
        assert!(watcher.finish(&seconds(120), &[12.0], &faces).is_empty());
        let short = frames(20, 5..15, room);
        assert!(short
            .finish(&seconds(20), &[], &vec![Vec::new(); 20])
            .is_empty());
        // Nothing but a blank wall.
        let mut blank = Watcher::new(W, H);
        let data = vec![30u8; W * H * 3];
        for _ in 0..100 {
            blank.look(&Rgb {
                width: W,
                height: H,
                data: &data,
            });
        }
        assert!(blank
            .finish(&seconds(100), &[], &vec![Vec::new(); 100])
            .is_empty());
    }

    #[test]
    fn found_overlays_become_patches_in_pixels_of_the_video() {
        let overlay = Overlay {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
            from: Some(5.0),
            to: Some(8.0),
        };
        let patches = patches(&[overlay], 1280, 1920);
        assert_eq!(
            patches[0].rect,
            Rect {
                x: 15,
                y: 30,
                width: 45,
                height: 60
            }
        );
        assert_eq!((patches[0].from, patches[0].to), (Some(5.0), Some(8.0)));
    }
}
