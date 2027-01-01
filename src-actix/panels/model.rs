//! PanelGlide, a model that finds comic panels (Apache-2.0, trained on
//! Manga109-s among others). It is downloaded once, when someone asks for it,
//! and everything then happens on this machine.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use image::DynamicImage;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use super::order::{Panel, area, overlap};

/// One exact version; its checksum is checked after the download.
pub const URL: &str = "https://huggingface.co/nirmoh/panelglide/resolve/59660014da990c9806075a0a97600d5643cc8cf9/panelglide.onnx";
pub const SHA256: &str = "b8a83c47e22749ddaf9b1f35afc7981751b0df9f76f59ceaffd4ca3025c91eb4";
pub const SIZE: u64 = 126_665_532;

const SIDE: usize = 576;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
/// Surely a panel, and perhaps one.
const SURE: f32 = 0.5;
const MAYBE: f32 = 0.25;

pub struct Model {
    path: PathBuf,
    session: Mutex<Option<Session>>,
}

/// ONNX Runtime allows one environment in a process, so it is kept even when
/// loading the model fails.
fn environment() -> Result<&'static Environment, String> {
    static ONE: OnceLock<Result<Environment, String>> = OnceLock::new();
    ONE.get_or_init(|| {
        // Nothing about what is read leaves this machine
        ort::init()
            .with_name("trixtr")
            .with_telemetry(false)
            .build()
            .map_err(|e| format!("the panel model can't start: {e}"))
    })
    .as_ref()
    .map_err(Clone::clone)
}

impl Model {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            session: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn installed(&self) -> bool {
        self.path.metadata().is_ok_and(|m| m.len() == SIZE)
    }

    /// The panels of a page, and whether they can be trusted. Takes a while
    /// and blocks.
    pub fn find(&self, page: &DynamicImage) -> Result<(Vec<Panel>, bool), String> {
        let small = page
            .resize_exact(
                SIDE as u32,
                SIDE as u32,
                image::imageops::FilterType::Triangle,
            )
            .into_rgb8();
        let mut input = vec![0f32; 3 * SIDE * SIDE];
        for (i, pixel) in small.pixels().enumerate() {
            for c in 0..3 {
                input[c * SIDE * SIDE + i] = (f32::from(pixel[c]) / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let fail = |e: &dyn std::fmt::Display| format!("the panel model failed: {e}");
        let mut guard = self.session.lock().map_err(|e| fail(&e))?;
        if guard.is_none() {
            let threads =
                std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
            let session = Session::builder(environment()?)
                .map_err(|e| fail(&e))?
                .with_intra_threads(threads)
                .map_err(|e| fail(&e))?
                .commit_from_file(&self.path)
                .map_err(|e| fail(&e))?;
            *guard = Some(session);
        }
        let session = guard.as_mut().ok_or("the panel model isn't loaded")?;
        let name = session
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .unwrap_or_default();
        let tensor = Tensor::from_array(([1usize, 3, SIDE, SIDE], input)).map_err(|e| fail(&e))?;
        let out = session
            .run(ort::inputs![name => tensor])
            .map_err(|e| fail(&e))?;
        let boxes = out.get("dets").ok_or("the panel model has no boxes")?;
        let scores = out.get("labels").ok_or("the panel model has no scores")?;
        let (_, boxes) = boxes.try_extract_tensor::<f32>().map_err(|e| fail(&e))?;
        let (shape, scores) = scores.try_extract_tensor::<f32>().map_err(|e| fail(&e))?;
        let classes = shape.last().copied().unwrap_or(1).max(1) as usize;
        let found = boxes
            .as_chunks::<4>()
            .0
            .iter()
            .zip(scores.chunks_exact(classes))
            .map(|(b, s)| (*b, 1.0 / (1.0 + (-s[0]).exp())))
            .collect();
        Ok(choose(found))
    }
}

/// Pick the panels from everything the model proposed: boxes as center and
/// size, with their scores.
fn choose(mut found: Vec<([f32; 4], f32)>) -> (Vec<Panel>, bool) {
    found.retain(|(b, s)| *s >= MAYBE && b.iter().all(|v| v.is_finite()));
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (mut panels, mut doubt): (Vec<Panel>, f32) = (Vec::new(), 0.0);
    for ([cx, cy, w, h], score) in found {
        let (x0, y0) = (
            (cx - w / 2.0).clamp(0.0, 1.0),
            (cy - h / 2.0).clamp(0.0, 1.0),
        );
        let (x1, y1) = (
            (cx + w / 2.0).clamp(0.0, 1.0),
            (cy + h / 2.0).clamp(0.0, 1.0),
        );
        let p = [x0, y0, x1 - x0, y1 - y0];
        if area(&p) < 0.006 {
            continue;
        }
        let double = panels.iter().any(|q| {
            let both = overlap(&p, q);
            both / (area(&p) + area(q) - both) > 0.6
        });
        if double {
            continue;
        }
        if score >= SURE {
            panels.push(p);
        } else {
            // Something may be there that no panel covers
            let covered: f32 = panels.iter().map(|q| overlap(&p, q)).sum();
            doubt += (area(&p) - covered).max(0.0);
        }
    }
    let covered: f32 = panels.iter().map(area).sum();
    let sure = !panels.is_empty() && panels.len() <= 30 && doubt < 0.08 && covered > 0.45;
    (panels, sure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposals_become_panels_once_each() {
        let (panels, sure) = choose(vec![
            ([0.25, 0.5, 0.5, 1.0], 0.95),
            ([0.26, 0.5, 0.5, 0.98], 0.7),
            ([0.75, 0.5, 0.5, 1.0], 0.9),
            ([0.5, 0.5, 0.05, 0.05], 0.9),
            ([0.75, 0.5, 0.4, 0.9], 0.3),
        ]);
        assert_eq!(panels.len(), 2);
        assert!(sure, "the doubtful one is covered");
        let (_, sure) = choose(vec![
            ([0.25, 0.5, 0.5, 1.0], 0.95),
            ([0.75, 0.5, 0.5, 1.0], 0.4),
        ]);
        assert!(!sure, "half the page is in doubt");
    }

    /// Runs when TRIXTR_TEST_MODEL names the downloaded model.
    #[test]
    fn the_real_model_finds_drawn_panels() {
        let Ok(path) = std::env::var("TRIXTR_TEST_MODEL") else {
            eprintln!("no model; skipping");
            return;
        };
        let layout = [
            [0.05, 0.04, 0.9, 0.28],
            [0.05, 0.35, 0.43, 0.28],
            [0.52, 0.35, 0.43, 0.28],
            [0.05, 0.66, 0.9, 0.3],
        ];
        let page = crate::panels::gutters::tests::draw(1000, 1500, 255, &layout);
        // A file that won't load doesn't keep the right one from loading later
        assert!(Model::new("Cargo.toml".into()).find(&page).is_err());
        let (panels, sure) = Model::new(path.into()).find(&page).unwrap();
        assert!(sure && panels.len() == 4, "{panels:?}");
    }
}
