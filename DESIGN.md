# VRCLT Design System — Nocturnal Horizon × Apple HIG

> **Authoritative Design System Specification for VRCLT (`egui 0.31` Desktop App + OpenVR CPU `Canvas` SteamVR Overlays).**
> Every UI surface in this repository (`src/theme.rs`, `src/ui.rs`, `src/ui/*.rs`, `src/voices.rs`, `src/captions.rs`, `src/vr/*.rs`) must adhere to this specification.

---

## 1. Visual Theme & Spatial Atmosphere

VRCLT pairs **Nocturnal Slate-Indigo atmospheric glass** with **Apple Human Interface Guidelines spatial restraint**:

- **Monochrome UI Chrome, Zero Rainbow Noise**: Every card, group container, input well, tab bar, and VR surface uses one cohesive deep Slate-Indigo tonal ladder. Never tint cards mint, sky, purple, or amber.
- **One Single Interactive Accent (`#4F8FF7`)**: Every active switch track, active indicator dot, mic input level bar, countdown progress bar, and VR edit-handle corner uses Atmospheric Blue (`#4F8FF7`).
- **Quiet Semantic Exception**: Soft muted rose (`rgba(232, 121, 138, 0.14)` fill, `#F2B8C0` text) is reserved strictly for destructive/alert stop actions (`통역 중지`) and the Desktop Error Banner.
- **Zero-Outline Rule (`Stroke::NONE`)**: Eliminate 1px boxed borders/strokes on cards, inputs, tabs, chips, and VR tiles. Create hierarchy exclusively through tonal surface layering (`L0 → L1 → L2 → Well → L4`), generous spacing, and typographic contrast. Only allow keyboard focus rings (`:focus-visible`, `2px #8BB4F8`) and ultra-subtle top-edge glass sheen (`<= 4.5%` white alpha).
- **Harmonized Speaker Identity**: While UI chrome remains strictly monochrome, transcript/caption/history speaker labels use distinct, high-contrast pastel hues so users can identify who spoke (`내 말`, `화자 1`, `화자 2`, `[Chatbox]`) in peripheral vision during VR sessions.

---

## 2. Color Palette & Token Reference

### 2.1 Monochrome Slate-Indigo Surface Ladder

| Token | CSS / RGBA | `egui::Color32` / OpenVR `[u8; 4]` | Usage |
|---|---|---|---|
| `CANVAS` (`L0`) | `#090E1C` | `(9, 14, 28, 255)` | Desktop window background (`940 × 640`) |
| `SHELL` (`L1`) | `rgba(17, 24, 45, 0.92)` | `(17, 24, 45, 235)` | Floating collapsible sidebar, settings tab bar, toolbar |
| `CARD` (`L2`) | `rgba(28, 39, 68, 0.68)` | `(28, 39, 68, 173)` | **ALL cards** (Outbound, Inbound, Language, Settings, VR cards, Review bar) |
| `WELL` (`L1_Well`) | `rgba(14, 21, 40, 0.64)` | `(14, 21, 40, 163)` | **ALL recessed wells** (text inputs, dropdowns, nested switch rows, segmented tracks) |
| `ELEVATED` (`L3`) | `rgba(36, 49, 82, 0.78)` | `(36, 49, 82, 199)` | Elevated interactive surfaces |
| `ACTIVE` (`L4`) | `rgba(42, 57, 94, 0.85)` | `(42, 57, 94, 217)` | Selected nav pill, active tab, segmented thumb, hover fill |
| `MODAL` (`L5`) | `rgba(23, 33, 58, 0.96)` | `(23, 33, 58, 245)` | Centered Review modal & utility dialogs |
| `SECONDARY_BTN` | `rgba(48, 64, 104, 0.68)` | `(48, 64, 104, 173)` | Secondary actions (`지금 스캔`, `설정만 저장`, `초기화`, `번역기록`, `검수`) |
| `VR_PANEL` | `rgba(14, 21, 40, 0.91)` | `(14, 21, 40, 232)` | Wrist Overlay & VR Console outer glass shell |
| `VR_RAIL` | `rgba(17, 24, 45, 0.95)` | `(17, 24, 45, 242)` | VR Console `168 px` left navigation rail |
| `VR_CARD` | `rgba(28, 39, 68, 0.72)` | `(28, 39, 68, 184)` | VR Console & Wrist internal cards |
| `VR_CAPTION` | `rgba(9, 14, 28, 0.89)` | `(9, 14, 28, 227)` | HMD Floating Captions sheet (13.93:1 even against bright daytime skyboxes) |

### 2.2 Single Interactive Accent, Controls & Quiet Rose

| Token | Value | Blended Contrast (WCAG 2.1) | Usage |
|---|---|---|---|
| `ACCENT` | `#4F8FF7` `(79, 143, 247)` | 4.96:1 on `CARD`, 5.44:1 on `WELL` (≥ 3:1 AA UI) | **ALL ON switch tracks**, active status dot, mic meter, countdown bar, VR edit handles |
| `SWITCH_THUMB` | `#F8FAFC` `(248, 250, 252)` | 3.04:1 on `#4F8FF7` (≥ 3:1 AA UI) | Universal ON switch thumb |
| `SWITCH_OFF` | `rgba(148, 163, 184, 0.22)` | Subtle recessed track | Universal OFF switch track (`#CBD5E1` knob) |
| `ACCENT_TINT` | `rgba(79, 143, 247, 0.20)` | Subtle focus wash | Selected badges, active status pills |
| `ACCENT_HI` | `#8BB4F8` `(139, 180, 248)` | 7.49:1 on `CARD`, 5.83:1 on `ACTIVE` (AA/AAA) | Active numeric values, links, keyboard focus ring |
| `PRIMARY_CTA` | `#EEF2FF` fill / `#090E1C` text | **17.21:1 (AAA)** | Primary action buttons (`통역 시작`, `저장하고 적용`, `전송`, `콘솔 열기`, `완료`) |
| `QUIET_ROSE` | `rgba(232,121,138,0.14)` / `#F2B8C0` | **7.59:1 (AAA)** | **ONLY** `통역 중지` CTA and Desktop Error Banner |
| `DISABLED_GATE` | `opacity: 0.40` | Quiet visual subordination | Disabled controls/groups (`ui.add_enabled(false, ...)`) |

### 2.3 Brand Mark Tokens (Official `assets/icon.svg` & `docs/brand/logo-dark.svg`)

- Squircle base: `#192C3D`, Back speech bubble: `#F5F3ED`, Front speech bubble: `#8CC8F2` (cutout stroke `#192C3D`), Wordmark `VRCLT`: `#F5F3ED`. Never place a decorative subtitle chip below the logo.

### 2.4 Distinct Speaker & Channel Colors (`src/captions.rs`, Chat Stream, History, HMD Captions)

| Role | Color Hex | RGB | Contrast on `L0` / `CARD` |
|---|---|---|---|
| **`내 말` (Outbound / Sent)** | `#5EEAD4` | `(94, 234, 212)` | 13.7:1 / 11.2:1 (AAA) |
| **`화자 1`** | `#7DD3FC` | `(125, 211, 252)` | 11.9:1 / 9.7:1 (AAA) |
| **`화자 2`** | `#FDBA74` | `(253, 186, 116)` | 11.5:1 / 9.4:1 (AAA) |
| **`화자 3+` (Cycling)** | `#86EFAC`, `#F9A8D4`, `#FDE047`, `#67E8F9` | `(134,239,172)`, `(249,168,212)`, `(253,224,71)`, `(103,232,249)` | ≥ 8.7:1 (AAA) |
| **`[Chatbox]` (OCR)** | `#D8B4FE` (`rgba(216,180,254,0.14)` chip) | `(216, 180, 254)` | 10.7:1 / 8.8:1 (AAA) |
| **`시스템`** | `#94A3B8` | `(148, 163, 184)` | 7.51:1 / 6.14:1 (AA+) |

---

## 3. Typography & Hierarchy

- **Primary Font Stack**: Pretendard / Malgun Gothic / Noto Sans CJK (KR/JP/SC fallback preserved in `src/theme.rs`).
- **Numeric / Shortcut Alignment**: Tabular figures (`tabular-nums`) for dB meters, timestamps, countdowns, and stepper values; monospace for API keys, hotkeys, ports, and config paths.
- **Minimum Desktop Text Size**: `11.5 px` (never sub-11px).
  - Primary Text `#F1F5F9` (14.38:1 on `CARD`, 13.93:1 on VR daytime skybox).
  - Secondary Text `#CBD5E1` (10.61:1 on `CARD`).
  - Muted Text `#94A3B8` (6.14:1 on `CARD`).

---

## 4. Desktop Architecture (Fixed `940 × 640`, Non-Resizable)

- **Locked Viewport**: `940 × 640` logical px (`with_resizable(false)`, `with_maximize_button(false)`, `min = max = inner = [940.0, 640.0]`). Every primary screen and all 6 collapsed-advanced Settings tabs must fit with **zero vertical scrollbar (`scrollHeight <= clientHeight`)**.
- **Left Floating Collapsible Sidebar (`252 ↔ 60 px`, persisted `/ui/sidebar_collapsed`)**:
  - **Header**: Official VRCLT logo + single `#4F8FF7` status dot + collapse button (zero language presets `1|2|3`, zero subtitle badge).
  - **Group A — `내 말 번역` (`CARD`)**: Master switch → `목소리 | 텍스트` segmented pill → single-line `챗박스 전송` switch (when `텍스트` mode is ON: locked ON `checked=true`, quietly dimmed `opacity-40`, **ZERO `"텍스트 모드 활성"` text**) → `전송 전 검수` switch.
  - **Group B — `상대방 자막` (`CARD`)**: Master switch → recessed `챗박스 번역` switch.
  - **Group C — `언어 설정` (`CARD`)**: `내 언어` picker → `⇅ 서로 번역` atomic swap → `상대 언어` picker.
  - **Footer**: `통역 시작` (`#EEF2FF`) / `통역 중지` (Quiet Rose), reactive `#4F8FF7` mic dB meter, 3-item footer (`설정`, `기록`, `점검`).
- **Right Main Stage (`~672 × 624 px`)**:
  - **Live Console**: 5-channel filter (`전체 | 보냄 | 받음 | 챗박스 | 시스템`), `스캔` button, `?` Help, Minimize & Close; **2-line wrapping Error Banner** (Quiet Rose, zero ellipsis, `오디오 확인` + `API 키 입력`); editorial chat log using distinct speaker colors; **Bottom `메시지 입력…` bar** (Enter translates & sends via review/OSC); **Centered Review Modal over right area only** (left sidebar stays bright & interactive).
  - **6 Zero-Scrollbar Settings Tabs** (`대상 앱` · `번역 엔진` · `자막` · `챗박스 검수` · `챗박스 번역` · `오디오 장치`) + collapsible `고급 설정` drawers + `Ctrl+K` quick jump + sticky footer:
    - **`번역 엔진`**: Show ONLY active engine's fields (`Soniox`, `Gemini`, `Qwen`, `GPT`).
    - **`챗박스 검수`**: Restore BOTH **`Kagi 역번역`** (API key, `보기`, `키 발급`, Kagi 모델 — disables `AI 검수 통과 시 자동 전송` as `LLM 검수 전용`) AND **`LLM 자체 검수`**.
    - **`챗박스 번역`** (renamed cleanly — `0` `(OCR)` suffixes): `OCR 언어` strictly **2 options**: **`자동`** (`"auto"`) & **`설정된 언어`** (`"configured"`) with dynamic helper showing current counterpart language.
- **12-Rule Conditional Gating Contract**:
  1. `대상 앱 != VRChat` → disable `텍스트 모드`, `챗박스 전송`, `전송 전 검수`, `챗박스 번역`.
  2. `내 말 번역` OFF → disable `목소리|텍스트`, `챗박스 전송`, `전송 전 검수`, `목소리 스튜디오`.
  3. `텍스트 모드` ON → lock `챗박스 전송` ON & dimmed (single-line, zero `"텍스트 모드 활성"`); disable `목소리 스튜디오`, `가상 마이크 출력`, `모니터링 출력`, `번역 음성 볼륨`.
  4. `챗박스 전송` OFF → disable `전송 전 검수` and OSC advanced options.
  5. `전송 전 검수` OFF → disable `검수 역번역 엔진`, `AI 검수 통과 시 자동 전송`, `VR 검수 패널 너비`, VR pending-review bar.
  6. `검수 역번역 엔진 == Kagi` → disable `AI 검수 통과 시 자동 전송` (`LLM 검수 전용`).
  7. `상대방 자막` OFF → disable Desktop/HMD caption toggles, caption engine/sliders, `인바운드 VAD`, and `챗박스 번역`.
  8. `챗박스 번역` OFF → disable mode selector, `OCR 언어`, scan interval, and toolbar `스캔`.
  9. `인식 방식 == Vision LLM` → hide YOLOX status/confidence/path & disable `OCR 언어`; `Windows OCR + LLM` → hide YOLOX fields while keeping `OCR 언어`.
  10. `음성 복원 필터` OFF → disable `Nemotron GPU | DeepFilterNet3 CPU` selector.
  11. `인바운드 VAD` OFF → disable VAD threshold & hang-time sliders.
  12. Always apply per-switch visual locks AFTER container gates so locked switches are never accidentally unlocked.

---

## 5. VR Overlay Suite (4 Surfaces & Handle-Only 3-Panel Spatial Editing)

### 5.1 Surface A — Compact `손목 오버레이` (`Panel::Wrist`, `480 × 360 px`, default `0.14 m`)

- **Header**: Official VRCLT mark + live `#4F8FF7` dot + compact mic bar + `시작/중지`.
- **a. `내 말 번역` card**: master switch + **i. `목소리 | 텍스트`** segmented toggle + **ii. `챗박스 전송` & `전송 전 검수`** single-line switches (zero `"텍스트 모드 활성"`, disabled-gated).
- **b. `상대방 자막` card**: master switch + **i. `챗박스 번역`** switch (disabled if `!VRChat` or `상대방 자막` OFF).
- **c. Bottom 3-Button Bar**: **`번역기록`** (opens VR 콘솔 popup on `History`) | **`콘솔 열기` / `콘솔 닫기`** (toggles floating `VR 콘솔` popup) | **`검수`** (opens pending review / `ReviewSettings` in VR 콘솔 popup).
- **Wrist-Angle Auto Hide (`WristFade`)**: Smoothstep `t²(3-2t)` fade-in `≤ 40°` (`200ms`), hysteresis hold `40°–55°`, fade-out `> 55°` (`160ms`), gaze cone `28°/42°`, force-visible during handle edit, hidden while SteamVR Dashboard is open.

### 5.2 Surface B — Restrained Unified `VR 콘솔` (`Panel::Console`, `960 × 540 px`)

Shared identically between **In-World Floating Popup (`vrclt.rust.console`, default `0.64 m`)** and **SteamVR Dashboard (`vrclt.rust.dashboard`, `2.40 m`)** with synchronized active tab (`menu.screen`):

- **Left Rail (`168 × 540 px`)**: `44 px` nav rows (`콘솔`, `번역 기록`, `자막 · 챗박스`, `오디오 · 음성`, `패널 배치`, `언어 · 엔진`), `14.5 px` medium labels, `16 px` monochrome icons, tonal `ACTIVE` selection, zero click outlines.
- **Right Content Plane (`792 × 540 px`, `20 px` padding)**:
  - **`콘솔` Home**: `52 px` Hero Bar (`36 px` CTA + popup `닫기 ×`), balanced monochrome Outbound/Inbound cards (`38 px` mode toggle, `56 px` language pickers, `44 px` nested switches, compact `38 px` secondary `지금 스캔` pill), `50 px` live last-utterance strip (with speaker color), `40 px` uniform slate pending-review bar.
  - **`자막 · 챗박스` + 3 Interactive Sub-Sheets**: Sleek `62 px` rows (`HMD 원문 함께 표시` inline switch + clickable sub-sheets `자막 표시 설정`, `챗박스 번역 설정`, `챗박스 검수 설정` with `< 돌아가기`, `완료`, live steppers & switches).
  - **`패널 배치` (Handle-Only — ZERO Coordinate/Width Sliders!)**: Clean toggle buttons ONLY — **`손목 위치 이동`** (`+ 초기화`, `왼손 | 오른손`, `각도 자동 숨김`), **`콘솔 팝업 위치 이동`** (`+ 초기화`), **`자막 위치 이동`** (`+ 초기화`).

### 5.3 Handle-Only 3-Panel Spatial Editing (`draw_handles`)

**ALL 3 VR Panels (`Panel::Wrist`, `Panel::Console`, `Panel::Captions`)** share one uniform 3D spatial editing interaction:
1. Toggling `?? 위치 이동` activates `menu.edit == Some(panel)` and draws `#4F8FF7` corner brackets (`draw_handles`) directly around that panel.
2. **Grip drag** repositions the panel smoothly in 3D relative to its anchor (controller wrist for `Panel::Wrist`; HMD for `Panel::Console` and `Panel::Captions`).
3. **Bottom-corner Trigger drag** resizes `width_m` / `height_m` smoothly within physical bounds.
4. Releasing persists `transform` & `width_m`/`height_m` to config; `초기화` resets to defaults (`0.14 m` wrist, `0.64 m` console popup, `0.60 m` HMD captions).

### 5.4 Surface C (`HMD 자막`, `1280 × 480`) & Surface D (`VR 챗박스 검수`, `1280 × 540`)

- **HMD Captions**: Borderless `VR_CAPTION` sheet displaying distinct speaker dots/badges (`#5EEAD4`, `#7DD3FC`, `#FDBA74`, `#D8B4FE`) and optional source text; supports `draw_handles` Grip move + bottom-corner resize.
- **VR Chatbox Review**: Uniform Slate-Indigo `VR_PANEL` card with `#4F8FF7` 5-second countdown bar, stacked `원문` / `보낼 번역` / `역번역 검증`, and `60 px` laser + thumbstick Approve (`#EEF2FF`) & Skip (`SECONDARY_BTN`) actions.

---

## 6. Motion & Accessibility Guardrails

- **Easing**: Smooth Apple deceleration `cubic-bezier(0.22, 1, 0.36, 1)` (`180–240 ms`) for sidebar slide, modal fade, and popup reveal; `200 ms` / `160 ms` smoothstep `t²(3-2t)` for wrist auto-hide; respect `prefers-reduced-motion`.
- **Do**: Keep cards/switches strictly monochrome + `#4F8FF7`; wrap multi-line error messages without ellipsis; preserve keyboard `:focus-visible`; gate dependent controls cleanly.
- **Don't**: Never add 1px card/input borders; never tint cards green/purple/amber; never display `"텍스트 모드 활성"`; never add coordinate/width sliders to `패널 배치`; never re-enable desktop window resizing.
