"""Auto-loaded when tools/yolox_train/win_cv2 is on PYTHONPATH so DataLoader workers support UTF-8 paths."""

from pathlib import Path
import sys

_TOOLS_DIR = str(Path(__file__).resolve().parent.parent)
if _TOOLS_DIR not in sys.path:
    sys.path.insert(0, _TOOLS_DIR)

try:
    import io_compat

    io_compat.install_cv2_unicode_patch()
except Exception:
    pass
