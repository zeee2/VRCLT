<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" width="280" alt="VRCLT">
</picture>

[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh.md)

# VRCLT（非官方分支）

> [!CAUTION]
> **本项目并非官方 VRCLT。** 本仓库是基于 [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT) 修改与扩展的**非官方分支版本**。
> - 本分支包含官方 VRCLT 中没有的实验性功能（聊天框 OCR、Kagi/LLM 翻译与发送前审核、界面重设计、本地翻译历史记录）。
> - **使用时请注意风险。** 屏幕截图/OCR、第三方 LLM 与翻译 API 接入、界面与行为修改均属于非官方改动，不享受官方 VRCLT 维护者的支持。此外，本分支已移除内置自动更新器。
> - 如需官方版本，请前往 [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT)。

面向 VRChat 和 Discord 的 Windows 实时翻译控制台，在本分支中新增了 **聊天框 OCR**、**发送前聊天框审核**、**Kagi 翻译**与**本地历史记录**功能。

[分支仓库](https://github.com/zeee2/VRCLT) | [官方 VRCLT（上游）](https://github.com/VRCLT/VRCLT) | [发行说明](docs/releases/v2.2.2.md)

![VRCLT 桌面控制台](docs/images/native-console-zh.png)

## 快速开始

1. 退出旧版本后运行 `vrclt.exe`（从源码构建请参考下方说明）。配置与 API 密钥保存在 `%LOCALAPPDATA%\vrclt\config.yaml`（可通过 `VRCLT_CONFIG` 环境变量指定路径）。
2. 打开**设置 → 翻译引擎**，选择引擎并填入 API 密钥。支持 **Soniox**（可选搭配 **Kagi** 或 **LLM** 文本翻译）、**Gemini 4 Live Translate**、**Qwen** 与 **GPT (OpenAI Realtime)**。费用与额度以各服务商为准。
3. 选择麦克风、目标应用（`VRChat`、`Discord` 或自定义应用）与目标语言，点击**开始翻译**。

如果 Windows 提示缺少 VCRUNTIME 或 MSVCP DLL，请安装 [Microsoft Visual C++ x64 运行库](https://aka.ms/vs/17/release/vc_redist.x64.exe)。

## 语音与文字

文字模式通过 OSC 向 VRChat 聊天框发送译文。连接 VB-CABLE 后，在文字模式或关闭自己的语音翻译时，麦克风原声仍会通过虚拟线缆传输。文字模式和对方的字幕无需安装 VB-CABLE。发送翻译语音时，将输出设为 `CABLE Input`，并在通话应用中选择 `CABLE Output` 作为麦克风。

本分支还支持发送到 VRChat 聊天框前的**发送前审核**（`Kagi` 回译或 `LLM` 自检，支持条件自动发送，桌面与 VR 同步），以及本地 SQLite **翻译历史记录**（`%LOCALAPPDATA%\vrclt\translation-history.sqlite3`）。

## 聊天框 OCR（识别并翻译他人聊天框）

在 VRChat 模式下开启**聊天框翻译**后，程序会捕获 `VRChat.exe` 窗口画面，识别其他玩家头顶的聊天框文本，并以 `[Chatbox]` 标签显示在桌面控制台、桌面字幕和 SteamVR HMD 字幕中。

- **手动与自动扫描**：在 `VRChat` 模式下开启**对方字幕**与**聊天框翻译**后，可使用控制台工具栏**扫描**按钮或自动监测（`1.0–10.0 秒`间隔），也可随时通过全局快捷键（`Ctrl+Alt+C`）立即扫描。
- **三种识别模式**（**设置 → 聊天框翻译**）：
  - **`yolox_ocr`（YOLOX-Nano + Windows OCR + LLM/Kagi）**：使用内置 ONNX 模型（`assets/models/vrclt_chatbox_yolox_nano.onnx`）在本地检测聊天框区域，由 Windows OCR 本地识别文字，再通过 LLM 整理并翻译（未配置 LLM 密钥时回退到 Kagi）。
  - **`vision`（Vision LLM）**：将捕获的画面直接发送给多模态 Vision LLM，直接识别并翻译聊天框内容。
  - **`ocr`（Windows OCR + LLM/Kagi）**：不经过 YOLOX 区域裁剪，直接使用 Windows OCR 读取文本并交由 LLM 过滤与翻译（未配置 LLM 密钥时回退到 Kagi）。
- **使用说明**：
  - `yolox_ocr` 与 `ocr` 模式依赖 **Windows OCR**，请确保已在 Windows 中安装所需识别语言的语言包。
  - `vision` 模式需要配置 `llm` 提供商（`Gemini`、`OpenAI` 或 `OpenAI 兼容`接口）的 API 密钥；`yolox_ocr` 与 `ocr` 模式可使用 `llm` 或 `kagi` 的 API 密钥。

## 字幕与 SteamVR

支持显示原文、调整字号与清空对话。桌面字幕支持点击穿透。在 SteamVR 中看向手腕即可打开**手腕菜单**，也可使用悬浮 **VR 控制台**与 **SteamVR 仪表板**；用握把抓取面板即可移动位置，拖动下角即可调整大小。

| SteamVR 仪表板 | 手腕悬浮面板 |
| --- | --- |
| ![VRCLT SteamVR 仪表板](docs/images/native-steamvr-dashboard-zh.png) | ![VRCLT 手腕悬浮面板](docs/images/native-wrist-zh.png) |

## 音频选项

可为每个输入分别启用 DeepFilterNet3 (CPU) 或 Nemotron RE-USE (GPU) 来降低背景音。GPU 模型会在首次使用时下载。使用 Soniox 时，还可以朗读示例文本来录制并保存自己的声音。

## 构建

在 Windows x64 上使用 Rust stable MSVC、Visual Studio C++ 工具、CMake 和 libclang。

```powershell
./scripts/build_native.ps1 -Test
./scripts/package_release.ps1 -SkipBuild
```

[MIT](LICENSE) | [Third-party licenses](licenses)
