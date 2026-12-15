"""Evaluate VRCLT YOLOX-Tiny ONNX (FP32 or INT8) on val & holdout_overlay with CPU ORT."""

from __future__ import annotations

import argparse
import json
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from time import perf_counter

import cv2
import numpy as np
import onnxruntime as ort
from io_compat import imread_unicode
from pycocotools.coco import COCO
from pycocotools.cocoeval import COCOeval

TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_DATASET = TOOLS_DIR / "dataset"
PAD_COLOR = 114
NMS_IOU = 0.50


def letterbox_bgr(frame: np.ndarray, imgsz: int | tuple[int, int]) -> tuple[np.ndarray, float]:
    h, w = frame.shape[:2]
    if isinstance(imgsz, int):
        scale = min(imgsz / w, imgsz / h)
        nw = max(1, int(w * scale))
        nh = max(1, int(h * scale))
        ch = -(-nh // 32) * 32
        cw = -(-nw // 32) * 32
    else:
        ch, cw = imgsz
        scale = min(cw / w, ch / h)
        nw = max(1, int(w * scale))
        nh = max(1, int(h * scale))
    canvas = np.full((ch, cw, 3), PAD_COLOR, dtype=np.uint8)
    canvas[:nh, :nw] = cv2.resize(frame, (nw, nh), interpolation=cv2.INTER_LINEAR)
    tensor = np.ascontiguousarray(canvas.transpose(2, 0, 1)[None], dtype=np.float32)
    return tensor, scale


def nms_boxes(boxes: np.ndarray, scores: np.ndarray, iou_thresh: float) -> list[int]:
    if len(boxes) == 0:
        return []
    order = np.argsort(scores)[::-1]
    area = (boxes[:, 2] - boxes[:, 0]) * (boxes[:, 3] - boxes[:, 1])
    keep: list[int] = []
    while len(order) > 0:
        cur = int(order[0])
        keep.append(cur)
        if len(order) == 1:
            break
        rest = order[1:]
        xx0 = np.maximum(boxes[cur, 0], boxes[rest, 0])
        yy0 = np.maximum(boxes[cur, 1], boxes[rest, 1])
        xx1 = np.minimum(boxes[cur, 2], boxes[rest, 2])
        yy1 = np.minimum(boxes[cur, 3], boxes[rest, 3])
        inter = np.maximum(0.0, xx1 - xx0) * np.maximum(0.0, yy1 - yy0)
        union = area[cur] + area[rest] - inter
        iou = inter / np.maximum(union, 1e-6)
        order = rest[iou <= iou_thresh]
    return keep


def decode_predictions(
    output: np.ndarray,
    conf_thresh: float,
    iou_thresh: float,
) -> tuple[np.ndarray, np.ndarray]:
    preds = output[0]
    scores = preds[:, 4] * preds[:, 5]
    mask = scores >= conf_thresh
    preds = preds[mask]
    scores = scores[mask]
    if len(preds) == 0:
        return np.zeros((0, 4), dtype=np.float32), np.zeros((0,), dtype=np.float32)
    cx, cy, bw, bh = preds[:, 0], preds[:, 1], preds[:, 2], preds[:, 3]
    boxes = np.stack([cx - bw * 0.5, cy - bh * 0.5, cx + bw * 0.5, cy + bh * 0.5], axis=1)
    keep = nms_boxes(boxes, scores, iou_thresh)
    return boxes[keep], scores[keep]


def load_truth(dataset_root: Path, img_path: Path) -> np.ndarray:
    rel = img_path.relative_to(dataset_root)
    parts = list(rel.parts)
    if "images" in parts:
        idx = parts.index("images")
        parts[idx] = "labels"
    label_path = (dataset_root / Path(*parts)).with_suffix(".txt")
    if not label_path.is_file():
        return np.zeros((0, 4), dtype=np.float32)
    img = imread_unicode(img_path)
    h, w = img.shape[:2]
    out = []
    for line in label_path.read_text(encoding="utf-8").splitlines():
        cols = line.strip().split()
        if len(cols) != 5:
            continue
        _, cx, cy, bw, bh = (float(c) for c in cols)
        x0 = (cx - bw * 0.5) * w
        y0 = (cy - bh * 0.5) * h
        x1 = (cx + bw * 0.5) * w
        y1 = (cy + bh * 0.5) * h
        out.append([x0, y0, x1, y1])
    return np.array(out, dtype=np.float32) if out else np.zeros((0, 4), dtype=np.float32)


def iou_matrix(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    if len(a) == 0 or len(b) == 0:
        return np.zeros((len(a), len(b)), dtype=np.float32)
    xx0 = np.maximum(a[:, None, 0], b[None, :, 0])
    yy0 = np.maximum(a[:, None, 1], b[None, :, 1])
    xx1 = np.minimum(a[:, None, 2], b[None, :, 2])
    yy1 = np.minimum(a[:, None, 3], b[None, :, 3])
    inter = np.maximum(0.0, xx1 - xx0) * np.maximum(0.0, yy1 - yy0)
    area_a = (a[:, 2] - a[:, 0]) * (a[:, 3] - a[:, 1])
    area_b = (b[:, 2] - b[:, 0]) * (b[:, 3] - b[:, 1])
    union = area_a[:, None] + area_b[None, :] - inter
    return inter / np.maximum(union, 1e-6)


def evaluate_split(
    sess: ort.InferenceSession,
    input_name: str,
    dataset_root: Path,
    split: str,
    imgsz: int | tuple[int, int],
    confs: list[float],
    coco_eval: bool,
) -> None:
    list_file = dataset_root / f"{split}.txt"
    entries = [
        line.strip()
        for line in list_file.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    paths = [dataset_root / (e[2:] if e.startswith("./") else e) for e in entries]
    if not paths:
        print(f"[{split}] Empty split.")
        return

    cached: list[tuple[int, Path, np.ndarray, np.ndarray, float]] = []
    latencies: list[float] = []
    min_conf = min(0.01, min(confs))

    for image_id, path in enumerate(paths, start=1):
        frame = imread_unicode(path)
        tensor, scale = letterbox_bgr(frame, imgsz)
        t0 = perf_counter()
        raw_out = sess.run(None, {input_name: tensor})[0]
        latencies.append((perf_counter() - t0) * 1000.0)
        truth = load_truth(dataset_root, path)
        cached.append((image_id, path, raw_out, truth, scale))

    print(
        f"\n=== Split: {split} ({len(paths)} images) | "
        f"CPU latency min {np.min(latencies):.1f} ms / median {np.median(latencies):.1f} ms / mean {np.mean(latencies):.1f} ms ==="
    )

    coco_dets: list[dict] = []
    for image_id, _, raw_out, _, scale in cached:
        boxes, scores = decode_predictions(raw_out, min_conf, NMS_IOU)
        boxes = boxes / scale
        for b, s in zip(boxes, scores):
            coco_dets.append(
                {
                    "image_id": image_id,
                    "category_id": 1,
                    "score": float(s),
                    "bbox": [
                        float(b[0]),
                        float(b[1]),
                        float(b[2] - b[0]),
                        float(b[3] - b[1]),
                    ],
                }
            )

    if coco_eval:
        ann_file = dataset_root / "annotations" / f"instances_{split}_chatbox.json"
        if ann_file.is_file() and coco_dets:
            with redirect_stdout(StringIO()):
                coco_gt = COCO(str(ann_file))
                coco_dt = coco_gt.loadRes(json.loads(json.dumps(coco_dets)))
                ev = COCOeval(coco_gt, coco_dt, "bbox")
                ev.evaluate()
                ev.accumulate()
                ev.summarize()
            print(
                f"COCO mAP : 50={ev.stats[1]:.4f}  50-95={ev.stats[0]:.4f}  "
                f"75={ev.stats[2]:.4f}"
            )
        elif not coco_dets:
            print("COCO mAP : no detections")

    print("conf  | recall          | small_recall    | extra_fp | mean_iou | min_iou")
    print("------+-----------------+-----------------+----------+----------+--------")
    for conf in confs:
        matched = missed = extra = 0
        small_matched = small_total = 0
        ious: list[float] = []
        for _, _, raw_out, truth, scale in cached:
            boxes, _ = decode_predictions(raw_out, conf, NMS_IOU)
            boxes = boxes / scale
            overlaps = iou_matrix(truth, boxes)
            used: set[int] = set()
            for r in range(len(truth)):
                tw = truth[r, 2] - truth[r, 0]
                th = truth[r, 3] - truth[r, 1]
                is_small = (tw < 90.0) or (th < 36.0)
                if is_small:
                    small_total += 1
                cands = [
                    (overlaps[r, c], c)
                    for c in range(len(boxes))
                    if c not in used and overlaps[r, c] >= 0.5
                ]
                if cands:
                    best_iou, col = max(cands)
                    used.add(col)
                    matched += 1
                    if is_small:
                        small_matched += 1
                    ious.append(float(best_iou))
                else:
                    missed += 1
            extra += len(boxes) - len(used)
        total = matched + missed
        pct = (100.0 * matched / total) if total else 100.0
        spct = (100.0 * small_matched / small_total) if small_total else 100.0
        small_col = f"{small_matched:3d}/{small_total:<3d} ({spct:5.1f}%)" if small_total else "      N/A      "
        mean_iou = f"{np.mean(ious):.3f}" if ious else "  -  "
        min_iou = f"{np.min(ious):.3f}" if ious else "  -  "
        print(
            f"{conf:0.2f}  | {matched:4d}/{total:<4d} ({pct:5.1f}%) | {small_col:<15} | {extra:8d} | {mean_iou:>8} | {min_iou:>7}"
        )


def main() -> None:
    parser = argparse.ArgumentParser(description="Evaluate VRCLT YOLOX-Tiny ONNX")
    parser.add_argument("--model", required=True)
    parser.add_argument("--dataset", default=str(DEFAULT_DATASET))
    parser.add_argument(
        "--splits",
        default="val,holdout_overlay",
        help="Comma-separated split names",
    )
    parser.add_argument("--imgsz", default="1280")
    parser.add_argument(
        "--confs",
        default="0.35,0.45,0.55,0.60,0.65,0.70,0.75,0.80",
    )
    parser.add_argument("--coco-eval", action="store_true")
    args = parser.parse_args()

    imgsz = (
        tuple(int(v.strip()) for v in args.imgsz.split(","))
        if "," in args.imgsz
        else int(args.imgsz)
    )
    confs = [float(v.strip()) for v in args.confs.split(",") if v.strip()]

    opts = ort.SessionOptions()
    opts.log_severity_level = 3
    sess = ort.InferenceSession(args.model, opts, providers=["CPUExecutionProvider"])
    input_name = sess.get_inputs()[0].name
    dataset_root = Path(args.dataset)

    size_mb = Path(args.model).stat().st_size / (1024 * 1024)
    print(f"Model: {args.model} ({size_mb:.2f} MB) | imgsz={imgsz}")
    for split in [s.strip() for s in args.splits.split(",") if s.strip()]:
        evaluate_split(sess, input_name, dataset_root, split, imgsz, confs, args.coco_eval)


if __name__ == "__main__":
    main()
