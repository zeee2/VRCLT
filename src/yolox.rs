//! Clean-room local YOLOX-Nano chatbox bubble detector using `ort`.

use anyhow::{Context, Result, bail};
use image::{Rgb, RgbImage, imageops::FilterType};
use ort::{session::Session, value::TensorRef};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const DEFAULT_MODEL_NAME: &str = "vrclt_chatbox_yolox_nano.onnx";
pub const LEGACY_MODEL_NAME: &str = "vrclt_chatbox_yolox_tiny.onnx";
pub const BUNDLED_MODEL: &[u8] = include_bytes!("../assets/models/vrclt_chatbox_yolox_nano.onnx");
const INPUT_LONG_SIDE: f64 = 1024.0;
const SIZE_MULTIPLE: usize = 32;
const PAD_VALUE: f32 = 114.0;
const NMS_IOU: f32 = 0.50;
const CROP_PADDING: i64 = 4;
const SMALL_BUBBLE_MIN_H: u32 = 110;
const SMALL_BUBBLE_TARGET_H: f64 = 128.0;
const MAX_UPSCALE_FACTOR: f64 = 3.5;
const OCR_BORDER_PX: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedBox {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub score: f32,
}

pub fn local_model_dir(config_path: Option<&Path>) -> PathBuf {
    if let Some(dir) = config_path
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
    {
        return dir.join("models");
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local_app_data).join("vrclt").join("models")
    } else {
        PathBuf::from("models")
    }
}

pub fn default_model_path() -> PathBuf {
    local_model_dir(None).join(DEFAULT_MODEL_NAME)
}

pub fn ensure_local_model_file(config_path: Option<&Path>) -> Result<PathBuf> {
    let dir = local_model_dir(config_path);
    let target = dir.join(DEFAULT_MODEL_NAME);
    if target.is_file()
        && fs::metadata(&target).map(|m| m.len()).ok() == Some(BUNDLED_MODEL.len() as u64)
        && fs::read(&target).ok().as_deref() == Some(BUNDLED_MODEL)
    {
        return Ok(target);
    }
    fs::create_dir_all(&dir)?;
    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(&dir)
        && tmp.write_all(BUNDLED_MODEL).is_ok()
        && tmp.as_file().sync_all().is_ok()
        && tmp.persist(&target).is_ok()
    {
        return Ok(target);
    }
    fs::write(&target, BUNDLED_MODEL)?;
    Ok(target)
}

pub fn auto_select_model_path(config_path: Option<&Path>) -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside_models = dir.join("models").join(DEFAULT_MODEL_NAME);
        if beside_models.is_file() {
            return beside_models;
        }
        let beside_root = dir.join(DEFAULT_MODEL_NAME);
        if beside_root.is_file() {
            return beside_root;
        }
    }

    let local_target = local_model_dir(config_path).join(DEFAULT_MODEL_NAME);
    if local_target.is_file() {
        return local_target;
    }

    if let Ok(installed) = ensure_local_model_file(config_path) {
        return installed;
    }

    let mut fallbacks = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        fallbacks.push(dir.join("models").join(LEGACY_MODEL_NAME));
    }
    fallbacks.push(local_model_dir(config_path).join(LEGACY_MODEL_NAME));
    fallbacks.push(PathBuf::from("assets/models").join(DEFAULT_MODEL_NAME));
    fallbacks.push(PathBuf::from("models").join(DEFAULT_MODEL_NAME));

    fallbacks
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(default_model_path)
}

pub fn resolve_model_path_with_config(configured: &str, config_path: Option<&Path>) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let candidate = PathBuf::from(trimmed);
        if candidate.is_file() {
            return candidate;
        }
    }
    auto_select_model_path(config_path)
}

#[cfg(test)]
pub fn resolve_model_path(configured: &str) -> PathBuf {
    resolve_model_path_with_config(configured, None)
}

pub fn letterbox_bgr(img: &RgbImage) -> (Vec<f32>, [usize; 4], f64) {
    let w = img.width().max(1) as usize;
    let h = img.height().max(1) as usize;
    let scale = (INPUT_LONG_SIDE / w as f64).min(INPUT_LONG_SIDE / h as f64);
    let nw = ((w as f64 * scale) as usize).max(1);
    let nh = ((h as f64 * scale) as usize).max(1);
    let resized = image::imageops::resize(img, nw as u32, nh as u32, FilterType::Triangle);

    let cw = nw.div_ceil(SIZE_MULTIPLE) * SIZE_MULTIPLE;
    let ch = nh.div_ceil(SIZE_MULTIPLE) * SIZE_MULTIPLE;
    let plane = ch * cw;
    let mut tensor = vec![PAD_VALUE; 3 * plane];
    let raw = resized.as_raw();

    for y in 0..nh {
        let row_dst = y * cw;
        let row_src = y * nw * 3;
        for x in 0..nw {
            let s = row_src + x * 3;
            let d = row_dst + x;
            // Megvii YOLOX expects BGR [0..255] in NCHW layout.
            tensor[d] = f32::from(raw[s + 2]);
            tensor[plane + d] = f32::from(raw[s + 1]);
            tensor[2 * plane + d] = f32::from(raw[s]);
        }
    }

    (tensor, [1, 3, ch, cw], scale)
}

pub fn decode_and_nms(
    predictions: &[f32],
    img_w: u32,
    img_h: u32,
    scale: f64,
    confidence: f32,
    nms_iou: f32,
) -> Vec<DetectedBox> {
    if img_w == 0 || img_h == 0 || !scale.is_finite() || scale <= 0.0 {
        return Vec::new();
    }

    let mut boxes = Vec::new();
    let mut scores = Vec::new();
    for p in predictions.chunks_exact(6) {
        let score = p[4] * p[5];
        if !score.is_finite() || score < confidence {
            continue;
        }
        let half_w = p[2] * 0.5;
        let half_h = p[3] * 0.5;
        let cand = [p[0] - half_w, p[1] - half_h, p[0] + half_w, p[1] + half_h];
        if cand.iter().any(|v| !v.is_finite()) || cand[2] <= cand[0] || cand[3] <= cand[1] {
            continue;
        }
        boxes.push(cand);
        scores.push(score);
    }

    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));

    let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let mut keep = Vec::new();
    while !order.is_empty() {
        let cur = order[0];
        keep.push(cur);
        let c = boxes[cur];
        let area_c = area(&c);
        order.retain(|&idx| {
            if idx == cur {
                return false;
            }
            let b = boxes[idx];
            let iw = (c[2].min(b[2]) - c[0].max(b[0])).max(0.0);
            let ih = (c[3].min(b[3]) - c[1].max(b[1])).max(0.0);
            let overlap = iw * ih;
            let union = area_c + area(&b) - overlap;
            if union <= 1e-6 {
                true
            } else {
                (overlap / union) <= nms_iou
            }
        });
    }

    let to_frame = |v: f32| (f64::from(v) / scale).round_ties_even() as i64;
    let max_x = i64::from(img_w);
    let max_y = i64::from(img_h);
    let mut out = Vec::new();
    for idx in keep {
        let b = boxes[idx];
        let x0 = (to_frame(b[0]) - CROP_PADDING).clamp(0, max_x);
        let y0 = (to_frame(b[1]) - CROP_PADDING).clamp(0, max_y);
        let x1 = (to_frame(b[2]) + CROP_PADDING).clamp(0, max_x);
        let y1 = (to_frame(b[3]) + CROP_PADDING).clamp(0, max_y);
        if x1 - x0 < 4 || y1 - y0 < 4 {
            continue;
        }
        out.push(DetectedBox {
            x0: x0 as u32,
            y0: y0 as u32,
            x1: x1 as u32,
            y1: y1 as u32,
            score: scores[idx],
        });
    }

    // Sort detected chatboxes into top-to-bottom, left-to-right reading order.
    out.sort_by_key(|b| (b.y0 / 48, b.x0));
    out
}

pub fn crop_for_ocr(img: &RgbImage, b: DetectedBox) -> RgbImage {
    let cw = b.x1.saturating_sub(b.x0).max(1);
    let ch = b.y1.saturating_sub(b.y0).max(1);
    let cropped = image::imageops::crop_imm(img, b.x0, b.y0, cw, ch).to_image();

    let mut scaled = if ch < SMALL_BUBBLE_MIN_H {
        let factor = (SMALL_BUBBLE_TARGET_H / f64::from(ch)).min(MAX_UPSCALE_FACTOR);
        let nw = ((f64::from(cw) * factor).round() as u32).max(1);
        let nh = ((f64::from(ch) * factor).round() as u32).max(1);
        image::imageops::resize(&cropped, nw, nh, FilterType::CatmullRom)
    } else {
        cropped
    };

    // Gentle percentile stretch keeps anti-aliased bright text legible on translucent bubbles.
    let mut hist = [0u32; 256];
    let pixel_count = (scaled.width() as usize).saturating_mul(scaled.height() as usize);
    if pixel_count >= 16 {
        for px in scaled.pixels() {
            let [r, g, bl] = px.0;
            let luma = ((54u32 * u32::from(r) + 183u32 * u32::from(g) + 19u32 * u32::from(bl)) >> 8)
                as usize;
            hist[luma.min(255)] += 1;
        }
        let target_lo = (pixel_count / 10) as u32;
        let target_hi = ((pixel_count * 97) / 100) as u32;
        let mut acc = 0u32;
        let mut lo = 0u8;
        let mut hi = 255u8;
        let mut found_lo = false;
        for (val, &cnt) in hist.iter().enumerate() {
            acc += cnt;
            if !found_lo && acc >= target_lo {
                lo = val as u8;
                found_lo = true;
            }
            if acc >= target_hi {
                hi = val as u8;
                break;
            }
        }
        if hi.saturating_sub(lo) >= 28 {
            let gain = 240.0f32 / f32::from(hi - lo);
            let lo_f = f32::from(lo);
            for c in scaled.as_mut().iter_mut() {
                *c = ((f32::from(*c) - lo_f) * gain + 12.0).clamp(0.0, 255.0) as u8;
            }
        }
    }

    let out_w = scaled.width() + OCR_BORDER_PX * 2;
    let out_h = scaled.height() + OCR_BORDER_PX * 2;
    let mut canvas = RgbImage::from_pixel(out_w, out_h, Rgb([24, 26, 30]));
    image::imageops::replace(
        &mut canvas,
        &scaled,
        i64::from(OCR_BORDER_PX),
        i64::from(OCR_BORDER_PX),
    );
    canvas
}

pub struct ChatboxYoloxDetector {
    path: PathBuf,
    session: Session,
    input_name: String,
}

impl ChatboxYoloxDetector {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("YOLOX model file not found: {}", path.display());
        }
        let bytes = fs::read(path)
            .with_context(|| format!("Failed to read YOLOX ONNX model: {}", path.display()))?;
        let threads = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 4);
        let session = Session::builder()
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_intra_threads(threads)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .commit_from_memory(&bytes)
            .with_context(|| format!("Failed to load YOLOX ONNX model: {}", path.display()))?;
        let input_name = session
            .inputs()
            .first()
            .context("YOLOX ONNX model has no inputs.")?
            .name()
            .to_owned();
        Ok(Self {
            path: path.to_path_buf(),
            session,
            input_name,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn detect(&mut self, img: &RgbImage, confidence: f32) -> Result<Vec<DetectedBox>> {
        if img.width() == 0 || img.height() == 0 {
            return Ok(Vec::new());
        }
        let (tensor, shape, scale) = letterbox_bgr(img);
        let input =
            TensorRef::from_array_view((shape, &tensor[..])).map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = self
            .session
            .run(ort::inputs![self.input_name.as_str() => input])
            .context("YOLOX inference failed.")?;
        let (_, predictions) = out[0]
            .try_extract_tensor::<f32>()
            .context("Unexpected YOLOX output tensor type.")?;
        Ok(decode_and_nms(
            predictions,
            img.width(),
            img.height(),
            scale,
            confidence,
            NMS_IOU,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_bgr_shapes_and_bgr_channel_order() {
        let mut img = RgbImage::from_pixel(1920, 1000, Rgb([10, 20, 30]));
        for y in 0..8 {
            for x in 0..8 {
                img.put_pixel(x, y, Rgb([210, 120, 45]));
            }
        }

        let (tensor, shape, scale) = letterbox_bgr(&img);
        assert!((scale - (1024.0 / 1920.0)).abs() < 1e-6);
        assert_eq!(shape, [1, 3, 544, 1024]);
        assert_eq!(tensor.len(), 3 * 544 * 1024);

        let plane = 544 * 1024;
        // Top-left pixel preserves BGR ordering.
        assert!((tensor[0] - 45.0).abs() < 4.0);
        assert!((tensor[plane] - 120.0).abs() < 4.0);
        assert!((tensor[2 * plane] - 210.0).abs() < 4.0);

        // Bottom padded rows beyond 533 are 114.0 across all channels.
        let pad_idx = 540 * 1024 + 100;
        assert_eq!(tensor[pad_idx], PAD_VALUE);
        assert_eq!(tensor[plane + pad_idx], PAD_VALUE);
        assert_eq!(tensor[2 * plane + pad_idx], PAD_VALUE);
    }

    #[test]
    fn decode_and_nms_filters_suppresses_and_unscales() {
        let scale = 1280.0 / 1920.0;
        let preds = vec![
            // High-confidence bubble centered at (640, 360) with size 200x80 -> frame ~(960, 540, 300x120)
            640.0, 360.0, 200.0, 80.0, 0.9, 0.9,
            // Overlapping duplicate should be suppressed by NMS
            645.0, 362.0, 198.0, 78.0, 0.8, 0.85, // Second distinct bubble higher up
            320.0, 180.0, 120.0, 40.0, 0.8, 0.9, // Below confidence threshold
            100.0, 100.0, 80.0, 40.0, 0.4, 0.5,
        ];

        let boxes = decode_and_nms(&preds, 1920, 1080, scale, 0.65, 0.65);
        assert_eq!(boxes.len(), 2);
        // Sorted in reading order: upper-left bubble first.
        assert_eq!(boxes[0].x0, 386);
        assert_eq!(boxes[0].y0, 236);
        assert_eq!(boxes[0].x1, 574);
        assert_eq!(boxes[0].y1, 304);

        assert_eq!(boxes[1].x0, 806);
        assert_eq!(boxes[1].y0, 476);
        assert_eq!(boxes[1].x1, 1114);
        assert_eq!(boxes[1].y1, 604);
    }

    #[test]
    fn crop_for_ocr_upscales_small_bubbles_with_padding() {
        let mut img = RgbImage::from_pixel(640, 480, Rgb([40, 42, 46]));
        for y in 110..126 {
            for x in 120..200 {
                img.put_pixel(x, y, Rgb([210, 212, 215]));
            }
        }
        let b = DetectedBox {
            x0: 100,
            y0: 100,
            x1: 220,
            y1: 140,
            score: 0.9,
        };
        let crop = crop_for_ocr(&img, b);
        assert!(crop.height() >= 128 + OCR_BORDER_PX * 2);
        assert_eq!(*crop.get_pixel(0, 0), Rgb([24, 26, 30]));
    }

    #[test]
    fn loads_installed_model_when_present_and_runs_inference() {
        let path = default_model_path();
        if !path.is_file() {
            return;
        }
        let mut detector = ChatboxYoloxDetector::load(&path).expect("load installed YOLOX ONNX");
        let img = RgbImage::from_pixel(1280, 720, Rgb([20, 24, 30]));
        let boxes = detector.detect(&img, 0.5).expect("run inference");
        assert!(boxes.is_empty());
    }

    #[test]
    fn resolve_model_path_prefers_existing_configured_path_and_auto_selects() {
        let dir = tempfile::tempdir().unwrap();
        let custom = dir.path().join("custom_chatbox.onnx");
        fs::write(&custom, b"dummy").unwrap();
        let custom_str = format!("  {}  ", custom.display());
        assert_eq!(resolve_model_path(&custom_str), custom);

        let cfg_path = dir.path().join("config.yaml");
        let missing = dir.path().join("does_not_exist.onnx");
        let auto =
            resolve_model_path_with_config(missing.to_string_lossy().as_ref(), Some(&cfg_path));
        assert!(auto.is_file());
        assert_eq!(
            auto.file_name().and_then(|s| s.to_str()),
            Some(DEFAULT_MODEL_NAME)
        );
    }

    #[test]
    fn ensure_local_model_and_load_from_unicode_path() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("한글경로").join("config.yaml");
        let model_path = auto_select_model_path(Some(&cfg_path));
        assert!(model_path.is_file());
        assert_eq!(
            fs::metadata(&model_path).unwrap().len(),
            BUNDLED_MODEL.len() as u64
        );
        let mut detector =
            ChatboxYoloxDetector::load(&model_path).expect("load YOLOX from Unicode path");
        let img = RgbImage::from_pixel(1280, 720, Rgb([20, 24, 30]));
        let boxes = detector.detect(&img, 0.75).expect("detect");
        assert!(boxes.is_empty());
    }
}
