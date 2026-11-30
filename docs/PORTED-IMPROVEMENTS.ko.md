# VRCLT v2.1.1에 이식한 포크 개선 내역

이 문서는 1.x Python 포크의 `IMPROVEMENTS.ko.md`에 정리된 기능을
공식 v2.1.1 Rust 콘솔(v1.1.0~v2.1.1 변경 포함)에 이식한 내용을 정리한다.
앱 버전과 Cargo 버전은 자동 업데이트 호환을 위해 `2.1.1`로 유지한다.

## 번역과 연결

- **Kagi Translate**: Soniox 음성 인식은 그대로 사용하고, 확정된 문장만
  Kagi(`basic`/`standard`/`best`, 기본 `standard`)로 번역한다. 음성 출력은
  Soniox TTS가 담당한다. `src/kagi.rs`, `src/provider.rs`.
- **요청 순서와 동시성**: 확정 문장 번역은 최대 두 건을 동시에 요청하되
  `FuturesOrdered`로 발화 순서대로 게시한다.
- **Kagi 설정**: `kagi.api_key`(없으면 `KAGI_API_KEY`)와 `kagi.model`.
  챗박스 검수만 사용해도 Kagi 키가 필요하다.
- **Soniox 리전**: `soniox.region`의 `us`/`jp`를 STT·TTS WebSocket과
  음성 복제 REST API(`src/voices.rs`)에 함께 적용한다. 알 수 없는 값은
  연결 전에 거부한다.
- **Gemini Live**: v2.1.1의 `v1beta` Live WebSocket 경로를 유지한다.
- **VR 엔진 선택**: 손목 설정에서 내 말 엔진과 자막 엔진을 각각 선택한다.
  자막 엔진은 내 말 엔진을 따라갈 수 있고, 키/워크스페이스가 없으면 적용하지
  않는다.
- **v2.1.1 중국어 단일 폰트 렌더링 유지**: 콘솔·자막·VR 패널뿐 아니라
  이식된 번역 기록 카드와 챗박스 검수 창에도 `theme::named`를 적용한다.

## 내 말과 챗박스 검수

- 텍스트 전용 모드에서는 번역 TTS를 끄고, 검수에서 승인한 번역문만 VRChat
  `/chatbox/input`으로 보낸다. 원음 패스스루는 그대로 동작한다.
- 검수 창은 원문, 보낼 번역, Kagi 역번역을 표시한다. 역번역이 없거나
  실패하면 승인할 수 없고 5초 뒤 자동 거절된다.
- PC와 VR은 같은 요청 ID를 사용한다. 한쪽에서 승인/거절하면 다른 쪽도
  닫히고, 중복 승인은 한 번만 전송된다. 언어 변경과 통역 중지는 대기 중인
  검수를 무효화한다.
- 긴 번역문은 OSC 길이 제한에 맞춰 나눠 보낸다. 기존 자동 문장 스트리밍과
  번역 ON/OFF 상태 피드백 전송은 제거했다.
- VR 검수는 시야 앞 HMD 기준 오버레이에 표시된다. 오른손 트리거를 누른 채
  썸스틱을 위로 밀면 승인, 아래로 밀면 거절이다.
- 확정된 내 말 번역은 PC 대화와 HMD/데스크톱 자막에 **내 말**로 표시된다.
  자막 토글이 꺼져 있으면 HMD/데스크톱 자막에는 넣지 않는다.

## 번역 기록

- `%LOCALAPPDATA%\vrclt\translation-history.sqlite3`에 내 말과 상대방의
  확정 번역을 백그라운드로 저장한다. 기존 1.x SQLite 기록과 같은 스키마다.
- PC 기록 화면은 날짜 선택, 최신 100개, 이전 기록 더 보기를 지원하고
  내 말은 오른쪽, 상대방은 왼쪽에 표시한다.
- VR 손목 기록 화면은 현재 세션 기록을 표시하며, 썸스틱으로 페이지를
  넘길 수 있다. 시각, 원문, 번역문, 화자 ID를 함께 보여준다.

## 화면과 안정성

- VR 손목 설정에 엔진 선택, 기록, 검수 설정을 추가하고 자막 기본 너비를
  0.6m, 검수 패널 너비를 0.55m로 맞췄다.
- 설정 화면에 검색 필드를 추가했다. `Ctrl+K`로 검색에 포커스하고,
  `Ctrl+1`~`Ctrl+4`로 콘솔·기록·설정·정보를 오간다.
- OpenVR 컨트롤러의 조이스틱 축을 `Prop_Axis0Type_Int32`로 조회하되,
  지원하지 않는 속성은 건너뛴다. 축 조회 실패로 VR 렌더러가 재초기화되지
  않도록 했다.
- 검수 패널과 자막 패널은 기존 HMD/SteamVR 오버레이 수명주기를 공유한다.

## 검증

- `cargo fmt --all --check`
- `cargo test --release --locked`: 67 passed, 0 failed, 12 ignored
- `tests/native_update.ps1`: cancel/corrupt/tampered/locked/install/restart 통과
- `scripts/package_release.ps1 -SkipBuild`: v2.1.1 EXE/ZIP/SHA-256 생성
