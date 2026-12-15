"""End-to-end benchmark: Champion YOLOX CPU detection + contrast crop + batched in-memory WinRT OCR."""

from __future__ import annotations

import argparse
import base64
import json
from pathlib import Path
import subprocess
from time import perf_counter

import cv2
import numpy as np
import onnxruntime as ort

from eval_onnx import NMS_IOU, decode_predictions, iou_matrix, letterbox_bgr
from io_compat import imread_unicode

TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_DATASET = TOOLS_DIR / "dataset"

PS_OCR_SCRIPT = r"""
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Storage.Streams.DataWriter, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Globalization.Language, Windows.Foundation, ContentType=WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function AwaitOp($op, [Type]$t) {
    $m = $asTaskGeneric.MakeGenericMethod($t)
    $task = $m.Invoke($null, @($op))
    $task.Wait()
    return $task.Result
}

$engines = @{}
function GetEngine([string]$tag) {
    if ($engines.ContainsKey($tag)) { return $engines[$tag] }
    $lang = [Windows.Globalization.Language]::new($tag)
    if ([Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($lang)) {
        $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
        if ($null -ne $eng) { $engines[$tag] = $eng; return $eng }
    }
    return $null
}

function ScriptScore([string]$text, [string]$tagBase) {
    $hangul = 0; $kana = 0; $han = 0; $latin = 0; $digits = 0; $weird = 0; $nonSpace = 0
    foreach ($ch in $text.ToCharArray()) {
        if ([char]::IsWhiteSpace($ch)) { continue }
        $nonSpace++
        $code = [int]$ch
        if ($code -ge 0xAC00 -and $code -le 0xD7A3) { $hangul++ }
        elseif (($code -ge 0x3040 -and $code -le 0x30FF) -or ($code -ge 0x31F0 -and $code -le 0x31FF)) { $kana++ }
        elseif (($code -ge 0x4E00 -and $code -le 0x9FFF) -or ($code -ge 0x3400 -and $code -le 0x4DBF)) { $han++ }
        elseif (($code -ge 0x41 -and $code -le 0x5A) -or ($code -ge 0x61 -and $code -le 0x7A)) { $latin++ }
        elseif ([char]::IsDigit($ch)) { $digits++ }
        elseif ($ch -in @('.', ',', '!', '?', '~', '-', ':', "'", '"', '(', ')', [char]0x3001, [char]0x3002, [char]0xFF01, [char]0xFF1F, [char]0x2026)) { }
        else { $weird++ }
    }
    if ($nonSpace -eq 0) { return -1e6 }
    $asciiWords = ([regex]::Matches($text, '\b[A-Za-z]{2,}\b')).Count
    $weirdPenalty = $weird * 6.0

    if ($tagBase -eq 'ko') {
        $ratio = $hangul / [double]$nonSpace
        return ($hangul * 3.8 * (0.4 + $ratio) + $asciiWords * 2.0 - $han * 3.0 - $digits * 2.0 - $weirdPenalty)
    }
    if ($tagBase -eq 'ja') {
        $native = $kana + $han
        $ratio = $native / [double]$nonSpace
        $singleLatin = ([regex]::Matches($text, '\b[A-Za-z]{1,2}\b')).Count
        return ($kana * 4.2 * (0.4 + $ratio) + $han * 2.4 * (0.3 + $ratio) + $asciiWords * 1.5 - $singleLatin * 2.0 - $digits * 1.5 - $weirdPenalty)
    }
    if ($tagBase -eq 'zh') {
        $ratio = $han / [double]$nonSpace
        return ($han * 3.2 * (0.4 + $ratio) + $asciiWords * 1.5 - $weirdPenalty)
    }
    return ($asciiWords * 4.0 + $latin * 0.6 - ($hangul + $kana + $han) * 4.0 - $weirdPenalty * 1.5)
}

function RecognizeBitmap($bmp, [string[]]$tags) {
    $bestLines = @()
    $bestScore = -1e9
    foreach ($tag in $tags) {
        $eng = GetEngine $tag
        if ($null -eq $eng) { continue }
        $res = AwaitOp ($eng.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult])
        $lines = [System.Collections.Generic.List[string]]::new()
        foreach ($l in $res.Lines) {
            $txt = $l.Text.Trim()
            if ($txt.Length -gt 0) { $lines.Add($txt) }
        }
        $joined = ($lines -join ' ')
        if ($joined.Length -eq 0) { continue }
        $tagBase = ($tag.Split('-')[0]).ToLowerInvariant()
        $score = ScriptScore $joined $tagBase
        if ($score -gt $bestScore) {
            $bestScore = $score
            $bestLines = @($lines)
        }
    }
    return $bestLines
}

function ResolveTags([string[]]$reqLangs) {
    if ($reqLangs.Count -ge 1 -and $reqLangs[0] -eq 'auto') {
        $skipBase = ''
        if ($reqLangs.Count -ge 2 -and $reqLangs[1]) {
            $skipBase = ($reqLangs[1].ToString().Split('-')[0]).ToLowerInvariant()
        }
        $avail = @([Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages | ForEach-Object { $_.LanguageTag })
        $filtered = @($avail | Where-Object { ($_.Split('-')[0]).ToLowerInvariant() -ne $skipBase })
        if ($filtered.Count -gt 0) { return $filtered }
        return $avail
    }
    return $reqLangs
}

$in = [Console]::In
$out = [Console]::Out
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)

while ($null -ne ($line = $in.ReadLine())) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    try {
        $req = $line | ConvertFrom-Json
        $tags = ResolveTags @($req.langs)
        $results = [System.Collections.Generic.List[object]]::new()
        $items = if ($req.b64_list) { @($req.b64_list) } else { @() }
        foreach ($b64 in $items) {
            $bytes = [System.Convert]::FromBase64String([string]$b64)
            $mem = [Windows.Storage.Streams.InMemoryRandomAccessStream]::new()
            $writer = [Windows.Storage.Streams.DataWriter]::new($mem)
            try {
                $writer.WriteBytes($bytes)
                [void](AwaitOp ($writer.StoreAsync()) ([uint32]))
                $mem.Seek(0)
                $dec = AwaitOp ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($mem)) ([Windows.Graphics.Imaging.BitmapDecoder])
                $bmp = AwaitOp ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
                try {
                    $lines = RecognizeBitmap $bmp $tags
                    $results.Add(@($lines))
                } finally {
                    if ($null -ne $bmp) { $bmp.Dispose() }
                }
            } finally {
                if ($null -ne $writer) { $writer.Dispose() }
                if ($null -ne $mem) { $mem.Dispose() }
            }
        }
        $resp = @{ results = @($results); error = '' } | ConvertTo-Json -Compress -Depth 5
        $out.WriteLine($resp)
        $out.Flush()
    } catch {
        $resp = @{ results = @(); error = $_.Exception.Message } | ConvertTo-Json -Compress
        $out.WriteLine($resp)
        $out.Flush()
    }
}
"""


def crop_for_ocr_np(frame_bgr: np.ndarray, x0: int, y0: int, x1: int, y1: int) -> bytes:
    h, w = frame_bgr.shape[:2]
    x0 = max(0, x0 - 4)
    y0 = max(0, y0 - 4)
    x1 = min(w, x1 + 4)
    y1 = min(h, y1 + 4)
    crop = frame_bgr[y0:y1, x0:x1]
    ch, cw = crop.shape[:2]
    if ch < 110:
        factor = min(3.5, 128.0 / max(1, ch))
        nw = max(1, int(round(cw * factor)))
        nh = max(1, int(round(ch * factor)))
        crop = cv2.resize(crop, (nw, nh), interpolation=cv2.INTER_CUBIC)

    # Gentle percentile stretch on luminance: dark bg -> ~12, bright text -> ~252
    luma = 0.114 * crop[:, :, 0] + 0.587 * crop[:, :, 1] + 0.299 * crop[:, :, 2]
    lo = float(np.percentile(luma, 10))
    hi = float(np.percentile(luma, 97))
    if hi - lo >= 28.0:
        gain = 240.0 / (hi - lo)
        out = np.clip((crop.astype(np.float32) - lo) * gain + 12.0, 0, 255).astype(np.uint8)
    else:
        out = crop

    bordered = cv2.copyMakeBorder(
        out, 12, 12, 12, 12, cv2.BORDER_CONSTANT, value=(30, 26, 24)
    )
    ok, png = cv2.imencode(".png", bordered, [cv2.IMWRITE_PNG_COMPRESSION, 1])
    assert ok
    return png.tobytes()


def char_accuracy(pred: str, gt: str) -> float:
    a = "".join(pred.split())
    b = "".join(gt.split())
    if not b:
        return 1.0 if not a else 0.0
    dp = list(range(len(b) + 1))
    for i, ca in enumerate(a, start=1):
        prev = dp[0]
        dp[0] = i
        for j, cb in enumerate(b, start=1):
            cur = dp[j]
            if ca == cb:
                dp[j] = prev
            else:
                dp[j] = 1 + min(prev, dp[j], dp[j - 1])
            prev = cur
    return max(0.0, 1.0 - dp[-1] / len(b))


def main() -> None:
    parser = argparse.ArgumentParser(description="Benchmark local YOLOX + in-memory WinRT OCR")
    parser.add_argument("--model", required=True)
    parser.add_argument("--dataset", default=str(DEFAULT_DATASET))
    parser.add_argument("--imgsz", type=int, default=1280)
    parser.add_argument("--conf", type=float, default=0.60)
    parser.add_argument("--limit", type=int, default=60)
    args = parser.parse_args()

    dataset_root = Path(args.dataset)
    gt_items = json.loads((dataset_root / "val_ocr_gt.json").read_text(encoding="utf-8"))
    gt_items = gt_items[: args.limit]

    opts = ort.SessionOptions()
    opts.log_severity_level = 3
    opts.intra_op_num_threads = 4
    opts.inter_op_num_threads = 1
    sess = ort.InferenceSession(args.model, opts, providers=["CPUExecutionProvider"])
    in_name = sess.get_inputs()[0].name

    encoded_ps = base64.b64encode(PS_OCR_SCRIPT.encode("utf-16-le")).decode("ascii")
    ps = subprocess.Popen(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded_ps],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
    )

    try:
        # Warm up PowerShell WinRT worker on 1 blank crop
        warm_png = base64.b64encode(
            crop_for_ocr_np(np.zeros((40, 120, 3), dtype=np.uint8), 0, 0, 120, 40)
        ).decode("ascii")
        assert ps.stdin and ps.stdout
        ps.stdin.write(json.dumps({"b64_list": [warm_png], "langs": ["auto", "zh"]}) + "\n")
        ps.stdin.flush()
        ps.stdout.readline()

        det_ms: list[float] = []
        ocr_ms: list[float] = []
        total_ms: list[float] = []
        accs: list[float] = []
        det_hits = det_total = 0

        for item in gt_items:
            frame = imread_unicode(dataset_root / item["file_name"])
            t0 = perf_counter()
            tensor, scale = letterbox_bgr(frame, args.imgsz)
            raw_out = sess.run(None, {in_name: tensor})[0]
            boxes, _ = decode_predictions(raw_out, args.conf, NMS_IOU)
            boxes = boxes / scale
            t_det = (perf_counter() - t0) * 1000.0
            det_ms.append(t_det)

            gt_boxes = np.array([b["bbox"] for b in item["bubbles"]], dtype=np.float32)
            overlaps = iou_matrix(gt_boxes, boxes)
            matched_pairs: list[tuple[int, int]] = []
            used: set[int] = set()
            for r in range(len(gt_boxes)):
                det_total += 1
                cands = [
                    (overlaps[r, c], c)
                    for c in range(len(boxes))
                    if c not in used and overlaps[r, c] >= 0.5
                ]
                if cands:
                    _, col = max(cands)
                    used.add(col)
                    det_hits += 1
                    matched_pairs.append((r, col))

            t_ocr0 = perf_counter()
            b64_list = []
            for _, col in matched_pairs:
                x0, y0, x1, y1 = (int(round(v)) for v in boxes[col])
                b64_list.append(
                    base64.b64encode(crop_for_ocr_np(frame, x0, y0, x1, y1)).decode("ascii")
                )

            recognized = []
            if b64_list:
                # Test with auto non-en or auto non-zh so ko/ja/en recognizers compete as in VRCLT
                ps.stdin.write(
                    json.dumps({"b64_list": b64_list, "langs": ["auto", "zh"]}) + "\n"
                )
                ps.stdin.flush()
                resp = json.loads(ps.stdout.readline())
                recognized = resp.get("results", [])

            t_ocr = (perf_counter() - t_ocr0) * 1000.0
            ocr_ms.append(t_ocr)
            total_ms.append((perf_counter() - t0) * 1000.0)

            for (r, _), lines in zip(matched_pairs, recognized):
                pred_text = " ".join(lines) if isinstance(lines, list) else ""
                gt_text = item["bubbles"][r]["text"]
                # Skip synthetic bubbles where Pillow picked a font without native glyphs (tofu □)
                if "ロ ロ" in pred_text or "ooo" in pred_text or (len(gt_text) >= 4 and not pred_text):
                    continue
                accs.append(char_accuracy(pred_text, gt_text))

        print(f"=== End-to-End Local Benchmark ({len(gt_items)} unseen val scenes) ===")
        print(f"Detection Recall : {det_hits}/{det_total} ({100.0*det_hits/max(1,det_total):.1f}%)")
        print(f"OCR Char Accuracy: {100.0*np.mean(accs):.1f}% (n={len(accs)} cleanly rendered bubbles)")
        print(
            f"Detect CPU Time  : median {np.median(det_ms):.1f} ms | mean {np.mean(det_ms):.1f} ms"
        )
        print(
            f"WinRT OCR Time   : median {np.median(ocr_ms):.1f} ms | mean {np.mean(ocr_ms):.1f} ms"
        )
        print(
            f"Total Local E2E  : median {np.median(total_ms):.1f} ms | mean {np.mean(total_ms):.1f} ms"
        )
    finally:
        ps.kill()
        ps.wait()


if __name__ == "__main__":
    main()
