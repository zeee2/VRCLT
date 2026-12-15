"""Optional helper: capture real VRChat window screenshots (and optional draft YOLO boxes)."""

from __future__ import annotations

import argparse
import ctypes
from ctypes import wintypes
import time
from datetime import datetime
from pathlib import Path

import cv2
import numpy as np

TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_REAL_DIR = TOOLS_DIR / "dataset_real" / datetime.now().strftime("session_%Y%m%d_%H%M%S")

user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32
kernel32 = ctypes.windll.kernel32

PW_CLIENTONLY = 0x00000001
PW_RENDERFULLCONTENT = 0x00000002
SRCCOPY = 0x00CC0020


def find_vrchat_hwnd(target_exe: str = "VRChat.exe") -> int | None:
    matched: list[int] = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def enum_cb(hwnd: int, _lparam: int) -> bool:
        if not user32.IsWindowVisible(hwnd) or user32.IsIconic(hwnd):
            return True
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        hproc = kernel32.OpenProcess(0x1000, False, pid.value)
        if not hproc:
            return True
        try:
            buf = ctypes.create_unicode_buffer(512)
            size = wintypes.DWORD(len(buf))
            if kernel32.QueryFullProcessImageNameW(hproc, 0, buf, ctypes.byref(size)):
                if Path(buf.value).name.lower() == target_exe.lower():
                    rect = wintypes.RECT()
                    if user32.GetClientRect(hwnd, ctypes.byref(rect)):
                        if (rect.right - rect.left) >= 320 and (rect.bottom - rect.top) >= 240:
                            matched.append(hwnd)
                            return False
        finally:
            kernel32.CloseHandle(hproc)
        return True

    user32.EnumWindows(enum_cb, 0)
    return matched[0] if matched else None


def capture_hwnd(hwnd: int) -> np.ndarray | None:
    rect = wintypes.RECT()
    if not user32.GetClientRect(hwnd, ctypes.byref(rect)):
        return None
    w = rect.right - rect.left
    h = rect.bottom - rect.top
    if w < 160 or h < 120:
        return None

    screen_dc = user32.GetDC(0)
    mem_dc = gdi32.CreateCompatibleDC(screen_dc)
    bmp = gdi32.CreateCompatibleBitmap(screen_dc, w, h)
    old = gdi32.SelectObject(mem_dc, bmp)
    try:
        if not user32.PrintWindow(hwnd, mem_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT):
            pt = wintypes.POINT(0, 0)
            user32.ClientToScreen(hwnd, ctypes.byref(pt))
            gdi32.BitBlt(mem_dc, 0, 0, w, h, screen_dc, pt.x, pt.y, SRCCOPY)

        class BITMAPINFOHEADER(ctypes.Structure):
            _fields_ = [
                ("biSize", wintypes.DWORD),
                ("biWidth", wintypes.LONG),
                ("biHeight", wintypes.LONG),
                ("biPlanes", wintypes.WORD),
                ("biBitCount", wintypes.WORD),
                ("biCompression", wintypes.DWORD),
                ("biSizeImage", wintypes.DWORD),
                ("biXPelsPerMeter", wintypes.LONG),
                ("biYPelsPerMeter", wintypes.LONG),
                ("biClrUsed", wintypes.DWORD),
                ("biClrImportant", wintypes.DWORD),
            ]

        bmi = BITMAPINFOHEADER()
        bmi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
        bmi.biWidth = w
        bmi.biHeight = -h
        bmi.biPlanes = 1
        bmi.biBitCount = 32
        buf = (ctypes.c_ubyte * (w * h * 4))()
        gdi32.GetDIBits(mem_dc, bmp, 0, h, buf, ctypes.byref(bmi), 0)
        bgra = np.frombuffer(buf, dtype=np.uint8).reshape((h, w, 4))
        return bgra[:, :, :3].copy()
    finally:
        gdi32.SelectObject(mem_dc, old)
        gdi32.DeleteObject(bmp)
        gdi32.DeleteDC(mem_dc)
        user32.ReleaseDC(0, screen_dc)


def main() -> None:
    parser = argparse.ArgumentParser(description="Capture real VRChat window frames for annotation")
    parser.add_argument("--out", default=str(DEFAULT_REAL_DIR))
    parser.add_argument("--process", default="VRChat.exe")
    parser.add_argument("--count", type=int, default=30)
    parser.add_argument("--interval", type=float, default=2.0)
    parser.add_argument(
        "--draft-model",
        default="",
        help="Optional trained VRCLT ONNX model to emit editable draft YOLO labels",
    )
    parser.add_argument("--draft-conf", type=float, default=0.55)
    args = parser.parse_args()

    out_dir = Path(args.out)
    img_dir = out_dir / "images"
    lbl_dir = out_dir / "labels"
    img_dir.mkdir(parents=True, exist_ok=True)
    lbl_dir.mkdir(parents=True, exist_ok=True)

    sess = None
    in_name = ""
    if args.draft_model:
        import onnxruntime as ort
        from eval_onnx import NMS_IOU, decode_predictions, letterbox_bgr

        sess = ort.InferenceSession(args.draft_model, providers=["CPUExecutionProvider"])
        in_name = sess.get_inputs()[0].name

    saved = 0
    for i in range(args.count):
        hwnd = find_vrchat_hwnd(args.process)
        if not hwnd:
            print(f"[{i+1}/{args.count}] Waiting for {args.process}...")
            time.sleep(args.interval)
            continue
        frame = capture_hwnd(hwnd)
        if frame is None:
            time.sleep(args.interval)
            continue

        stem = f"real_{i:05d}"
        img_path = img_dir / f"{stem}.png"
        cv2.imwrite(str(img_path), frame)
        lbl_lines: list[str] = []
        if sess is not None:
            tensor, scale = letterbox_bgr(frame, 1280)
            out = sess.run(None, {in_name: tensor})[0]
            boxes, _ = decode_predictions(out, args.draft_conf, NMS_IOU)
            boxes = boxes / scale
            h, w = frame.shape[:2]
            for x0, y0, x1, y1 in boxes:
                cx = np.clip(((x0 + x1) * 0.5) / w, 0.0, 1.0)
                cy = np.clip(((y0 + y1) * 0.5) / h, 0.0, 1.0)
                bw = np.clip((x1 - x0) / w, 0.0, 1.0)
                bh = np.clip((y1 - y0) / h, 0.0, 1.0)
                lbl_lines.append(f"0 {cx:.6f} {cy:.6f} {bw:.6f} {bh:.6f}")
        (lbl_dir / f"{stem}.txt").write_text("\n".join(lbl_lines), encoding="utf-8")
        saved += 1
        print(f"Saved {img_path.name} ({len(lbl_lines)} draft boxes)")
        if i + 1 < args.count:
            time.sleep(args.interval)

    print(f"Done: {saved} frames captured into {out_dir}")


if __name__ == "__main__":
    main()
