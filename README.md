<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" width="280" alt="VRCLT">
</picture>

[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh.md)

# VRCLT (Unofficial Fork)

> [!CAUTION]
> **This is NOT the official VRCLT.** This repository is a personal **unofficial fork** of [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT).
> - It contains experimental and modified features (Chatbox OCR, Kagi/LLM translation and pre-send review, redesigned desktop/VR UI, and local history) that are not part of official VRCLT.
> - **Use at your own caution.** Screen capture/OCR, external LLM/translation APIs, and modified UI/behavior are provided as-is without official support. The built-in auto-updater has also been removed in this fork.
> - If you want the official version, please visit [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT).

Live translation for VRChat and Discord on Windows, extended in this fork with **Chatbox OCR**, **Pre-send Chatbox Review**, **Kagi Translate**, and **Translation History**.

[Fork Repository](https://github.com/zeee2/VRCLT) | [Upstream Official VRCLT](https://github.com/VRCLT/VRCLT) | [Release notes](docs/releases/v2.2.2.md)

![VRCLT Desktop Console](docs/images/native-console-en.png)

## Quick start

1. Close any previous version and run `vrclt.exe` (or build from source below). Settings and API keys are stored in `%LOCALAPPDATA%\vrclt\config.yaml` (override with `VRCLT_CONFIG`).
2. Open **Settings → Engine**, choose an engine and enter your provider API key. **Soniox** (with optional **Kagi** or **LLM** text translation), **Gemini 4 Live Translate**, **Qwen**, and **GPT (OpenAI Realtime)** are supported. Each provider sets its own rates and limits.
3. Select your microphone, target application (`VRChat`, `Discord`, or custom app), and target languages. Click **Start** to begin translating.

If Windows reports a missing VCRUNTIME or MSVCP DLL, install the [Microsoft Visual C++ x64 runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe).

## Voice and text

Text mode sends microphone translations to the VRChat chatbox through OSC. With VB-CABLE connected, your original microphone continues through the cable in text mode and while **My voice** translation is off. Incoming captions and text mode work without VB-CABLE. For translated voice, select `CABLE Input` as the output and `CABLE Output` in the receiving app.

This fork also supports **Pre-send review** before sending to the VRChat chatbox (`Kagi` back-translation or `LLM` self-review with optional auto-send, synchronized across desktop and VR), plus local SQLite **History** (`%LOCALAPPDATA%\vrclt\translation-history.sqlite3`).

## Chatbox OCR (Read other players' chatboxes)

In VRChat mode, **Chatbox reader** captures the `VRChat.exe` window, reads other players' floating chatboxes, and displays translated `[Chatbox]` entries in the desktop console, desktop captions, and SteamVR HMD captions.

- **Manual & Auto Scan**: Enable **Captions** + **Chatbox reader** in `VRChat` mode to use the console toolbar **Scan** button or automatic scanning (`1.0–10.0 s` interval), or press the global hotkey (`Ctrl+Alt+C`) anytime to trigger an immediate scan.
- **Three Recognition Modes** (**Settings → Chatbox**):
  - **`yolox_ocr` (YOLOX-Nano + Windows OCR + LLM/Kagi)**: Detects chatbox bubble regions locally using the bundled ONNX model (`assets/models/vrclt_chatbox_yolox_nano.onnx`), extracts text locally with Windows OCR, and cleans/translates it via LLM (or falls back to Kagi).
  - **`vision` (Vision LLM)**: Sends captured screenshots to a multimodal Vision LLM to locate and translate floating chatboxes directly.
  - **`ocr` (Windows OCR + LLM/Kagi)**: Runs Windows OCR on the captured window and filters/translates via LLM (or falls back to Kagi) without YOLOX cropping.
- **Requirements**:
  - `yolox_ocr` and `ocr` rely on **Windows OCR** — make sure the Windows language packs for the languages you want to recognize are installed.
  - `vision` requires an API key for your configured `llm` provider (`Gemini`, `OpenAI`, or an `OpenAI-compatible` endpoint). `yolox_ocr` and `ocr` use your `llm` provider key or fall back to your `kagi` API key.

## Captions and SteamVR

Show the original above a translation, change the font size, or clear the conversation. The desktop caption window supports click-through. In SteamVR, look at your wrist to open the compact wrist controls, open the floating **VR Console** or **SteamVR Dashboard**, grab a panel with Grip to move it, or drag a lower corner with Trigger to resize it.

| SteamVR Dashboard | Wrist Overlay |
| --- | --- |
| ![VRCLT SteamVR Dashboard](docs/images/native-steamvr-dashboard-en.png) | ![VRCLT Wrist Overlay](docs/images/native-wrist-en.png) |

## Audio options

For additional noise reduction, choose DeepFilterNet3 (CPU) or optional Nemotron RE-USE (GPU) per input. The GPU model downloads on first use. Soniox also supports recording a voice sample and choosing a saved voice.

## Build

Windows x64 builds use Rust stable MSVC, Visual Studio C++ tools, CMake, and libclang.

```powershell
./scripts/build_native.ps1 -Test
./scripts/package_release.ps1 -SkipBuild
```

[MIT](LICENSE) | [Third-party licenses](licenses)
