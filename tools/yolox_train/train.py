"""Windows single-GPU runner for clean-room VRCLT YOLOX-Tiny training."""

from __future__ import annotations

import argparse
import os
import random
import sys
import types
import warnings
from pathlib import Path

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent.parent
YOLOX_SRC = REPO_ROOT / ".yolox-src"
WIN_CV2_DIR = TOOLS_DIR / "win_cv2"
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))
if str(YOLOX_SRC) not in sys.path:
    sys.path.insert(0, str(YOLOX_SRC))

# Ensure main process and DataLoader worker subprocesses support UTF-8 paths in cv2.imread.
prev_pp = os.environ.get("PYTHONPATH", "")
os.environ["PYTHONPATH"] = (
    f"{WIN_CV2_DIR}{os.pathsep}{prev_pp}" if prev_pp else str(WIN_CV2_DIR)
)
from io_compat import install_cv2_unicode_patch

install_cv2_unicode_patch()

# Skip JIT compilation of fast_cocoeval C++ extension on Windows; COCOeval uses pycocotools.
sys.modules.setdefault("yolox.layers", types.ModuleType("yolox.layers"))

import os
os.environ.setdefault("PYTORCH_CUDA_ALLOC_CONF", "expandable_segments:True,max_split_size_mb:64")

import torch
import torch.backends.cudnn as cudnn

# Ensure PyTorch 2.6+ can load local trusted YOLOX COCO checkpoints without editing .yolox-src.
_ORIG_TORCH_LOAD = torch.load


def _compat_torch_load(*args, **kwargs):
    kwargs.setdefault("weights_only", False)
    return _ORIG_TORCH_LOAD(*args, **kwargs)


torch.load = _compat_torch_load

from yolox.exp import check_exp_value, get_exp
from yolox.utils import configure_module, configure_omp


def main() -> None:
    parser = argparse.ArgumentParser(description="Train VRCLT YOLOX-Tiny chatbox detector")
    parser.add_argument(
        "-f",
        "--exp_file",
        default=str(TOOLS_DIR / "exp_vrclt_yolox_tiny.py"),
    )
    parser.add_argument(
        "-c",
        "--ckpt",
        default=str(TOOLS_DIR / "weights" / "yolox_tiny.pth"),
    )
    parser.add_argument("-b", "--batch-size", type=int, default=8)
    parser.add_argument("--fp16", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("-e", "--eval-only", action="store_true")
    parser.add_argument("opts", nargs=argparse.REMAINDER, default=None)
    args = parser.parse_args()

    if not torch.cuda.is_available():
        raise SystemExit("CUDA GPU is required for YOLOX-Tiny training.")

    free_bytes, total_bytes = torch.cuda.mem_get_info(0)
    free_mib = free_bytes // (1024 * 1024)
    total_mib = total_bytes // (1024 * 1024)
    print(
        f"GPU: {torch.cuda.get_device_name(0)} | Free VRAM: {free_mib} / {total_mib} MiB"
    )

    args.experiment_name = None
    args.devices = 1
    args.start_epoch = None
    args.occupy = False
    args.cache = None
    args.logger = "tensorboard"
    args.num_machines = 1
    args.machine_rank = 0
    args.dist_backend = "nccl"
    args.dist_url = None
    args.name = None

    configure_module()
    exp = get_exp(args.exp_file, None)
    if args.opts:
        exp.merge(args.opts)
    check_exp_value(exp)
    args.experiment_name = exp.exp_name

    if exp.seed is not None:
        random.seed(exp.seed)
        torch.manual_seed(exp.seed)
        cudnn.deterministic = True
        warnings.warn("seeded training enables cudnn.deterministic")

    configure_omp()
    cudnn.benchmark = False

    trainer = exp.get_trainer(args)
    trainer.train()


if __name__ == "__main__":
    main()
