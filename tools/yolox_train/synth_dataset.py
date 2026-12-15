"""Clean-room photorealistic VRChat chatbox dataset synthesizer (v2).

Reads real VRChat screenshots from `--bg-dir` (split strictly by capture month to prevent
background leakage across train/val/holdout), composites realistic 2026 VRChat chatbox speech
bubbles plus hard negatives (trust-rank nameplates + group tags, VRCLT subtitle overlays & review
panels, VRChat Quick Menu grids, world signage, HUD counters), and writes YOLO `.txt`, COCO
JSON annotations, and `val_ocr_gt.json` for end-to-end OCR benchmarking.
"""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import random
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

from io_compat import imread_unicode, imwrite_unicode

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent.parent
DEFAULT_BG_DIR = Path.home() / "OneDrive" / "사진" / "VRChat"
DEFAULT_OUT_DIR = TOOLS_DIR / "dataset"

TRAIN_MONTHS = {"2025-12", "2026-03", "2026-04", "2026-05", "2026-06", "2026-08"}
VAL_MONTHS = {"2026-10", "2026-11"}
HOLDOUT_MONTHS = {"2026-12"}

VIEWPORTS = [
    # 55% Desktop 16:9
    (1920, 1080),
    (1920, 1080),
    (1920, 1080),
    (1600, 900),
    (1280, 720),
    (1280, 720),
    # 20% Desktop Windowed
    (1936, 1048),
    (1440, 900),
    # 25% VR eye / square
    (1280, 1280),
    (1152, 1280),
    (1080, 1080),
]

SHORT_PILLS: list[tuple[str, str]] = [
    ("Hi", "en"),
    ("草", "ja"),
    ("ㅋㅋ", "ko"),
    ("...", "en"),
    ("w", "ja"),
    ("!", "en"),
    ("おやすみ", "ja"),
    ("おはよう", "ja"),
    ("にゃー", "ja"),
    ("gg", "en"),
    ("brb", "en"),
    ("ねむい", "ja"),
    ("좋아", "ko"),
    ("ㅇㅇ", "ko"),
    ("thx!", "en"),
    ("111", "en"),
    ("ok", "en"),
    ("안녕!", "ko"),
    ("バイバイ", "ja"),
]

MEDIUM_LINES: list[tuple[str, str]] = [
    ("V睡してた…今起きたところ！", "ja"),
    ("無言勢です、よろしくお願いします！", "ja"),
    ("これからインスタンス移動するね～", "ja"),
    ("このワールドすごく綺麗だね、写真撮ろう！", "ja"),
    ("聞こえてますか？マイクちょっと遠いかも", "ja"),
    ("鏡の前でまったりお話しよう", "ja"),
    ("今日めちゃくちゃ重いね、アバター切り替えよう", "ja"),
    ("お砂糖おめでとー！！てぇてぇ…", "ja"),
    ("すみません、少し離席します (AFK)", "ja"),
    ("오늘 월드 분위기 너무 좋다~ 사진 찍을래?", "ko"),
    ("무언 유저예요! 채팅으로 대화해요 :)", "ko"),
    ("잠깐 마이크 끄고 챗박스로 말할게요", "ko"),
    ("방금 팅겼다가 다시 들어왔어요ㅋㅋ", "ko"),
    ("이 쉐이더 진짜 예쁘다… 무슨 월드예요?", "ko"),
    ("다들 오늘 V수면 하시나요? 저는 곧 잘 듯", "ko"),
    ("Hey! Sorry my mic is muted right now, can you hear me?", "en"),
    ("Welcome in! Feel free to grab a mirror spot over there.", "en"),
    ("brb getting water, don't crash the instance lol", "en"),
    ("Wait your avatar shaders look super clean in this lighting!", "en"),
    ("Does anyone have a portal to a chill Japan Shrine world?", "en"),
    ("我先挂机五分钟，马上回来～", "zh"),
    ("这里好卡啊，大家记得屏蔽粒子特效", "zh"),
    ("欢迎新朋友！我们等下一起去拍大合照", "zh"),
]

BILINGUAL_LINES: list[tuple[str, str]] = [
    ("おやすみなさい！\n잘 자요!", "ja"),
    ("今ちょっと離席してます\nAFK for 5 mins", "ja"),
    ("マイクが調子悪いです\nSorry mic is muted", "ja"),
    ("잠깐 자리 비울게요~\nbrb in 3 minutes!", "ko"),
    ("반가워요!\nNice to meet you!", "ko"),
    ("ありがとう！\nThank you!", "ja"),
]

LONG_PARAGRAPHS: list[tuple[str, str]] = [
    ("今日ちょっと喉の調子が悪いから無言勢でいくね。\n聞こえてはいるからいつでも話しかけて！\nあとでゲームワールドも行こう～", "ja"),
    ("さっきのワールド重すぎたね…\nQuest対応アバターに着替えてきたから\nもう大丈夫だと思う！みんな見えてる？", "ja"),
    ("음성이 지금 살짝 끊기는 것 같아서\n챗박스로 먼저 설명해 드릴게요.\n오른쪽 포탈 타시면 다음 방으로 바로 넘어가요!", "ko"),
    ("Sorry I can't use my mic at this hour since my roommate is asleep.\nI can still hear everyone clearly!\nLet's chill here before hopping worlds.", "en"),
    ("今夜はもう遅いからこの曲が終わったら落ちるね。\nまた明日同じくらいの時間にインする予定だから\nお時間合えばまた遊んでください！おやすみ～", "ja"),
]

ULTRA_WIDE_LINES: list[tuple[str, str]] = [
    ("すみません、今オーディオ設定をいじっていて少しだけ音が途切れるかもしれません！もし聞こえにくかったら遠慮なく教えてください～", "ja"),
    ("지금 마이크 입력 장치랑 VB-Cable 설정을 바꾸고 있어서 혹시 제 목소리 작게 들리거나 에코 울리면 바로 말씀해 주세요!!", "ko"),
    ("Hey everyone! Just testing out my new face tracking setup with this avatar, let me know if expressions look natural", "en"),
]

NAMEPLATE_NAMES = [
    "ユキ / Yuki_vrc",
    "はるか (無言勢)",
    "Minji_KR",
    "Sora[AFK]",
    "kuro_99",
    "あかり✿",
    "Alex_Quest",
    "연우_yeon",
    "MochiCat",
    "Renji",
    "しずく",
    "NekoChan_JP",
]

GROUP_BANNERS = ["JP Chill Club", "KR Night", "VRC Photography", "Quest Friendly", "深夜まったり"]

OVERLAY_LINES = [
    ("[Chatbox]", "무언 유저예요! 반가워요"),
    ("화자 1", "오늘 이 월드 진짜 예쁘네요"),
    ("[Chatbox] Yuki", "잘 자요~ 내일 봐요!"),
    ("화자 2", "잠시 자리 비울게요!"),
    ("[Chatbox]", "Can everyone see my chatbox clearly?"),
]

RANK_COLORS = [
    (180, 180, 185),  # Visitor
    (70, 150, 255),   # New User
    (72, 205, 110),   # User
    (255, 142, 62),   # Known
    (178, 108, 255),  # Trusted
    (235, 205, 70),   # Friend
]


def load_font_pool() -> list[Path]:
    candidates = [
        REPO_ROOT / "assets" / "fonts" / "NotoSansCJKkr-Regular.otf",
        REPO_ROOT / "assets" / "fonts" / "NotoSansCJKkr-Bold.otf",
        REPO_ROOT / "assets" / "fonts" / "PretendardJP-Regular.otf",
        REPO_ROOT / "assets" / "fonts" / "PretendardJP-Bold.otf",
        Path("C:/Windows/Fonts/NotoSansJP-VF.ttf"),
        Path("C:/Windows/Fonts/malgun.ttf"),
        Path("C:/Windows/Fonts/segoeui.ttf"),
    ]
    pool = [p for p in candidates if p.is_file()]
    if not pool:
        raise RuntimeError("No TrueType/OpenType fonts found for dataset synthesis.")
    return pool


def get_font(
    cache: dict[tuple[str, int], ImageFont.FreeTypeFont], path: Path, size: int
) -> ImageFont.FreeTypeFont:
    key = (str(path), size)
    if key not in cache:
        cache[key] = ImageFont.truetype(str(path), size)
    return cache[key]


def wrap_vrchat_text(text: str, max_units_per_line: int) -> str:
    """Wrap text into realistic VRChat chatbox lines (max 144 chars, max 6 lines)."""
    text = text[:144]
    out_lines: list[str] = []
    for raw_line in text.splitlines():
        if not raw_line:
            continue
        cur = ""
        cur_units = 0
        # Word wrap if spaces dominate; char wrap for CJK
        if " " in raw_line and sum(1 for c in raw_line if ord(c) < 128) > len(raw_line) * 0.7:
            for word in raw_line.split(" "):
                w_units = len(word)
                if cur and cur_units + 1 + w_units > max_units_per_line:
                    out_lines.append(cur)
                    cur = word
                    cur_units = w_units
                else:
                    cur = f"{cur} {word}" if cur else word
                    cur_units += (1 if cur_units else 0) + w_units
            if cur:
                out_lines.append(cur)
        else:
            for ch in raw_line:
                u = 2 if ord(ch) > 127 else 1
                if cur and cur_units + u > max_units_per_line:
                    out_lines.append(cur)
                    cur = ch
                    cur_units = u
                else:
                    cur += ch
                    cur_units += u
            if cur:
                out_lines.append(cur)
    return "\n".join(out_lines[:6])


def collect_split_backgrounds(bg_dir: Path) -> tuple[list[Path], list[Path], list[Path]]:
    if not bg_dir.is_dir():
        return [], [], []

    train_bgs: list[Path] = []
    val_bgs: list[Path] = []
    holdout_bgs: list[Path] = []

    for sub in sorted(bg_dir.iterdir()):
        if not sub.is_dir():
            continue
        files = sorted(
            [p for p in sub.rglob("*") if p.suffix.lower() in {".png", ".jpg", ".jpeg"}]
        )
        if not files:
            continue
        if sub.name in TRAIN_MONTHS:
            train_bgs.extend(files)
        elif sub.name in VAL_MONTHS:
            if sub.name == "2026-11" and len(files) >= 16:
                split_idx = max(1, int(len(files) * 0.78))
                val_bgs.extend(files[:split_idx])
                holdout_bgs.extend(files[split_idx:])
            else:
                val_bgs.extend(files)
        elif sub.name in HOLDOUT_MONTHS:
            holdout_bgs.extend(files)
        else:
            train_bgs.extend(files)

    if not val_bgs and len(train_bgs) > 10:
        cut = max(1, len(train_bgs) // 7)
        val_bgs = train_bgs[-cut:]
        train_bgs = train_bgs[:-cut]
    if not holdout_bgs and len(val_bgs) > 4:
        cut = max(1, len(val_bgs) // 4)
        holdout_bgs = val_bgs[-cut:]
        val_bgs = val_bgs[:-cut]

    return train_bgs, val_bgs, holdout_bgs


def prepare_canvas(
    bg_paths: list[Path], vw: int, vh: int, rng: random.Random
) -> Image.Image:
    if bg_paths:
        for _ in range(5):
            path = rng.choice(bg_paths)
            bgr = imread_unicode(path)
            if bgr is not None and bgr.size > 0:
                sh, sw = bgr.shape[:2]
                scale = max(vw / sw, vh / sh) * rng.uniform(1.0, 1.35)
                nw = max(vw, int(sw * scale))
                nh = max(vh, int(sh * scale))
                resized = cv2.resize(bgr, (nw, nh), interpolation=cv2.INTER_LINEAR)
                x0 = rng.randint(0, max(0, nw - vw))
                y0 = rng.randint(0, max(0, nh - vh))
                crop = resized[y0 : y0 + vh, x0 : x0 + vw]
                rgb = cv2.cvtColor(crop, cv2.COLOR_BGR2RGB)
                return Image.fromarray(rgb).convert("RGBA")

    arr = np.zeros((vh, vw, 3), dtype=np.uint8)
    top = np.array([rng.randint(15, 70) for _ in range(3)], dtype=np.float32)
    bot = np.array([rng.randint(30, 110) for _ in range(3)], dtype=np.float32)
    t = np.linspace(0.0, 1.0, vh, dtype=np.float32)[:, None, None]
    grad = np.clip(top * (1.0 - t) + bot * t, 0, 255).astype(np.uint8)
    arr[:, :, :] = grad
    return Image.fromarray(arr).convert("RGBA")


def pick_bubble_regime(rng: random.Random) -> str:
    r = rng.random()
    if r < 0.14:
        return "short_pill"
    if r < 0.48:
        return "standard"
    if r < 0.62:
        return "bilingual"
    if r < 0.76:
        return "multiline"
    if r < 0.85:
        return "ultra_wide"
    if r < 0.94:
        return "distant_small"
    return "edge_clipped"


def pick_text_for_regime(regime: str, rng: random.Random) -> tuple[str, str]:
    if regime == "short_pill":
        return rng.choice(SHORT_PILLS)
    if regime == "bilingual":
        return rng.choice(BILINGUAL_LINES)
    if regime == "multiline":
        t, lang = rng.choice(LONG_PARAGRAPHS)
        return wrap_vrchat_text(t, rng.randint(44, 58)), lang
    if regime == "ultra_wide":
        t, lang = rng.choice(ULTRA_WIDE_LINES)
        return wrap_vrchat_text(t, rng.randint(58, 72)), lang
    t, lang = rng.choice(MEDIUM_LINES)
    return wrap_vrchat_text(t, rng.randint(40, 56)), lang


def render_chatbox_patch(
    text: str,
    regime: str,
    vw: int,
    font_path: Path,
    font_cache: dict[tuple[str, int], ImageFont.FreeTypeFont],
    rng: random.Random,
) -> tuple[Image.Image, tuple[int, int, int, int], bool]:
    """Returns (RGBA patch, tight bbox within patch, is_typing_indicator)."""
    if regime == "distant_small":
        hi_font = 28
    elif regime == "ultra_wide":
        hi_font = rng.randint(18, 25)
    elif regime == "short_pill":
        hi_font = rng.randint(18, 28)
    else:
        hi_font = rng.randint(18, 28)

    # Ensure even wide lines fit inside 82% of viewport width before intentional edge_clipped
    while hi_font > 15:
        font = get_font(font_cache, font_path, hi_font)
        dummy = Image.new("RGBA", (8, 8), (0, 0, 0, 0))
        draw_m = ImageDraw.Draw(dummy)
        spacing = max(2, int(hi_font * 0.28))
        bbox = draw_m.multiline_textbbox((0, 0), text, font=font, spacing=spacing, align="center")
        tw = max(10, int(math.ceil(bbox[2] - bbox[0])))
        th = max(10, int(math.ceil(bbox[3] - bbox[1])))
        if tw + 40 <= int(vw * 0.80) or regime == "distant_small":
            break
        hi_font -= 2

    is_typing = regime == "short_pill" and rng.random() < 0.18
    pad_x = max(8, int(hi_font * 0.65))
    pad_y = max(6, int(hi_font * 0.45))
    body_w = int((hi_font * 2.4 if is_typing else tw) + pad_x * 2)
    body_h = int((hi_font * 1.1 if is_typing else th) + pad_y * 2)
    radius = max(5, min(22, int(min(body_w, body_h) * 0.24)))

    # Authentic centered downward tail (88% normal, 12% subtle minimal tail)
    tail_h = max(3, int(hi_font * (0.25 if rng.random() < 0.12 else 0.42)))
    tail_half_w = max(4, int(tail_h * 0.88))

    margin = 6
    patch_w = int(body_w + margin * 2)
    patch_h = int(body_h + tail_h + margin * 2)
    patch = Image.new("RGBA", (patch_w, patch_h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(patch)

    bg_val = rng.randint(10, 34)
    alpha = int(255 * rng.uniform(0.52, 0.92))
    bg_tint = (
        max(0, bg_val + rng.randint(-3, 4)),
        max(0, bg_val + rng.randint(-3, 4)),
        max(0, bg_val + rng.randint(-2, 7)),
        alpha,
    )

    bx0, by0 = margin, margin
    bx1, by1 = margin + body_w, margin + body_h
    draw.rounded_rectangle([bx0, by0, bx1, by1], radius=radius, fill=bg_tint)

    if rng.random() < 0.45:
        border_col = (195, 205, 222, rng.randint(25, 70))
        draw.rounded_rectangle(
            [bx0, by0, bx1, by1], radius=radius, outline=border_col, width=1
        )

    cx = patch_w // 2
    cx = max(bx0 + tail_half_w + 4, min(bx1 - tail_half_w - 4, cx))
    tail_pts = [(cx - tail_half_w, by1 - 1), (cx + tail_half_w, by1 - 1), (cx, by1 + tail_h)]
    draw.polygon(tail_pts, fill=bg_tint)

    if is_typing:
        dot_r = max(2, hi_font // 8)
        dot_y = (by0 + by1) // 2
        gap = max(dot_r * 3, hi_font // 2)
        for dx in (-gap, 0, gap):
            draw.ellipse(
                [cx + dx - dot_r, dot_y - dot_r, cx + dx + dot_r, dot_y + dot_r],
                fill=(230, 235, 240, 235),
            )
    else:
        tx = int(bx0 + pad_x - bbox[0])
        ty = int(by0 + pad_y - bbox[1])
        txt_col = (
            rng.randint(238, 255),
            rng.randint(240, 255),
            rng.randint(242, 255),
            rng.randint(232, 255),
        )
        draw.multiline_text((tx, ty), text, font=font, fill=txt_col, spacing=spacing, align="center")

    content_box = [bx0, by0, bx1, by1 + tail_h]

    if regime == "distant_small":
        scale_down = rng.uniform(0.32, 0.56)
        nw = max(22, int(patch_w * scale_down))
        nh = max(14, int(patch_h * scale_down))
        patch = patch.resize((nw, nh), Image.Resampling.BILINEAR)
        patch = patch.filter(ImageFilter.GaussianBlur(radius=rng.uniform(0.3, 0.85)))
        content_box = [
            int(content_box[0] * scale_down),
            int(content_box[1] * scale_down),
            int(math.ceil(content_box[2] * scale_down)),
            int(math.ceil(content_box[3] * scale_down)),
        ]
    elif rng.random() < 0.22:
        patch = patch.filter(ImageFilter.GaussianBlur(radius=rng.uniform(0.2, 0.50)))

    return patch, (content_box[0], content_box[1], content_box[2], content_box[3]), is_typing


def draw_nameplate(
    canvas: Image.Image,
    x_center: int,
    y_top: int,
    scale_hint: float,
    font_path: Path,
    font_cache: dict[tuple[str, int], ImageFont.FreeTypeFont],
    rng: random.Random,
) -> tuple[int, int, int, int] | None:
    name = rng.choice(NAMEPLATE_NAMES)
    font_sz = max(11, int(rng.randint(13, 19) * scale_hint))
    font = get_font(font_cache, font_path, font_sz)
    draw = ImageDraw.Draw(canvas)
    tb = draw.textbbox((0, 0), name, font=font)
    tw = max(24, int(math.ceil(tb[2] - tb[0])))
    th = max(12, int(math.ceil(tb[3] - tb[1])))

    icon_sz = max(12, int(font_sz * 1.15))
    pad_x = 8
    pad_y = 5
    w = icon_sz + 8 + tw + pad_x * 2
    h = max(icon_sz, th) + pad_y * 2
    x0 = int(x_center - w // 2)
    y0 = int(y_top)
    if x0 + w < 4 or x0 > canvas.width - 4 or y0 + h < 4 or y0 > canvas.height - 4:
        return None

    rank_col = rng.choice(RANK_COLORS)
    fill = (16, 19, 24, rng.randint(155, 222))
    border = (rank_col[0], rank_col[1], rank_col[2], rng.randint(175, 242))
    draw.rounded_rectangle([x0, y0, x0 + w, y0 + h], radius=6, fill=fill, outline=border, width=2)
    draw.rounded_rectangle(
        [x0 + pad_x, y0 + (h - icon_sz) // 2, x0 + pad_x + icon_sz, y0 + (h + icon_sz) // 2],
        radius=3,
        fill=border,
    )
    draw.text(
        (int(x0 + pad_x + icon_sz + 7), int(y0 + (h - th) // 2 - tb[1])),
        name,
        font=font,
        fill=(242, 245, 250, 235),
    )

    rect = (max(0, x0), max(0, y0), min(canvas.width, x0 + w), min(canvas.height, y0 + h))
    # Optional Group banner tag below nameplate
    if rng.random() < 0.40:
        g_name = rng.choice(GROUP_BANNERS)
        gf = get_font(font_cache, font_path, max(10, int(font_sz * 0.78)))
        gb = draw.textbbox((0, 0), g_name, font=gf)
        gw = max(20, int(math.ceil(gb[2] - gb[0]))) + 16
        gh = max(12, int(math.ceil(gb[3] - gb[1]))) + 6
        gx0 = int(x_center - gw // 2)
        gy0 = y0 + h + 3
        if gy0 + gh < canvas.height - 4:
            draw.rounded_rectangle(
                [gx0, gy0, gx0 + gw, gy0 + gh],
                radius=4,
                fill=(18, 22, 28, 190),
                outline=(120, 130, 145, 160),
                width=1,
            )
            draw.text((gx0 + 8, int(gy0 + 3 - gb[1])), g_name, font=gf, fill=(215, 222, 232, 225))
            rect = (
                min(rect[0], max(0, gx0)),
                rect[1],
                max(rect[2], min(canvas.width, gx0 + gw)),
                min(canvas.height, gy0 + gh),
            )
    return rect


def draw_hard_negatives(
    canvas: Image.Image,
    font_path: Path,
    font_cache: dict[tuple[str, int], ImageFont.FreeTypeFont],
    rng: random.Random,
    is_holdout: bool,
) -> list[tuple[int, int, int, int]]:
    vw, vh = canvas.size
    draw = ImageDraw.Draw(canvas)
    neg_rects: list[tuple[int, int, int, int]] = []

    # 1. VRCLT Desktop / SteamVR Subtitle Overlay (must trigger 0 FPs!)
    if is_holdout or rng.random() < 0.60:
        ow = rng.randint(int(vw * 0.28), int(vw * 0.48))
        oh = rng.randint(int(vh * 0.12), int(vh * 0.24))
        ox = rng.randint(24, max(25, vw - ow - 24))
        oy = rng.randint(int(vh * 0.56), max(int(vh * 0.57), vh - oh - 24))
        draw.rounded_rectangle(
            [ox, oy, ox + ow, oy + oh],
            radius=12,
            fill=(20, 22, 26, rng.randint(195, 240)),
            outline=(72, 76, 86, 185),
            width=1,
        )
        neg_rects.append((ox, oy, ox + ow, oy + oh))
        f_sz = rng.randint(15, 22)
        font = get_font(font_cache, font_path, f_sz)
        cur_y = oy + 12
        for _ in range(rng.randint(1, 3)):
            spk, msg = rng.choice(OVERLAY_LINES)
            if cur_y + f_sz + 8 > oy + oh:
                break
            draw.text((ox + 14, cur_y), f"{spk}: {msg}", font=font, fill=(235, 240, 245, 240))
            cur_y += f_sz + 8

    # 2. VRChat Quick Menu / Dark grid UI panel on some holdout/negative scenes
    if (is_holdout and rng.random() < 0.45) or rng.random() < 0.18:
        mw = rng.randint(int(vw * 0.24), int(vw * 0.36))
        mh = rng.randint(int(vh * 0.34), int(vh * 0.52))
        mx = rng.randint(20, max(21, vw - mw - 20))
        my = rng.randint(20, max(21, vh - mh - 20))
        draw.rounded_rectangle(
            [mx, my, mx + mw, my + mh],
            radius=14,
            fill=(16, 21, 29, rng.randint(200, 236)),
            outline=(70, 92, 120, 175),
            width=2,
        )
        neg_rects.append((mx, my, mx + mw, my + mh))
        btn_f = get_font(font_cache, font_path, 14)
        cols, rows = 3, 3
        bw = (mw - 32) // cols
        bh = (mh - 56) // rows
        labels = ["Home", "Worlds", "Avatars", "Social", "Settings", "Safety", "Audio", "Camera", "Respawn"]
        for r in range(rows):
            for c in range(cols):
                bx = mx + 12 + c * (bw + 4)
                by = my + 38 + r * (bh + 4)
                draw.rounded_rectangle(
                    [bx, by, bx + bw - 2, by + bh - 2],
                    radius=8,
                    fill=(28, 36, 48, 220),
                )
                draw.text((bx + 8, by + bh // 2 - 7), labels[r * 3 + c], font=btn_f, fill=(225, 232, 242, 230))

    # 3. Standalone player nameplates (NO chatbox attached)
    for _ in range(rng.randint(1, 3)):
        r = draw_nameplate(
            canvas,
            rng.randint(int(vw * 0.1), int(vw * 0.9)),
            rng.randint(int(vh * 0.1), int(vh * 0.85)),
            rng.uniform(0.70, 1.25),
            font_path,
            font_cache,
            rng,
        )
        if r is not None:
            neg_rects.append(r)

    # 4. World signs / FPS-ping HUD chips
    if rng.random() < 0.45:
        hud_text = rng.choice(
            ["90 FPS | 24ms", "Public [18/32]", "Audio: 85%", "Welcome to Mirror World", "AFK"]
        )
        f_sz = rng.randint(14, 22)
        font = get_font(font_cache, font_path, f_sz)
        hx = rng.randint(20, max(21, vw - 260))
        hy = rng.randint(20, max(21, vh - 80))
        draw.rounded_rectangle(
            [hx, hy, hx + 220, hy + f_sz + 16],
            radius=8,
            fill=(16, 18, 22, rng.randint(150, 210)),
        )
        draw.text((hx + 10, hy + 8), hud_text, font=font, fill=(210, 218, 228, 220))
        neg_rects.append((hx, hy, hx + 220, hy + f_sz + 16))

    return neg_rects


def boxes_overlap(a: tuple[int, int, int, int], b: tuple[int, int, int, int]) -> bool:
    ix0 = max(a[0], b[0])
    iy0 = max(a[1], b[1])
    ix1 = min(a[2], b[2])
    iy1 = min(a[3], b[3])
    return ix1 > ix0 and iy1 > iy0


def generate_one(
    idx: int,
    split: str,
    bg_paths: list[Path],
    font_pool: list[Path],
    out_root: Path,
    seed: int,
) -> tuple[str, int, int, list[tuple[float, float, float, float]], list[dict]]:
    rng = random.Random(seed + idx * 7919)
    font_cache: dict[tuple[str, int], ImageFont.FreeTypeFont] = {}

    vw, vh = rng.choice(VIEWPORTS)
    canvas = prepare_canvas(bg_paths, vw, vh, rng)

    is_holdout = split == "holdout_overlay"
    if is_holdout:
        num_bubbles = 0
    else:
        r = rng.random()
        if r < 0.15:
            num_bubbles = 0
        elif r < 0.50:
            num_bubbles = 1
        elif r < 0.78:
            num_bubbles = 2
        else:
            num_bubbles = rng.randint(3, 5)

    placed_boxes: list[tuple[int, int, int, int]] = []
    coco_boxes: list[tuple[float, float, float, float]] = []
    ocr_records: list[dict] = []
    yolo_lines: list[str] = []

    font_path = rng.choice(font_pool)
    # Draw hard negatives FIRST so positive GT chatboxes are never painted over/erased!
    neg_rects = draw_hard_negatives(canvas, font_path, font_cache, rng, is_holdout)

    for _ in range(num_bubbles):
        regime = pick_bubble_regime(rng)
        text, lang = pick_text_for_regime(regime, rng)
        patch, (cx0, cy0, cx1, cy1), is_typing = render_chatbox_patch(
            text, regime, vw, rng.choice(font_pool), font_cache, rng
        )
        pw, ph = patch.size

        for _attempt in range(28):
            if regime == "edge_clipped":
                side = rng.choice(["left", "right", "top"])
                if side == "left":
                    px = -rng.randint(int(pw * 0.12), max(1, int(pw * 0.28)))
                    py = rng.randint(12, max(13, vh - ph - 30))
                elif side == "right":
                    px = vw - pw + rng.randint(int(pw * 0.12), max(1, int(pw * 0.28)))
                    py = rng.randint(12, max(13, vh - ph - 30))
                else:
                    px = rng.randint(12, max(13, vw - pw - 12))
                    py = -rng.randint(3, max(4, int(ph * 0.20)))
            else:
                px = rng.randint(8, max(9, vw - pw - 8))
                py = rng.randint(8, max(9, vh - ph - 48))

            fx0 = max(0, px + cx0)
            fy0 = max(0, py + cy0)
            fx1 = min(vw, px + cx1)
            fy1 = min(vh, py + cy1)
            if fx1 - fx0 < 16 or fy1 - fy0 < 12:
                continue
            cand = (fx0, fy0, fx1, fy1)
            if any(boxes_overlap(cand, existing) for existing in placed_boxes):
                continue
            if any(boxes_overlap(cand, nr) for nr in neg_rects):
                continue

            canvas.alpha_composite(patch, dest=(px, py))

            # 8% mild foreground corner occlusion (e.g., passing avatar silhouette)
            if rng.random() < 0.08:
                occ_draw = ImageDraw.Draw(canvas)
                ow = max(10, int((fx1 - fx0) * rng.uniform(0.08, 0.18)))
                oh = max(10, int((fy1 - fy0) * rng.uniform(0.35, 0.65)))
                ox = fx0 if rng.random() < 0.5 else fx1 - ow
                oy = fy1 - oh
                occ_draw.ellipse(
                    [ox, oy, ox + ow, oy + oh],
                    fill=(rng.randint(40, 180), rng.randint(40, 180), rng.randint(40, 180), 210),
                )

            placed_boxes.append(cand)

            if rng.random() < 0.70:
                np_rect = draw_nameplate(
                    canvas,
                    (fx0 + fx1) // 2,
                    fy1 + rng.randint(4, 12),
                    0.85 if regime != "distant_small" else 0.55,
                    rng.choice(font_pool),
                    font_cache,
                    rng,
                )
                if np_rect is not None:
                    neg_rects.append(np_rect)

            bw = fx1 - fx0
            bh = fy1 - fy0
            coco_boxes.append((float(fx0), float(fy0), float(bw), float(bh)))
            if not is_typing and regime not in ("edge_clipped", "distant_small"):
                ocr_records.append(
                    {"bbox": [fx0, fy0, fx1, fy1], "text": text.replace("\n", " "), "lang": lang}
                )
            yolo_lines.append(
                f"0 {(fx0 + fx1) * 0.5 / vw:.6f} {(fy0 + fy1) * 0.5 / vh:.6f} "
                f"{bw / vw:.6f} {bh / vh:.6f}"
            )
            break

    rgb = np.array(canvas.convert("RGB"), dtype=np.uint8)
    if rng.random() < 0.35:
        noise = np.random.default_rng(seed + idx).normal(0, rng.uniform(0.8, 2.2), rgb.shape)
        rgb = np.clip(rgb.astype(np.float32) + noise, 0, 255).astype(np.uint8)
    bgr = cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR)

    rel_img = f"{split}/images/{idx:05d}.png"
    rel_lbl = f"{split}/labels/{idx:05d}.txt"
    img_path = out_root / rel_img
    lbl_path = out_root / rel_lbl
    img_path.parent.mkdir(parents=True, exist_ok=True)
    lbl_path.parent.mkdir(parents=True, exist_ok=True)

    imwrite_unicode(img_path, bgr, [cv2.IMWRITE_PNG_COMPRESSION, 1])
    lbl_path.write_text("\n".join(yolo_lines) + ("\n" if yolo_lines else ""), encoding="utf-8")
    return rel_img, vw, vh, coco_boxes, ocr_records


def generate_split(
    split: str,
    count: int,
    bg_paths: list[Path],
    font_pool: list[Path],
    out_root: Path,
    seed: int,
) -> None:
    print(f"Generating {split}: {count} images from {len(bg_paths)} source screenshots...")
    with ThreadPoolExecutor(max_workers=8) as pool:
        results = list(
            pool.map(
                lambda i: generate_one(i, split, bg_paths, font_pool, out_root, seed),
                range(count),
            )
        )

    (out_root / f"{split}.txt").write_text(
        "\n".join(f"./{rel}" for rel, _, _, _, _ in results) + "\n", encoding="utf-8"
    )

    images = []
    annotations = []
    val_ocr_gt = []
    ann_id = 1
    for img_id, (rel, w, h, boxes, ocr_recs) in enumerate(results, start=1):
        images.append({"id": img_id, "file_name": rel, "width": w, "height": h})
        for x, y, bw, bh in boxes:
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
        if split == "val" and ocr_recs and len(val_ocr_gt) < 100:
            val_ocr_gt.append({"file_name": rel, "width": w, "height": h, "bubbles": ocr_recs})

    ann_path = out_root / "annotations" / f"instances_{split}_chatbox.json"
    ann_path.parent.mkdir(parents=True, exist_ok=True)
    ann_path.write_text(
        json.dumps(
            {
                "images": images,
                "annotations": annotations,
                "categories": [{"id": 1, "name": "chatbox"}],
            }
        ),
        encoding="utf-8",
    )
    if split == "val":
        (out_root / "val_ocr_gt.json").write_text(
            json.dumps(val_ocr_gt, ensure_ascii=False, indent=2), encoding="utf-8"
        )
    print(f"  -> {split}: {len(images)} images, {len(annotations)} chatbox annotations")


def main() -> None:
    parser = argparse.ArgumentParser(description="Synthesize clean-room VRChat chatbox dataset v2")
    parser.add_argument("--bg-dir", default=str(DEFAULT_BG_DIR))
    parser.add_argument("--out", default=str(DEFAULT_OUT_DIR))
    parser.add_argument("--train", type=int, default=3000)
    parser.add_argument("--val", type=int, default=500)
    parser.add_argument("--holdout", type=int, default=80)
    parser.add_argument("--seed", type=int, default=42)
    args = parser.parse_args()

    out_root = Path(args.out)
    font_pool = load_font_pool()
    train_bgs, val_bgs, holdout_bgs = collect_split_backgrounds(Path(args.bg_dir))
    print(
        f"Background pools: train={len(train_bgs)}, val={len(val_bgs)}, "
        f"holdout_overlay={len(holdout_bgs)}"
    )

    generate_split("train", args.train, train_bgs, font_pool, out_root, args.seed)
    generate_split("val", args.val, val_bgs, font_pool, out_root, args.seed + 100_000)
    generate_split(
        "holdout_overlay",
        args.holdout,
        holdout_bgs,
        font_pool,
        out_root,
        args.seed + 200_000,
    )


if __name__ == "__main__":
    main()
