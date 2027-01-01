//! Finding panels without the model: by the empty gutters between them. Works
//! on pages laid out in a plain grid, and knows when it doesn't.

use image::{DynamicImage, GrayImage};

use super::order::{Panel, area};

/// Pages are looked at in about this height.
const HEIGHT: u32 = 1000;

#[derive(Clone, Copy)]
struct Region {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

struct Ink {
    width: u32,
    height: u32,
    on: Vec<bool>,
}

impl Ink {
    /// Everything that differs from the paper.
    fn new(page: &GrayImage, paper: u8) -> Self {
        Self {
            width: page.width(),
            height: page.height(),
            on: page
                .as_raw()
                .iter()
                .map(|p| p.abs_diff(paper) > 36)
                .collect(),
        }
    }
    fn at(&self, x: u32, y: u32) -> bool {
        self.on[(y * self.width + x) as usize]
    }
    /// A speck is noise; the frame of a panel is at least two pixels, one on
    /// each side.
    fn row_empty(&self, y: u32, r: Region) -> bool {
        (r.x0..r.x1).filter(|x| self.at(*x, y)).take(2).count() < 2
    }
    fn column_empty(&self, x: u32, r: Region) -> bool {
        (r.y0..r.y1).filter(|y| self.at(x, *y)).take(2).count() < 2
    }
    fn trim(&self, mut r: Region) -> Region {
        while r.y0 < r.y1 && self.row_empty(r.y0, r) {
            r.y0 += 1;
        }
        while r.y1 > r.y0 && self.row_empty(r.y1 - 1, r) {
            r.y1 -= 1;
        }
        while r.x0 < r.x1 && self.column_empty(r.x0, r) {
            r.x0 += 1;
        }
        while r.x1 > r.x0 && self.column_empty(r.x1 - 1, r) {
            r.x1 -= 1;
        }
        r
    }

    /// How much of a region's four edges is drawn on: a framed panel's are
    /// nearly all ink.
    fn framed(&self, r: Region) -> f32 {
        let depth = 4.min((r.x1 - r.x0) / 2).min((r.y1 - r.y0) / 2).max(1);
        let along_x = |from: u32, to: u32| {
            (r.x0..r.x1)
                .filter(|x| (from..to).any(|y| self.at(*x, y)))
                .count() as f32
                / (r.x1 - r.x0) as f32
        };
        let along_y = |from: u32, to: u32| {
            (r.y0..r.y1)
                .filter(|y| (from..to).any(|x| self.at(x, *y)))
                .count() as f32
                / (r.y1 - r.y0) as f32
        };
        let sides = [
            along_x(r.y0, r.y0 + depth),
            along_x(r.y1 - depth, r.y1),
            along_y(r.x0, r.x0 + depth),
            along_y(r.x1 - depth, r.x1),
        ];
        sides.iter().sum::<f32>() / 4.0
    }

    /// Parts of `from..to` between empty bands at least `least` wide.
    fn parts(from: u32, to: u32, least: u32, empty: impl Fn(u32) -> bool) -> Vec<(u32, u32)> {
        let (mut out, mut start, mut blank) = (Vec::new(), from, 0);
        for i in from..to {
            if empty(i) {
                blank += 1;
                continue;
            }
            if blank >= least && i - blank > start {
                out.push((start, i - blank));
                start = i;
            }
            blank = 0;
        }
        out.push((start, to));
        out
    }

    fn cut(&self, r: Region, depth: u32, out: &mut Vec<Region>) {
        let r = self.trim(r);
        if r.x1 <= r.x0 || r.y1 <= r.y0 {
            return;
        }
        if depth < 8 {
            let least = (self.height / 250).max(3);
            let rows = Self::parts(r.y0, r.y1, least, |y| self.row_empty(y, r));
            if rows.len() > 1 {
                for (y0, y1) in rows {
                    self.cut(Region { y0, y1, ..r }, depth + 1, out);
                }
                return;
            }
            let columns = Self::parts(r.x0, r.x1, least, |x| self.column_empty(x, r));
            if columns.len() > 1 {
                for (x0, x1) in columns {
                    self.cut(Region { x0, x1, ..r }, depth + 1, out);
                }
                return;
            }
        }
        out.push(r);
    }
}

fn try_paper(page: &GrayImage, paper: u8) -> (Vec<Panel>, bool) {
    let ink = Ink::new(page, paper);
    let (w, h) = (ink.width as f32, ink.height as f32);
    let whole = Region {
        x0: 0,
        y0: 0,
        x1: ink.width,
        y1: ink.height,
    };
    let content = ink.trim(whole);
    let mut regions = Vec::new();
    ink.cut(whole, 0, &mut regions);
    let (mut panels, mut frames, mut dropped) = (Vec::new(), 0.0, 0.0);
    for r in regions {
        let p = [
            r.x0 as f32 / w,
            r.y0 as f32 / h,
            (r.x1 - r.x0) as f32 / w,
            (r.y1 - r.y0) as f32 / h,
        ];
        // Page numbers, credits under the page
        if area(&p) < 0.012 || p[2] < 0.05 || p[3] < 0.035 {
            dropped += area(&p);
            continue;
        }
        frames += ink.framed(r);
        panels.push(p);
    }
    let inked = ((content.x1 - content.x0) as f32 / w) * ((content.y1 - content.y0) as f32 / h);
    let covered: f32 = panels.iter().map(area).sum();
    let sure = panels.len() >= 2
        && panels.len() <= 24
        && covered > inked * 0.7
        && dropped < 0.04
        && frames / panels.len() as f32 > 0.8;
    (panels, sure)
}

/// The panels of a page, and whether they can be trusted.
pub fn find(page: &DynamicImage) -> (Vec<Panel>, bool) {
    let gray = if page.height() > HEIGHT {
        page.resize(u32::MAX, HEIGHT, image::imageops::FilterType::Triangle)
            .into_luma8()
    } else {
        page.to_luma8()
    };
    if gray.width() < 40 || gray.height() < 40 {
        return (Vec::new(), false);
    }
    // The paper's shade is that of most of the edge
    let (w, h) = gray.dimensions();
    let mut edge: Vec<u8> = (0..w)
        .flat_map(|x| [gray.get_pixel(x, 2)[0], gray.get_pixel(x, h - 3)[0]])
        .chain((0..h).flat_map(|y| [gray.get_pixel(2, y)[0], gray.get_pixel(w - 3, y)[0]]))
        .collect();
    edge.sort_unstable();
    let mut best = (Vec::new(), false);
    for paper in [edge[edge.len() / 2], 255, 0] {
        let found = try_paper(&gray, paper);
        if found.1 {
            return found;
        }
        if found.0.len() > best.0.len() {
            best = found;
        }
    }
    best
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::panels::order::overlap;
    use image::{Rgb, RgbImage};

    /// A page with these panels: black frames, noisy art inside.
    pub fn draw(w: u32, h: u32, paper: u8, panels: &[Panel]) -> DynamicImage {
        let mut img = RgbImage::from_pixel(w, h, Rgb([paper; 3]));
        let frame = 255 - paper;
        for (n, p) in panels.iter().enumerate() {
            let (x0, y0) = ((p[0] * w as f32) as u32, (p[1] * h as f32) as u32);
            let (x1, y1) = (
                ((p[0] + p[2]) * w as f32) as u32,
                ((p[1] + p[3]) * h as f32) as u32,
            );
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let border = x < x0 + 4 || y < y0 + 4 || x + 4 >= x1 || y + 4 >= y1;
                    let art = ((x * 7 + y * 13 + n as u32 * 50) % 200) as u8;
                    // Half the art is as blank as the paper
                    let blank = (y - y0) < (y1 - y0) / 2;
                    let c = if border {
                        frame
                    } else if blank {
                        paper
                    } else {
                        art
                    };
                    img.put_pixel(x, y, Rgb([c, c, c.wrapping_add(20)]));
                }
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    #[test]
    fn framed_panels_are_found_on_white_and_black_pages() {
        let layout = [
            [0.04, 0.04, 0.3, 0.55],
            [0.36, 0.04, 0.6, 0.26],
            [0.36, 0.32, 0.6, 0.27],
            [0.04, 0.61, 0.92, 0.35],
        ];
        for paper in [255, 0] {
            let (found, sure) = find(&draw(1000, 1500, paper, &layout));
            assert!(sure, "paper {paper}");
            assert_eq!(found.len(), 4);
            for p in &layout {
                let best = found
                    .iter()
                    .map(|f| overlap(f, p) / area(p).max(area(f)))
                    .fold(0.0, f32::max);
                assert!(best > 0.95, "{best}");
            }
        }
    }

    #[test]
    fn a_page_without_gutters_is_not_trusted() {
        let (_, sure) = find(&draw(800, 1200, 255, &[[0.0, 0.0, 1.0, 1.0]]));
        assert!(!sure, "a splash page");
        // Something lies across the gutter
        let mut page = draw(
            800,
            1200,
            255,
            &[[0.05, 0.05, 0.9, 0.4], [0.05, 0.5, 0.9, 0.45]],
        )
        .into_rgb8();
        for y in 500..700 {
            for x in 300..400 {
                page.put_pixel(x, y, Rgb([200, 30, 30]));
            }
        }
        let (_, sure) = find(&DynamicImage::ImageRgb8(page));
        assert!(!sure);
    }
}
