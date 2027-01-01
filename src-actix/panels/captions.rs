//! Lettering: the captions and balloons of a page. They often float over a
//! panel's edge, where showing just the panel would cut them off.
//!
//! Letters are small marks of one height in a row on an even ground. Rows
//! close together are one text, and the ground around it is its box.

use image::{DynamicImage, RgbImage};

use super::order::{Panel, area, overlap};

/// Pages are looked at this high at most, and strips this wide.
const HEIGHT: u32 = 1800;
const WIDTH: u32 = 1200;
/// How far a mark's brightness is from its surroundings'.
const CONTRAST: i32 = 45;
/// How far a color may be from the ground's, in each channel.
const SAME: i32 = 42;

/// Edges in pixels; `x1` and `y1` are just past the end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Text {
    /// Letters are about as tall as each other; bits of a picture aren't.
    fn even(&self) -> bool {
        let (n, sum, squares) = (self.marks as f32, self.sums.0 as f32, self.sums.1 as f32);
        let mean = sum / n;
        let spread = (squares / n - mean * mean).max(0.0).sqrt();
        spread < mean * 0.27
    }
}

impl Rect {
    fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    fn h(&self) -> i32 {
        self.y1 - self.y0
    }
    fn join(&self, o: &Rect) -> Rect {
        Rect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
}

/// Some marks in a row, or rows of one text.
#[derive(Debug, Clone, Copy)]
struct Text {
    at: Rect,
    marks: usize,
    /// How tall its letters are.
    letter: i32,
    /// Their heights added up, and their squares: tells how even they are.
    sums: (i32, i32),
    /// The color it stands on.
    ground: [u8; 3],
}

/// Each pixel's brightness less the average around it, by way of sums over
/// everything above and left of it.
fn contrast(luma: &[u8], w: usize, h: usize, reach: usize) -> Vec<i32> {
    let mut sums = vec![0u64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0u64;
        for x in 0..w {
            row += u64::from(luma[y * w + x]);
            sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + row;
        }
    }
    let mut out = vec![0; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(reach), (y + reach + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(reach), (x + reach + 1).min(w));
            let sum = sums[y1 * (w + 1) + x1] + sums[y0 * (w + 1) + x0]
                - sums[y0 * (w + 1) + x1]
                - sums[y1 * (w + 1) + x0];
            let mean = sum / ((y1 - y0) * (x1 - x0)) as u64;
            out[y * w + x] = i32::from(luma[y * w + x]) - mean as i32;
        }
    }
    out
}

/// Connected marks as tall as letters are.
fn marks(ink: &[bool], w: usize, h: usize) -> Vec<Rect> {
    // Two pages side by side are no wider for lettering, nor is a long strip
    let page = if h > w * 2 { w } else { h * 2 / 3 };
    let (least, most) = ((page / 170).max(4) as i32, (page / 30) as i32);
    let mut seen = vec![false; ink.len()];
    let (mut out, mut stack) = (Vec::new(), Vec::new());
    for start in 0..ink.len() {
        if !ink[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut n, mut at) = (
            0i32,
            Rect {
                x0: w as i32,
                y0: h as i32,
                x1: 0,
                y1: 0,
            },
        );
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            n += 1;
            at = at.join(&Rect {
                x0: x as i32,
                y0: y as i32,
                x1: x as i32 + 1,
                y1: y as i32 + 1,
            });
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if ink[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        // Italic letters run together, but not for a whole line
        if (least..=most).contains(&at.h()) && at.w() <= at.h() * 6 && n * 8 >= at.w() * at.h() {
            out.push(at);
        }
    }
    out
}

/// Put together what belongs together, until nothing does.
fn group(mut all: Vec<Text>, near: impl Fn(&Text, &Text) -> bool) -> Vec<Text> {
    let mut i = 0;
    while i < all.len() {
        // What was joined to this one may bring it next to more
        match (0..all.len()).find(|j| *j != i && near(&all[i], &all[*j])) {
            Some(j) => {
                let (a, b) = (all[i], all[j]);
                let (na, nb) = (a.marks as i32, b.marks as i32);
                let both = Text {
                    at: a.at.join(&b.at),
                    marks: a.marks + b.marks,
                    letter: (a.sums.0 + b.sums.0) / (na + nb),
                    sums: (a.sums.0 + b.sums.0, a.sums.1 + b.sums.1),
                    ground: if na > nb { a.ground } else { b.ground },
                };
                let (low, high) = (i.min(j), i.max(j));
                all[low] = both;
                all.swap_remove(high);
                i = low;
            }
            None => i += 1,
        }
    }
    all
}

/// Whether `a` is at most `most` times as large as `b`, and the other way.
fn alike(a: i32, b: i32, most: f32) -> bool {
    a.max(b) as f32 <= a.min(b).max(1) as f32 * most
}

fn rows(marks: Vec<Rect>) -> Vec<Text> {
    let mut all: Vec<Text> = marks
        .into_iter()
        .map(|at| Text {
            at,
            marks: 1,
            letter: at.h(),
            sums: (at.h(), at.h() * at.h()),
            ground: [0; 3],
        })
        .collect();
    all.sort_by_key(|t| (t.at.x0, t.at.y0));
    // Left to right, each mark continues the row that ends just before it
    let mut out: Vec<Text> = Vec::new();
    for t in all {
        let row = out
            .iter_mut()
            .filter(|r| {
                let tall = r.letter.max(t.letter);
                let middle = (r.at.y0 + r.at.y1 - t.at.y0 - t.at.y1).abs();
                let gap = t.at.x0 - r.at.x1;
                middle <= tall
                    && gap <= tall * 6 / 5
                    && gap > -tall
                    && alike(r.letter, t.letter, 1.7)
            })
            .min_by_key(|r| (t.at.x0 - r.at.x1).abs());
        match row {
            Some(r) => {
                r.at = r.at.join(&t.at);
                r.marks += 1;
                r.sums = (r.sums.0 + t.sums.0, r.sums.1 + t.sums.1);
                r.letter = r.sums.0 / r.marks as i32;
            }
            None => out.push(t),
        }
    }
    out.retain(|r| r.marks >= 2 && r.at.h() <= r.letter * 2);
    out
}

fn same(a: &[u8; 3], b: &[u8; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() <= SAME)
}

/// The color letters stand on, when they do stand on an even one.
fn ground(page: &RgbImage, ink: &[bool], at: &Rect) -> Option<[u8; 3]> {
    let w = page.width() as usize;
    let mut channels: [Vec<u8>; 3] = Default::default();
    for y in at.y0..at.y1 {
        for x in at.x0..at.x1 {
            if !ink[y as usize * w + x as usize] {
                let p = page.get_pixel(x as u32, y as u32).0;
                for (c, v) in channels.iter_mut().zip(p) {
                    c.push(v);
                }
            }
        }
    }
    let n = channels[0].len();
    if n < 20 {
        return None;
    }
    let color = [0, 1, 2].map(|c| {
        let mut sorted = channels[c].clone();
        sorted.sort_unstable();
        sorted[n / 2]
    });
    let even = (0..n)
        .filter(|i| same(&[channels[0][*i], channels[1][*i], channels[2][*i]], &color))
        .count();
    (even * 100 >= n * 72).then_some(color)
}

/// Widen a text to the box or balloon it is in: outward over its ground until
/// that ends, and over the line around it.
fn surround(page: &RgbImage, text: &Text) -> Rect {
    let (w, h) = (page.width() as i32, page.height() as i32);
    let mut at = text.at;
    let mut open = [true; 4];
    for _ in 0..text.letter * 3 {
        for (side, open) in open.iter_mut().enumerate() {
            if !*open {
                continue;
            }
            let mut next = at;
            let line: Vec<(i32, i32)> = match side {
                0 => {
                    next.x0 -= 1;
                    (at.y0..at.y1).map(|y| (next.x0, y)).collect()
                }
                1 => {
                    next.y0 -= 1;
                    (at.x0..at.x1).map(|x| (x, next.y0)).collect()
                }
                2 => {
                    next.x1 += 1;
                    (at.y0..at.y1).map(|y| (at.x1, y)).collect()
                }
                _ => {
                    next.y1 += 1;
                    (at.x0..at.x1).map(|x| (x, at.y1)).collect()
                }
            };
            let on = line
                .iter()
                .filter(|(x, y)| {
                    (0..w).contains(x)
                        && (0..h).contains(y)
                        && same(&page.get_pixel(*x as u32, *y as u32).0, &text.ground)
                })
                .count();
            // A balloon's line is round, so its ends come first
            if on * 2 > line.len() {
                at = next;
            } else {
                *open = false;
            }
        }
    }
    let edge = (text.letter * 2 / 5).max(3);
    // Over the line around it, unless what is outside starts right away
    let over = |side: usize| {
        let [near, far] = [2, edge + 2].map(|out| middle(page, &at, side, out));
        match (near, far) {
            (Some(near), Some(far)) if same(&near, &far) && !same(&near, &text.ground) => 1,
            _ => edge,
        }
    };
    Rect {
        x0: (at.x0 - over(0)).max(0),
        y0: (at.y0 - over(1)).max(0),
        x1: (at.x1 + over(2)).min(w),
        y1: (at.y1 + over(3)).min(h),
    }
}

/// The usual color along the middle of a side (left, top, right, bottom),
/// `out` pixels outside of it.
fn middle(page: &RgbImage, at: &Rect, side: usize, out: i32) -> Option<[u8; 3]> {
    let third = |a: i32, b: i32| a + (b - a) / 3..b - (b - a) / 3;
    let line: Vec<(i32, i32)> = match side {
        0 => third(at.y0, at.y1).map(|y| (at.x0 - out, y)).collect(),
        1 => third(at.x0, at.x1).map(|x| (x, at.y0 - out)).collect(),
        2 => third(at.y0, at.y1).map(|y| (at.x1 - 1 + out, y)).collect(),
        _ => third(at.x0, at.x1).map(|x| (x, at.y1 - 1 + out)).collect(),
    };
    let colors: Vec<[u8; 3]> = line
        .into_iter()
        .filter_map(|(x, y)| {
            let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
            Some(page.get_pixel_checked(x, y)?.0)
        })
        .collect();
    (!colors.is_empty()).then(|| {
        [0, 1, 2].map(|c| {
            let mut all: Vec<u8> = colors.iter().map(|p| p[c]).collect();
            all.sort_unstable();
            all[all.len() / 2]
        })
    })
}

/// The captions and balloons of a page, as fractions of it.
pub fn find(page: &DynamicImage) -> Vec<Panel> {
    let strip = page.height() > page.width() * 2;
    let (most_w, most_h) = if strip {
        (WIDTH, u32::MAX)
    } else {
        (u32::MAX, HEIGHT)
    };
    let small = if page.width() > most_w || page.height() > most_h {
        page.resize(most_w, most_h, image::imageops::FilterType::Triangle)
            .into_rgb8()
    } else {
        page.to_rgb8()
    };
    let (w, h) = (small.width() as usize, small.height() as usize);
    if w < 200 || h < 200 {
        return Vec::new();
    }
    let luma: Vec<u8> = small
        .pixels()
        .map(|p| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
        })
        .collect();
    let relief = contrast(&luma, w, h, w.min(h) / 50);
    let mut found: Vec<(Rect, Text)> = Vec::new();
    for dark in [true, false] {
        let ink: Vec<bool> = relief
            .iter()
            .map(|v| if dark { *v < -CONTRAST } else { *v > CONTRAST })
            .collect();
        let mut rows = rows(marks(&ink, w, h));
        // Checked row by row, so that a busy picture beside a text isn't
        // taken for a part of it
        rows.retain_mut(|t| match ground(&small, &ink, &t.at) {
            Some(color) => {
                t.ground = color;
                true
            }
            None => false,
        });
        let texts = group(rows, |a, b| {
            let tall = a.letter.max(b.letter);
            let gap = a.at.y0.max(b.at.y0) - a.at.y1.min(b.at.y1);
            let beside = a.at.x1.min(b.at.x1) - a.at.x0.max(b.at.x0);
            gap <= tall
                && gap > -tall
                && beside > 0
                && alike(a.letter, b.letter, 1.5)
                && same(&a.ground, &b.ground)
        });
        for t in texts {
            // A word or so at least, wider than it is tall for its rows
            if t.marks >= 5 && t.at.w() >= t.letter * 2 && t.even() {
                found.push((surround(&small, &t), t));
            }
        }
    }
    // Words that line up below each other can split a text into columns
    let mut i = 0;
    while i < found.len() {
        let joined = (i + 1..found.len()).find(|j| {
            let ((a, ta), (b, tb)) = (&found[i], &found[*j]);
            let (w, h) = (
                a.x1.min(b.x1) - a.x0.max(b.x0),
                a.y1.min(b.y1) - a.y0.max(b.y0),
            );
            w > 0
                && h > 0
                && w * h * 5 > (a.w() * a.h()).min(b.w() * b.h())
                && alike(ta.letter, tb.letter, 1.3)
        });
        match joined {
            Some(j) => {
                found[i].0 = found[i].0.join(&found[j].0);
                found.swap_remove(j);
                i = 0;
            }
            None => i += 1,
        }
    }
    found
        .into_iter()
        .map(|(r, _)| {
            [
                r.x0 as f32 / w as f32,
                r.y0 as f32 / h as f32,
                r.w() as f32 / w as f32,
                r.h() as f32 / h as f32,
            ]
        })
        // Lettering this large is a title or a sound, and part of the picture
        .filter(|p| area(p) < 0.15)
        .collect()
}

/// How far two boxes are apart, when they are above or beside each other.
fn distance(a: &Panel, b: &Panel) -> Option<f32> {
    let across = a[0].max(b[0]) - (a[0] + a[2]).min(b[0] + b[2]);
    let down = a[1].max(b[1]) - (a[1] + a[3]).min(b[1] + b[3]);
    (across < 0.0 || down < 0.0).then(|| across.max(down))
}

/// For each panel, the captions that stick out of it and have to be shown
/// along with it.
pub fn outside(panels: &[Panel], captions: &[Panel]) -> Vec<Vec<Panel>> {
    let mut out = vec![Vec::new(); panels.len()];
    for c in captions {
        let inside: Vec<f32> = panels.iter().map(|p| overlap(c, p) / area(c)).collect();
        // Whole in some panel already
        if inside.iter().any(|i| *i > 0.97) {
            continue;
        }
        let most = (0..panels.len()).max_by(|a, b| inside[*a].total_cmp(&inside[*b]));
        let Some(most) = most else { continue };
        if inside[most] > 0.02 {
            for (i, part) in inside.iter().enumerate() {
                // One in the middle between two would look cut in both
                if i == most || *part > 0.35 {
                    out[i].push(*c);
                }
            }
            continue;
        }
        // In the space between panels: read with the nearest
        let near = (0..panels.len())
            .filter_map(|i| Some((i, distance(&panels[i], c)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = near.filter(|(_, d)| *d < 0.02) {
            out[i].push(*c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn fill(page: &mut RgbImage, [x0, y0, x1, y1]: [u32; 4], color: [u8; 3]) {
        for y in y0..y1 {
            for x in x0..x1 {
                page.put_pixel(x, y, Rgb(color));
            }
        }
    }

    /// A box with rows of made-up letters.
    fn caption(page: &mut RgbImage, at: [u32; 4], ground: [u8; 3], ink: [u8; 3]) {
        fill(page, at, ink);
        fill(page, [at[0] + 3, at[1] + 3, at[2] - 3, at[3] - 3], ground);
        let mut y = at[1] + 14;
        while y + 14 < at[3] {
            let mut x = at[0] + 16;
            let mut n = 0;
            while x + 20 < at[2] {
                // An H, or a space now and then
                if n % 6 != 5 {
                    fill(page, [x, y, x + 2, y + 12], ink);
                    fill(page, [x + 7, y, x + 9, y + 12], ink);
                    fill(page, [x, y + 5, x + 9, y + 7], ink);
                }
                x += 12;
                n += 1;
            }
            y += 18;
        }
    }

    #[test]
    fn captions_are_found_on_any_ground() {
        let mut page = RgbImage::from_pixel(1000, 1500, Rgb([10, 10, 10]));
        // A striped picture, which has marks but no letters
        for y in 400..1400 {
            for x in 50..950 {
                let v = if (x / 9 + y / 23) % 2 == 0 { 90 } else { 170 };
                page.put_pixel(x, y, Rgb([v, 60, 200 - v]));
            }
        }
        let boxes = [
            ([60, 340, 380, 440], [0, 0, 0], [255, 255, 255]),
            ([500, 700, 800, 780], [255, 255, 255], [0, 0, 0]),
            ([600, 1350, 900, 1450], [110, 170, 210], [0, 0, 0]),
        ];
        for (at, ground, ink) in boxes {
            caption(&mut page, at, ground, ink);
        }
        let mut found = find(&DynamicImage::ImageRgb8(page));
        found.sort_by(|a, b| a[1].total_cmp(&b[1]));
        assert_eq!(found.len(), 3, "{found:?}");
        for (f, (at, ..)) in found.iter().zip(boxes) {
            let real = [
                at[0] as f32 / 1000.0,
                at[1] as f32 / 1500.0,
                (at[2] - at[0]) as f32 / 1000.0,
                (at[3] - at[1]) as f32 / 1500.0,
            ];
            assert!(
                overlap(f, &real) > area(&real) * 0.97 && area(f) < area(&real) * 1.15,
                "{f:?} for {real:?}"
            );
        }
    }

    #[test]
    fn a_caption_without_a_line_ends_where_it_ends() {
        let mut page = RgbImage::from_pixel(1000, 1500, Rgb([255, 255, 255]));
        for y in 400..1400 {
            for x in 50..950 {
                page.put_pixel(x, y, Rgb([70, 130, 80]));
            }
        }
        caption(&mut page, [300, 340, 620, 440], [12, 12, 12], [250; 3]);
        let found = find(&DynamicImage::ImageRgb8(page));
        assert_eq!(found.len(), 1, "{found:?}");
        // None of the white above it
        assert!((found[0][1] * 1500.0 - 340.0).abs() < 2.5, "{found:?}");
    }

    #[test]
    fn only_what_sticks_out_is_added() {
        let panels = [
            [0.0, 0.0, 1.0, 0.45],
            [0.0, 0.5, 0.6, 0.4],
            [0.5, 0.6, 0.5, 0.4],
        ];
        let over_the_edge = [0.1, 0.47, 0.3, 0.06];
        let inside = [0.1, 0.1, 0.2, 0.1];
        let in_the_next = [0.52, 0.7, 0.2, 0.05];
        let between = [0.7, 0.455, 0.2, 0.03];
        let far = [0.0, 0.97, 0.2, 0.02];
        let out = outside(&panels, &[over_the_edge, inside, in_the_next, between, far]);
        assert_eq!(out, [vec![between], vec![over_the_edge], vec![]]);
        assert!(outside(&[], &[inside]).is_empty());
    }

    /// Runs when TRIXTR_TEST_PAGE names a picture of a page; with
    /// TRIXTR_TEST_MODEL its panels are found too. Draws both next to it.
    #[test]
    fn a_real_page() {
        let Ok(path) = std::env::var("TRIXTR_TEST_PAGE") else {
            eprintln!("no page; skipping");
            return;
        };
        let page = crate::comics::archive::decode(&std::fs::read(&path).unwrap()).unwrap();
        let captions = find(&page);
        let panels = std::env::var("TRIXTR_TEST_MODEL").map_or(Vec::new(), |m| {
            crate::panels::model::Model::new(m.into())
                .find(&page)
                .unwrap()
                .0
        });
        let mut out = page.to_rgb8();
        let (w, h) = (out.width() as f32, out.height() as f32);
        let mut frame = |p: &Panel, color: [u8; 3]| {
            let (x0, y0) = ((p[0] * w) as u32, (p[1] * h) as u32);
            let (x1, y1) = (((p[0] + p[2]) * w) as u32, ((p[1] + p[3]) * h) as u32);
            for (x, y) in (x0..x1)
                .flat_map(|x| (0..3).flat_map(move |t| [(x, y0 + t), (x, y1.saturating_sub(t))]))
                .chain((y0..y1).flat_map(|y| {
                    (0..3).flat_map(move |t| [(x0 + t, y), (x1.saturating_sub(t), y)])
                }))
            {
                if x < out.width() && y < out.height() {
                    out.put_pixel(x, y, Rgb(color));
                }
            }
        };
        panels.iter().for_each(|p| frame(p, [0, 255, 0]));
        captions.iter().for_each(|p| frame(p, [0, 200, 255]));
        for (p, more) in panels.iter().zip(outside(&panels, &captions)) {
            eprintln!("{p:?} with {more:?}");
            more.iter().for_each(|c| frame(c, [255, 0, 255]));
        }
        let jpeg = crate::comics::archive::encode_jpeg(&out, 85).unwrap();
        std::fs::write(format!("{path}.found.jpg"), jpeg).unwrap();
    }
}
