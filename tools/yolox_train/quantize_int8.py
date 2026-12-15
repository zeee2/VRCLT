"""Static QDQ INT8 quantization for VRCLT YOLOX-Tiny while keeping decode/head nodes FP32."""

from __future__ import annotations

import argparse
from pathlib import Path
import shutil
import tempfile

import cv2
import numpy as np
import onnx
import onnxruntime as ort
from io_compat import imread_unicode
from onnxruntime.quantization import (
    CalibrationDataReader,
    QuantFormat,
    QuantType,
    quantize_static,
)
from onnxruntime.quantization.shape_inference import quant_pre_process

TOOLS_DIR = Path(__file__).resolve().parent
PAD_COLOR = 114


def preprocess_bgr(path: Path, size_h: int, size_w: int) -> np.ndarray:
    frame = imread_unicode(path)
    if frame is None:
        raise FileNotFoundError(f"Could not read calibration image: {path}")
    h, w = frame.shape[:2]
    scale = min(size_w / w, size_h / h)
    nw = max(1, int(w * scale))
    nh = max(1, int(h * scale))
    canvas = np.full((size_h, size_w, 3), PAD_COLOR, dtype=np.uint8)
    canvas[:nh, :nw] = cv2.resize(frame, (nw, nh), interpolation=cv2.INTER_LINEAR)
    return np.ascontiguousarray(canvas.transpose(2, 0, 1)[None], dtype=np.float32)


class CalibrationReader(CalibrationDataReader):
    def __init__(self, paths: list[Path], input_name: str, size_h: int, size_w: int) -> None:
        self._paths = paths
        self._input_name = input_name
        self._size_h = size_h
        self._size_w = size_w
        self._idx = 0

    def get_next(self):
        if self._idx >= len(self._paths):
            return None
        path = self._paths[self._idx]
        self._idx += 1
        return {self._input_name: preprocess_bgr(path, self._size_h, self._size_w)}


def head_nodes_to_keep_fp32(model_path: Path) -> list[str]:
    excluded: list[str] = []
    model = onnx.load(str(model_path))
    for node in model.graph.node:
        name = node.name or ""
        if "/head/" not in name:
            continue
        tail = name.split("/head/", 1)[1]
        if "/" not in tail or "_preds." in tail or "Sigmoid" in name or "Exp" in name:
            excluded.append(name)
    return excluded


def main() -> None:
    parser = argparse.ArgumentParser(description="Quantize VRCLT YOLOX-Tiny ONNX to INT8")
    parser.add_argument("-i", "--input", required=True)
    parser.add_argument("-o", "--output", required=True)
    parser.add_argument("--dataset", default=str(TOOLS_DIR / "dataset"))
    parser.add_argument("--split", default="train")
    parser.add_argument("--size", default="736,1280")
    parser.add_argument("--max-calib", type=int, default=200)
    args = parser.parse_args()

    size_h, size_w = (int(v.strip()) for v in args.size.split(","))
    dataset_root = Path(args.dataset)
    list_file = dataset_root / f"{args.split}.txt"
    entries = [
        line.strip()
        for line in list_file.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    if not entries:
        raise SystemExit(f"No images found in {list_file}")

    step = max(1, len(entries) // max(1, args.max_calib))
    calib_paths = [
        dataset_root / (e[2:] if e.startswith("./") else e)
        for e in entries[::step][: args.max_calib]
    ]

    in_path = Path(args.input)
    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    # Run ORT C++ shape-inference & quantization inside an ASCII temp dir (Windows ANSI path guard).
    with tempfile.TemporaryDirectory(prefix="vrclt_q_") as tmpdir:
        tmp = Path(tmpdir)
        tmp_in = tmp / "model_fp32.onnx"
        prepared = tmp / "model_prepared.onnx"
        tmp_out = tmp / "model_int8.onnx"
        shutil.copy2(in_path, tmp_in)

        quant_pre_process(str(tmp_in), str(prepared), skip_symbolic_shape=True)
        excluded = head_nodes_to_keep_fp32(prepared)
        if not excluded:
            raise RuntimeError(
                "No /head/ nodes found to keep FP32; refusing unsafe full-graph INT8."
            )
        sess = ort.InferenceSession(str(prepared), providers=["CPUExecutionProvider"])
        input_name = sess.get_inputs()[0].name

        quantize_static(
            str(prepared),
            str(tmp_out),
            CalibrationReader(calib_paths, input_name, size_h, size_w),
            quant_format=QuantFormat.QDQ,
            per_channel=True,
            nodes_to_exclude=excluded,
            activation_type=QuantType.QUInt8,
            weight_type=QuantType.QInt8,
        )
        out_path.write_bytes(tmp_out.read_bytes())

    q_sess = ort.InferenceSession(str(out_path), providers=["CPUExecutionProvider"])
    q_in = q_sess.get_inputs()[0].name
    for th, tw in [(576, 1024), (736, 1280), (1280, 1280)]:
        q_out = q_sess.run(None, {q_in: np.zeros((1, 3, th, tw), dtype=np.float32)})[0]
        if q_out.ndim != 3 or q_out.shape[2] != 6:
            raise AssertionError(f"INT8 dynamic shape ({th},{tw}) produced invalid output {q_out.shape}")

    size_mb = out_path.stat().st_size / (1024 * 1024)
    print(
        f"Quantized INT8 ONNX -> {out_path} ({size_mb:.2f} MB, "
        f"{len(calib_paths)} calibration images, {len(excluded)} head nodes kept FP32, shapes OK)"
    )


if __name__ == "__main__":
    main()
