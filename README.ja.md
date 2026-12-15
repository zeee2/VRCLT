<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" width="280" alt="VRCLT">
</picture>

[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh.md)

# VRCLT (非公式フォーク)

> [!CAUTION]
> **これは公式の VRCLT ではありません。** [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT) をベースに機能を追加・変更した**非公式フォーク版**です。
> - 公式 VRCLT にはない実験的な機能（チャットボックス OCR、Kagi/LLM 翻訳および送信前確認、UI リデザイン、ローカル翻訳履歴）が含まれています。
> - **ご利用の際はご注意ください。** 画面キャプチャ・OCR、外部 LLM / 翻訳 API 連携、変更された UI・挙動は非公式の変更であり、公式 VRCLT からのサポート対象外です。また、このフォークでは自動アップデータは削除されています。
> - 公式版をお探しの場合は [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT) をご利用ください。

VRChat と Discord 向けの Windows リアルタイム通訳コンソールに、**チャットボックス OCR**、**送信前チャット確認**、**Kagi 翻訳**、**翻訳履歴**を追加したフォーク版です。

[フォークリポジトリ](https://github.com/zeee2/VRCLT) | [公式 VRCLT (Upstream)](https://github.com/VRCLT/VRCLT) | [リリースノート](docs/releases/v2.2.2.md)

![VRCLT デスクトップコンソール](docs/images/native-console-ja.png)

## 使い始める

1. 旧版を終了して `vrclt.exe` を起動します（ソースからのビルド手順は下記参照）。設定と API キーは `%LOCALAPPDATA%\vrclt\config.yaml` に保存されます（`VRCLT_CONFIG` 環境変数で変更可能）。
2. **設定 → 翻訳エンジン**でエンジンを選び、API キーを入力します。**Soniox**（任意で **Kagi** / **LLM** テキスト翻訳を併用可能）、**Gemini 4 Live Translate**、**Qwen**、**GPT (OpenAI Realtime)** に対応しています。料金と利用枠は各サービスでご確認ください。
3. マイク、対象アプリ（`VRChat`、`Discord`、カスタムアプリ）、翻訳先言語を選んで**通訳を開始**を押します。

VCRUNTIME または MSVCP の DLL が見つからない場合は [Microsoft Visual C++ x64 ランタイム](https://aka.ms/vs/17/release/vc_redist.x64.exe)をインストールしてください。

## 音声とテキスト

テキストモードは翻訳文を OSC で VRChat のチャットボックスに送ります。VB-CABLE を接続している場合、テキストモードでも自分の声の翻訳をオフにしたときも、元の音声をケーブルに流します。テキストと相手の字幕には VB-CABLE は不要です。翻訳音声を送る場合は出力を `CABLE Input`、通話アプリのマイクを `CABLE Output` に設定してください。

このフォークでは、VRChat チャットボックス送信前に訳文を確認できる**送信前確認**（`Kagi` 逆翻訳または `LLM` 自己チェック、条件付き自動送信、デスクトップ・VR 同期）およびローカル SQLite **履歴**（`%LOCALAPPDATA%\vrclt\translation-history.sqlite3`）も利用できます。

## チャットボックス OCR（相手のチャットボックス翻訳）

VRChat モードで**チャット翻訳**を有効にすると、`VRChat.exe` のウィンドウをキャプチャして他プレイヤーのチャットボックスを読み取り、翻訳結果を `[Chatbox]` タグ付きでコンソール、デスクトップ字幕、SteamVR HMD 字幕に表示します。

- **手動・自動スキャン**: `VRChat` モードで**相手の字幕**と**チャット翻訳**をオンにすると、コンソール上部の**スキャン**ボタンや自動監視（`1.0〜10.0 秒`間隔）を利用でき、グローバルホットキー（`Ctrl+Alt+C`）でも即時スキャンできます。
- **3 つの認識方式**（**設定 → チャット翻訳**）：
  - **`yolox_ocr` (YOLOX-Nano + Windows OCR + LLM/Kagi)**: 同梱の ONNX モデル（`assets/models/vrclt_chatbox_yolox_nano.onnx`）でローカルにチャットボックス領域を検出し、Windows OCR で文字認識した後、LLM で整形・翻訳します（LLM キー未設定時は Kagi にフォールバック）。
  - **`vision` (Vision LLM)**: キャプチャした画面をマルチモーダル Vision LLM に直接渡してチャットボックスを認識・翻訳します。
  - **`ocr` (Windows OCR + LLM/Kagi)**: YOLOX による切り出しを行わず、Windows OCR で読み取ったテキストを LLM でフィルタリング・翻訳します（LLM キー未設定時は Kagi にフォールバック）。
- **必要な環境**:
  - `yolox_ocr` と `ocr` モードでは **Windows OCR** を使用するため、認識したい言語の Windows 言語パックがインストールされている必要があります。
  - `vision` モードには設定した `llm` プロバイダ（`Gemini`、`OpenAI`、または `OpenAI 互換`エンドポイント）の API キーが必要で、`yolox_ocr`・`ocr` モードは `llm` または `kagi` の API キーを使用します。

## 字幕と SteamVR

原文表示、文字サイズ変更、履歴の消去に対応しています。デスクトップ字幕はクリックを透過します。SteamVR では手首を見ると**手首オーバーレイ**が表示され、フローティングの **VR コンソール**や **SteamVR ダッシュボード**を操作できます。グリップでパネルを移動し、下隅をトリガーでドラッグしてサイズを変更できます。

| SteamVR ダッシュボード | 手首オーバーレイ |
| --- | --- |
| ![VRCLT SteamVR ダッシュボード](docs/images/native-steamvr-dashboard-ja.png) | ![VRCLT 手首オーバーレイ](docs/images/native-wrist-ja.png) |

## 音声オプション

入力ごとに DeepFilterNet3 (CPU) または Nemotron RE-USE (GPU) で背景音を抑えられます。GPU モデルは初回使用時にダウンロードされます。Soniox では例文を録音して自分の音声を登録できます。

## ビルド

Windows x64、Rust stable MSVC、Visual Studio C++ ツール、CMake、libclang を使用します。

```powershell
./scripts/build_native.ps1 -Test
./scripts/package_release.ps1 -SkipBuild
```

[MIT](LICENSE) | [Third-party licenses](licenses)
