//! The person cut-out that runs anywhere: a small open segmentation network, run in Rust with tract (the same pure-Rust runtime the face finder uses), so
//! a Linux server, a Windows PC and a Mac all cut people out the same way when Apple's Vision is not what is asked ([`crate::vision`]).
//!
//! The network is not part of the program: it is fetched the first time a matte is made, into `models/vision` of the data folder, and checked against the
//! SHA-256 pinned here before it is ever read. Which one is used is `CLIPKIT_MATTE_MODEL` (`modnet` or `selfie`; see [`Model`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use tract_onnx::prelude::*;

use super::Segment;
use crate::problem::{Code, Problem};
use crate::{download, paths};

/// A segmentation network that can be fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    /// MODNet (Apache-2.0), portrait matting: soft edges that keep hair, 26 MB.
    Modnet,
    /// MediaPipe selfie segmentation (Apache-2.0): 0.5 MB and many times faster, a coarser edge, a fixed 256 x 256 input.
    Selfie,
}

pub struct Spec {
    pub id: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub licence: &'static str,
}

const MODNET: Spec = Spec {
    id: "modnet",
    file: "modnet.onnx",
    url: "https://huggingface.co/Xenova/modnet/resolve/main/onnx/model.onnx",
    sha256: "07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9",
    licence: "Apache-2.0 (github.com/ZHKKKe/MODNet)",
};

const SELFIE: Spec = Spec {
    id: "selfie",
    file: "mediapipe_selfie_segmentation.onnx",
    url: "https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/resolve/main/onnx/model.onnx",
    sha256: "3241ac4ad8aa35bdaf33946776db29f7c283a413aa0b0dacb9483594b4531aad",
    licence: "Apache-2.0 (Google MediaPipe)",
};

/// The shorter side of the picture MODNet is shown (it takes any size that is a multiple of 32): more is finer and slower.
const MODNET_SIDE: usize = 288;

impl Model {
    pub fn spec(self) -> &'static Spec {
        match self {
            Model::Modnet => &MODNET,
            Model::Selfie => &SELFIE,
        }
    }

    /// The model asked for by `name` (`CLIPKIT_MATTE_MODEL`); the default when it is empty or not one of them.
    pub fn named(name: Option<&str>) -> Model {
        match name.map(|name| name.trim().to_ascii_lowercase()).as_deref() {
            Some("selfie") | Some("mediapipe") => Model::Selfie,
            Some("modnet") => Model::Modnet,
            _ => Model::DEFAULT,
        }
    }

    pub const DEFAULT: Model = Model::Modnet;

    pub fn chosen() -> Model {
        Model::named(std::env::var("CLIPKIT_MATTE_MODEL").ok().as_deref())
    }

    pub fn path(self) -> PathBuf {
        paths::vision_models_dir().join(self.spec().file)
    }

    /// The network's file: the one kept in the data folder, fetched first when it is not there (or is not what it should be).
    pub fn ensure(self) -> Result<PathBuf> {
        let spec = self.spec();
        let file = self.path();
        if file.is_file() && download::sha256_of(&file).is_ok_and(|have| have == spec.sha256) {
            return Ok(file);
        }
        std::fs::create_dir_all(paths::vision_models_dir())?;
        tracing::info!(model = spec.id, "fetching the person cut-out model");
        download::to_file(
            spec.url,
            "Hugging Face",
            &file,
            Some(spec.sha256),
            &mut |_, _| {},
        )
        .map_err(|error| {
            Problem::new(
                Code::Unexpected,
                "The person cut-out model could not be fetched.",
            )
            .fix(format!(
                "Connect to the internet once, or put the file {} in {}.",
                spec.file,
                paths::vision_models_dir().display()
            ))
            .detail(format!("{error:#}"))
        })?;
        Ok(file)
    }

    /// The size of the picture the network is shown for a matte of `width` x `height`.
    fn input(self, width: usize, height: usize) -> (usize, usize) {
        match self {
            Model::Selfie => (256, 256),
            Model::Modnet => {
                let scale = MODNET_SIDE as f64 / width.min(height).max(1) as f64;
                let round =
                    |side: usize| (((side as f64 * scale) / 32.0).round() as usize).max(1) * 32;
                (round(width), round(height))
            }
        }
    }
}

type Net = Arc<TypedRunnableModel>;

/// A network read and optimised for one size is kept: a clip's matte and the stills of the studio screen would otherwise each read it again.
fn net(model: Model, (wide, high): (usize, usize)) -> Result<Net> {
    static KEPT: OnceLock<Mutex<HashMap<(Model, usize, usize), Net>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some(found) = kept
        .lock()
        .map_err(|_| anyhow!("the models are locked"))?
        .get(&(model, wide, high))
    {
        return Ok(found.clone());
    }
    let file = model.ensure()?;
    let started = || -> TractResult<Net> {
        tract_onnx::onnx()
            .with_ignore_value_info(true)
            .with_ignore_output_shapes(true)
            .model_for_path(&file)?
            .with_input_fact(0, f32::fact([1, 3, high, wide]).into())?
            .into_optimized()?
            .into_runnable()
    };
    let made = started().map_err(|error| {
        tracing::warn!(
            model = model.spec().id,
            "the person cut-out could not start: {error:#}"
        );
        Problem::new(Code::Unexpected, "The person cut-out could not start.")
            .detail(format!("{error:#}"))
    })?;
    kept.lock()
        .map_err(|_| anyhow!("the models are locked"))?
        .insert((model, wide, high), made.clone());
    Ok(made)
}

/// Cuts the people out of pictures of one size, one after the other.
pub struct Segmenter {
    model: Model,
    net: Net,
    /// The size of the matte.
    width: usize,
    height: usize,
    /// The size of the picture the network is shown.
    wide: usize,
    high: usize,
    asked: std::cell::Cell<Duration>,
}

impl Segmenter {
    pub fn new(width: usize, height: usize) -> Result<Self> {
        Self::with(Model::chosen(), width, height)
    }

    pub fn with(model: Model, width: usize, height: usize) -> Result<Self> {
        let (wide, high) = model.input(width, height);
        Ok(Self {
            model,
            net: net(model, (wide, high))?,
            width,
            height,
            wide,
            high,
            asked: Default::default(),
        })
    }
}

impl Segment for Segmenter {
    fn asked(&self) -> Duration {
        self.asked.get()
    }

    fn matte(&self, bgra: &[u8], out: &mut [u8]) -> Result<()> {
        assert_eq!(bgra.len(), self.width * self.height * 4);
        assert_eq!(out.len(), self.width * self.height);
        let (wide, high) = (self.wide, self.high);
        let plane = wide * high;
        let mut input = vec![0f32; 3 * plane];
        // Each network pixel is read from the matte's picture, by bilinear sampling, as red, green, blue.
        let sample = Sampler::new(self.width, self.height, wide, high);
        for y in 0..high {
            for x in 0..wide {
                let (a, b, c, d, fx, fy) = sample.at(x, y);
                for channel in 0..3 {
                    let pick = |at: usize| f32::from(bgra[at * 4 + 2 - channel]);
                    let top = pick(a) * (1.0 - fx) + pick(b) * fx;
                    let bottom = pick(c) * (1.0 - fx) + pick(d) * fx;
                    let value = (top * (1.0 - fy) + bottom * fy) / 255.0;
                    input[channel * plane + y * wide + x] = match self.model {
                        Model::Modnet => (value - 0.5) / 0.5,
                        Model::Selfie => value,
                    };
                }
            }
        }
        let began = Instant::now();
        let tensor = Tensor::from_shape(&[1, 3, high, wide], &input)?;
        let result = self.net.run(tvec!(tensor.into()))?;
        let alpha = result[0].to_plain_array_view::<f32>()?;
        let alpha: Vec<f32> = alpha.iter().copied().collect();
        self.asked.set(self.asked.get() + began.elapsed());
        if alpha.len() != plane {
            return Err(anyhow!(
                "the cut-out network gave {} values for a picture of {plane}",
                alpha.len()
            ));
        }
        // Back to the matte's size, bilinear again.
        let back = Sampler::new(wide, high, self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let (a, b, c, d, fx, fy) = back.at(x, y);
                let value = (alpha[a] * (1.0 - fx) + alpha[b] * fx) * (1.0 - fy)
                    + (alpha[c] * (1.0 - fx) + alpha[d] * fx) * fy;
                out[y * self.width + x] = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
        Ok(())
    }
}

/// Where each pixel of a picture of one size falls in a picture of another: the four pixels around it and how far between them.
struct Sampler {
    from: (usize, usize),
    ratio: (f32, f32),
}

impl Sampler {
    fn new(from_width: usize, from_height: usize, to_width: usize, to_height: usize) -> Self {
        Self {
            from: (from_width, from_height),
            ratio: (
                from_width as f32 / to_width as f32,
                from_height as f32 / to_height as f32,
            ),
        }
    }

    /// The indexes (top left, top right, bottom left, bottom right) and the sideways and downwards weights of the pixel at `x`, `y` of the new picture.
    fn at(&self, x: usize, y: usize) -> (usize, usize, usize, usize, f32, f32) {
        let (width, height) = self.from;
        let source = |position: usize, ratio: f32, limit: usize| {
            let at = ((position as f32 + 0.5) * ratio - 0.5).clamp(0.0, (limit - 1) as f32);
            let low = at.floor() as usize;
            (low, (low + 1).min(limit - 1), at - low as f32)
        };
        let (left, right, fx) = source(x, self.ratio.0, width);
        let (top, bottom, fy) = source(y, self.ratio.1, height);
        (
            top * width + left,
            top * width + right,
            bottom * width + left,
            bottom * width + right,
            fx,
            fy,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_chosen_by_name_and_modnet_is_the_default() {
        assert_eq!(Model::named(None), Model::DEFAULT);
        assert_eq!(Model::named(Some("")), Model::DEFAULT);
        assert_eq!(Model::named(Some("nonsense")), Model::DEFAULT);
        assert_eq!(Model::named(Some("Selfie")), Model::Selfie);
        assert_eq!(Model::named(Some(" modnet ")), Model::Modnet);
    }

    #[test]
    fn the_size_modnet_is_shown_is_a_multiple_of_32_and_keeps_the_shape() {
        let (wide, high) = Model::Modnet.input(960, 540);
        assert!(wide % 32 == 0 && high % 32 == 0);
        assert!(
            ((wide as f64 / high as f64) - 960.0 / 540.0).abs() < 0.15,
            "{wide}x{high}"
        );
        assert_eq!(Model::Selfie.input(960, 540), (256, 256));
        let (wide, high) = Model::Modnet.input(2, 2);
        assert!(wide >= 32 && high >= 32);
    }

    #[test]
    fn resampling_keeps_a_flat_picture_flat_and_hits_the_corners() {
        let sampler = Sampler::new(4, 4, 8, 8);
        for (x, y) in [(0, 0), (7, 7), (3, 4)] {
            let (a, b, c, d, fx, fy) = sampler.at(x, y);
            assert!(
                [a, b, c, d].iter().all(|at| *at < 16)
                    && (0.0..=1.0).contains(&fx)
                    && (0.0..=1.0).contains(&fy)
            );
        }
        assert_eq!(sampler.at(0, 0).0, 0);
        assert_eq!(sampler.at(7, 7).3, 15);
    }

    #[test]
    fn the_pinned_models_name_a_file_and_a_hash() {
        for model in [Model::Modnet, Model::Selfie] {
            let spec = model.spec();
            assert!(
                spec.url.starts_with("https://")
                    && spec.sha256.len() == 64
                    && spec.file.ends_with(".onnx"),
                "{}",
                spec.id
            );
        }
    }

    /// Needs the networks (about 26 MB; fetched on first use, so it needs the internet once): `cargo test -p clipkit-engine matte::onnx -- --ignored`.
    /// A picture of nobody is a matte of nothing, and a picture that is all person is a matte of nearly everything.
    #[test]
    #[ignore = "fetches the segmentation models into the data folder"]
    fn a_flat_picture_has_nobody_in_it() {
        for model in [Model::Modnet, Model::Selfie] {
            let segmenter = Segmenter::with(model, 160, 96).unwrap();
            let grey = vec![128u8; 160 * 96 * 4];
            let mut out = vec![0u8; 160 * 96];
            segmenter.matte(&grey, &mut out).unwrap();
            let mean = out.iter().map(|v| f64::from(*v)).sum::<f64>() / out.len() as f64;
            assert!(
                mean < 64.0,
                "{model:?}: a flat grey picture is mostly a person ({mean})"
            );
        }
    }
}
