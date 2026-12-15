"""Export trained VRCLT YOLOX-Tiny checkpoint to dynamic-shape ONNX with embedded decode."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent.parent
YOLOX_SRC = REPO_ROOT / ".yolox-src"
if str(YOLOX_SRC) not in sys.path:
    sys.path.insert(0, str(YOLOX_SRC))

import numpy as np
import onnx
import onnxruntime as ort
import torch
from torch import nn
from yolox.exp import get_exp
from yolox.models.network_blocks import SiLU
from yolox.utils import replace_module


def parse_hw(spec: str) -> tuple[int, int]:
    parts = [int(v.strip()) for v in spec.split(",")]
    if len(parts) != 2:
        raise ValueError(f"Expected H,W, got {spec!r}")
    return parts[0], parts[1]


def validate_dynamic_shapes(onnx_path: Path) -> None:
    model = onnx.load(str(onnx_path))
    onnx.checker.check_model(model)
    sess = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])
    in_name = sess.get_inputs()[0].name
    for h, w in [(736, 1280), (1280, 1280), (960, 1280), (1280, 736)]:
        dummy = np.zeros((1, 3, h, w), dtype=np.float32)
        out = sess.run(None, {in_name: dummy})[0]
        if out.ndim != 3 or out.shape[2] != 6:
            raise AssertionError(f"Unexpected output shape {out.shape} for ({h}, {w})")
        print(f"  Verified dynamic shape ({h}, {w}) -> output {out.shape}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Export YOLOX-Tiny checkpoint to ONNX")
    parser.add_argument(
        "-f",
        "--exp_file",
        default=str(TOOLS_DIR / "exp_vrclt_yolox_tiny.py"),
    )
    parser.add_argument(
        "-c",
        "--ckpt",
        default=str(TOOLS_DIR / "runs" / "vrclt_chatbox_yolox_tiny" / "best_ckpt.pth"),
    )
    parser.add_argument(
        "-o",
        "--output",
        default=str(
            TOOLS_DIR / "runs" / "vrclt_chatbox_yolox_tiny" / "vrclt_chatbox_yolox_tiny_fp32.onnx"
        ),
    )
    parser.add_argument("--size", default="736,1280", help="Trace input H,W")
    parser.add_argument("--opset", type=int, default=17)
    parser.add_argument("--no-simplify", action="store_true")
    args = parser.parse_args()

    exp = get_exp(args.exp_file, None)
    model = exp.get_model()

    ckpt = torch.load(args.ckpt, map_location="cpu", weights_only=False)
    state = ckpt["model"] if isinstance(ckpt, dict) and "model" in ckpt else ckpt
    model.load_state_dict(state)
    model.eval()
    model = replace_module(model, nn.SiLU, SiLU)
    model.head.decode_in_inference = True

    th, tw = parse_hw(args.size)
    dummy = torch.randn(1, 3, th, tw)
    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    torch.onnx.export(
        model,
        dummy,
        str(out_path),
        input_names=["images"],
        output_names=["output"],
        opset_version=args.opset,
        dynamic_axes={"images": {2: "height", 3: "width"}},
        dynamo=False,
    )

    if not args.no_simplify:
        simplified = None
        try:
            import onnxslim

            simplified = onnxslim.slim(onnx.load(str(out_path)))
            print("Simplified ONNX with onnxslim.")
        except Exception:
            try:
                from onnxsim import simplify

                sim_model, ok = simplify(onnx.load(str(out_path)))
                if ok:
                    simplified = sim_model
                    print("Simplified ONNX with onnxsim.")
            except Exception:
                print("ONNX simplifier unavailable or skipped; keeping unsimplified graph.")
        if simplified is not None:
            onnx.save(simplified, str(out_path))

    print(f"Exported ONNX: {out_path}")
    validate_dynamic_shapes(out_path)


if __name__ == "__main__":
    main()
