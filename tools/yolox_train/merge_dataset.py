"""Merge synthetic dataset + any verified real sessions into unified YOLOX COCO JSONs."""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from io_compat import imread_unicode

TOOLS_DIR = Path(__file__).resolve().parent


def read_yolo_labels(label_path: Path, img_w: int, img_h: int) -> list[tuple[float, float, float, float]]:
    if not label_path.is_file():
        return []
    boxes = []
    for line in label_path.read_text(encoding="utf-8").splitlines():
        cols = line.strip().split()
        if len(cols) != 5:
            continue
        _, cx, cy, bw, bh = (float(c) for c in cols)
        x = max(0.0, (cx - bw * 0.5) * img_w)
        y = max(0.0, (cy - bh * 0.5) * img_h)
        w = max(1.0, bw * img_w)
        h = max(1.0, bh * img_h)
        boxes.append((x, y, w, h))
    return boxes


def build_coco_from_entries(dataset_root: Path, rel_paths: list[str], out_json: Path) -> None:
    images = []
    annotations = []
    ann_id = 1
    for img_id, rel in enumerate(rel_paths, start=1):
        img_path = dataset_root / rel
        img = imread_unicode(img_path)
        if img is None:
            continue
        h, w = img.shape[:2]
        images.append(
            {
                "id": img_id,
                "file_name": rel.replace("\\", "/"),
                "width": w,
                "height": h,
            }
        )
        parts = list(Path(rel).parts)
        if "images" in parts:
            parts[parts.index("images")] = "labels"
        lbl_path = (dataset_root / Path(*parts)).with_suffix(".txt")
        for x, y, bw, bh in read_yolo_labels(lbl_path, w, h):
            annotations.append(
                {
                    "id": ann_id,
                    "image_id": img_id,
                    "category_id": 1,
                    "bbox": [round(x, 2), round(y, 2), round(bw, 2), round(bh, 2)],
                    "area": round(bw * bh, 2),
                    "iscrowd": 0,
                }
            )
            ann_id += 1

    payload = {
        "images": images,
        "annotations": annotations,
        "categories": [{"id": 1, "name": "chatbox"}],
    }
    out_json.parent.mkdir(parents=True, exist_ok=True)
    out_json.write_text(json.dumps(payload), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description="Merge synthetic and verified real sessions")
    parser.add_argument("--dataset", default=str(TOOLS_DIR / "dataset"))
    parser.add_argument("--real-dir", default=str(TOOLS_DIR / "dataset_real"))
    parser.add_argument("--real-val-ratio", type=float, default=0.2)
    args = parser.parse_args()

    dataset_root = Path(args.dataset)
    real_root = Path(args.real_dir)

    train_entries = [
        line.strip().lstrip("./")
        for line in (dataset_root / "train.txt").read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.strip().startswith("./real_")
    ]
    val_entries = [
        line.strip().lstrip("./")
        for line in (dataset_root / "val.txt").read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.strip().startswith("./real_")
    ]

    if real_root.is_dir():
        for session_dir in sorted(real_root.iterdir()):
            img_dir = session_dir / "images"
            if not img_dir.is_dir():
                continue
            imgs = sorted(img_dir.glob("*.png"))
            val_cut = int(len(imgs) * (1.0 - args.real_val_ratio))
            for idx, p in enumerate(imgs):
                rel = p.relative_to(dataset_root.parent).as_posix()
                # Store relative to dataset_root if inside it; otherwise symlink/copy ref not needed if under dataset
                try:
                    rel_ds = p.relative_to(dataset_root).as_posix()
                except ValueError:
                    dst_img = dataset_root / "real_sessions" / session_dir.name / "images" / p.name
                    dst_lbl = dataset_root / "real_sessions" / session_dir.name / "labels" / f"{p.stem}.txt"
                    dst_img.parent.mkdir(parents=True, exist_ok=True)
                    dst_lbl.parent.mkdir(parents=True, exist_ok=True)
                    dst_img.write_bytes(p.read_bytes())
                    src_lbl = session_dir / "labels" / f"{p.stem}.txt"
                    dst_lbl.write_text(
                        src_lbl.read_text(encoding="utf-8") if src_lbl.is_file() else "",
                        encoding="utf-8",
                    )
                    rel_ds = dst_img.relative_to(dataset_root).as_posix()
                if idx < val_cut:
                    train_entries.append(rel_ds)
                else:
                    val_entries.append(rel_ds)

    (dataset_root / "train.txt").write_text(
        "\n".join(f"./{e}" for e in train_entries) + "\n", encoding="utf-8"
    )
    (dataset_root / "val.txt").write_text(
        "\n".join(f"./{e}" for e in val_entries) + "\n", encoding="utf-8"
    )

    ann_dir = dataset_root / "annotations"
    build_coco_from_entries(dataset_root, train_entries, ann_dir / "instances_train_chatbox.json")
    build_coco_from_entries(dataset_root, val_entries, ann_dir / "instances_val_chatbox.json")
    print(f"Merged dataset: train={len(train_entries)} images, val={len(val_entries)} images")


if __name__ == "__main__":
    main()
