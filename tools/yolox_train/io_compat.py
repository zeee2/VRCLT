"""Windows UTF-8 path helpers for OpenCV (`cv2.imread` / `cv2.imwrite`)."""

from __future__ import annotations

from pathlib import Path
import cv2
import numpy as np


def imread_unicode(path: str | Path, flags: int = cv2.IMREAD_COLOR) -> np.ndarray | None:
    p = Path(path)
    if not p.is_file():
        return None
    try:
        data = np.fromfile(str(p), dtype=np.uint8)
        if data.size == 0:
            return None
        return cv2.imdecode(data, flags)
    except OSError:
        return None


def imwrite_unicode(
    path: str | Path, img: np.ndarray, params: list[int] | None = None
) -> bool:
    p = Path(path)
    ext = p.suffix or ".png"
    ok, buf = cv2.imencode(ext, img, params or [])
    if not ok:
        return False
    buf.tofile(str(p))
    return True


def install_cv2_unicode_patch() -> None:
    if getattr(cv2.imread, "_vrclt_unicode_patched", False):
        return

    def _imread(filename: str, flags: int = cv2.IMREAD_COLOR):
        return imread_unicode(filename, flags)

    def _imwrite(filename: str, img: np.ndarray, params: list[int] | None = None):
        return imwrite_unicode(filename, img, params)

    _imread._vrclt_unicode_patched = True  # type: ignore[attr-defined]
    _imwrite._vrclt_unicode_patched = True  # type: ignore[attr-defined]
    cv2.imread = _imread  # type: ignore[assignment]
    cv2.imwrite = _imwrite  # type: ignore[assignment]
