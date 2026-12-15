<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" width="280" alt="VRCLT">
</picture>

[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh.md)

# VRCLT (비공식 포크)

> [!CAUTION]
> **이 프로젝트는 공식 VRCLT가 아닙니다.** [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT)를 기반으로 기능을 추가·수정한 **비공식 포크 버전**입니다.
> - 공식 VRCLT에는 없는 실험적 기능(챗박스 OCR, Kagi/LLM 번역 및 전송 전 검수, UI 리디자인, 로컬 번역 기록)이 포함되어 있습니다.
> - **사용에 유의하세요.** 화면 캡처/OCR, 외부 LLM 및 번역 API 연동, 수정된 UI·동작은 비공식 변경 사항이며 공식 VRCLT 측의 지원을 받지 않습니다. 또한 이 포크에서는 자동 업데이터가 제거되어 있습니다.
> - 공식 버전을 찾으신다면 [VRCLT/VRCLT](https://github.com/VRCLT/VRCLT) 저장소를 이용해 주세요.

Windows용 VRChat 및 Discord 실시간 통역 콘솔에 **챗박스 OCR**, **전송 전 챗박스 검수**, **Kagi 번역**, **번역 기록** 기능을 추가한 포크 버전입니다.

[포크 저장소](https://github.com/zeee2/VRCLT) | [공식 VRCLT(업스트림)](https://github.com/VRCLT/VRCLT) | [릴리스 노트](docs/releases/v2.2.2.md)

![VRCLT 데스크톱 콘솔](docs/images/native-console-ko.png)

## 빠른 시작

1. 기존 버전을 종료하고 `vrclt.exe`를 실행하세요(직접 빌드 방법은 아래 참고). 설정과 API 키는 `%LOCALAPPDATA%\vrclt\config.yaml`에 저장됩니다(`VRCLT_CONFIG` 환경 변수로 경로 변경 가능).
2. **설정 → 번역 엔진**에서 번역 엔진을 선택하고 API 키를 입력하세요. **Soniox**(선택적으로 **Kagi** 또는 **LLM** 텍스트 번역 연동), **Gemini 4 Live Translate**, **Qwen**, **GPT (OpenAI Realtime)**를 지원합니다. 요금과 사용 한도는 각 서비스 기준을 따릅니다.
3. 내 마이크, 대상 앱(`VRChat`, `Discord`, 사용자 지정 앱), 번역할 언어를 고른 뒤 **통역 시작**을 누르세요.

Windows에서 VCRUNTIME 또는 MSVCP DLL이 없다고 나오면 [Microsoft Visual C++ x64 런타임](https://aka.ms/vs/17/release/vc_redist.x64.exe)을 설치하세요.

## 음성과 텍스트

텍스트 모드는 내 말의 번역문을 OSC로 VRChat 챗박스에 보냅니다. VB-CABLE이 연결돼 있으면 텍스트 모드이거나 **내 말 번역**을 꺼도 원래 목소리는 케이블로 계속 전달됩니다. 상대방 자막과 텍스트 모드는 VB-CABLE 없이도 사용할 수 있습니다. 번역 음성을 보낼 때는 출력 장치를 `CABLE Input`으로, 상대 앱의 마이크를 `CABLE Output`으로 선택하세요.

이 포크에서는 VRChat 챗박스 전송 전에 번역을 확인하는 **전송 전 검수**(`Kagi` 역번역 또는 `LLM` 자체 검수, 조건부 자동 전송 지원, 데스크톱·VR 동기화)와 로컬 SQLite **번역 기록**(`%LOCALAPPDATA%\vrclt\translation-history.sqlite3`)도 지원합니다.

## 챗박스 OCR (상대방 챗박스 번역)

VRChat 모드에서 **챗박스 번역**을 켜면 `VRChat.exe` 창을 캡처해 다른 플레이어의 챗박스 말풍선을 읽고 번역한 결과를 `[Chatbox]` 태그와 함께 데스크톱 콘솔, 데스크톱 자막, SteamVR HMD 자막에 표시합니다.

- **수동 및 자동 스캔**: `VRChat` 모드에서 **상대방 자막**과 **챗박스 번역**을 켜면 콘솔 상단 **스캔** 버튼과 자동 감시(`1.0~10.0초` 간격)를 사용할 수 있으며, 전역 단축키(`Ctrl+Alt+C`)로도 즉시 스캔할 수 있습니다.
- **인식 방식 3가지** (**설정 → 챗박스 번역**):
  - **`yolox_ocr` (YOLOX-Nano + Windows OCR + LLM/Kagi)**: 내장된 ONNX 모델(`assets/models/vrclt_chatbox_yolox_nano.onnx`)로 로컬에서 챗박스 영역을 탐지한 뒤 Windows OCR로 글자를 추출하고 LLM으로 정리·번역합니다(LLM 키가 없으면 Kagi로 폴백).
  - **`vision` (Vision LLM)**: 캡처한 화면을 멀티모달 Vision LLM에 직접 전달해 챗박스 말풍선을 인식·번역합니다.
  - **`ocr` (Windows OCR + LLM/Kagi)**: YOLOX 탐지 없이 Windows OCR로 텍스트를 읽은 뒤 LLM으로 필터링·번역합니다(LLM 키가 없으면 Kagi로 폴백).
- **사용 시 참고**:
  - `yolox_ocr` 및 `ocr` 모드는 **Windows OCR**을 사용하므로 인식할 언어의 Windows 언어 팩이 설치되어 있어야 합니다.
  - `vision` 모드에는 설정된 `llm` 제공자(`Gemini`, `OpenAI` 또는 `OpenAI 호환` 엔드포인트)의 API 키가 필요하며, `yolox_ocr` 및 `ocr` 모드는 `llm` API 키 또는 `kagi` API 키를 사용합니다.

## 자막과 SteamVR

원문 함께 표시, 글자 크기, 대화 지우기를 지원합니다. 데스크톱 자막 창은 클릭 통과를 지원합니다. SteamVR에서는 손목을 보면 **손목 오버레이**가 나타나며, 공중에 띄우는 **VR 콘솔** 팝업과 **SteamVR 대시보드**를 함께 사용할 수 있습니다. 패널은 그립으로 잡아 옮기거나 아래 모서리를 트리거로 끌어 크기를 조절할 수 있습니다.

| SteamVR 대시보드 | 손목 오버레이 |
| --- | --- |
| ![VRCLT SteamVR 대시보드](docs/images/native-steamvr-dashboard-ko.png) | ![VRCLT 손목 오버레이](docs/images/native-wrist-ko.png) |

## 음성 설정

배경음이 섞일 때는 입력별로 DeepFilterNet3(CPU) 또는 Nemotron RE-USE(GPU)를 켤 수 있습니다. GPU 모델은 처음 선택하면 내려받습니다. Soniox에서는 준비된 대사를 녹음해 내 목소리를 만들고 저장한 음성을 선택할 수 있습니다.

## 빌드

Windows x64에서 Rust stable MSVC, Visual Studio C++ 빌드 도구, CMake, libclang을 사용합니다.

```powershell
./scripts/build_native.ps1 -Test
./scripts/package_release.ps1 -SkipBuild
```

[MIT](LICENSE) | [Third-party licenses](licenses)
