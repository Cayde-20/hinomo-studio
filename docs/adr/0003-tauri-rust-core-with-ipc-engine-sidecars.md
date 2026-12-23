# Tauri Rust 코어·Astryx UI와 프로세스 격리(IPC) Engine 사이드카

Hinomo Studio는 데스크톱 전용 로컬 앱(LAN 웹 서버 미개방)으로 구성하며, 제어 평면(작업 큐·**Checkpoint** 상태 관리·미디어 제어·번역 API 클라이언트·**Engine** 수명주기)은 Rust 기반 Tauri 코어로, 사용자 인터페이스는 Astryx 디자인 시스템(`@astryxdesign/core`, `@astryxdesign/cli`) 기반 React 프론트엔드로 구축한다. 코어 저장소 라이선스는 Apache-2.0으로 두고, PyTorch/CUDA/독점 SDK에 의존하는 각 AI **Engine**은 별도 프로세스(IPC) 사이드카로 격리해 호출한다.

## Considered Options

- **Rust(Axum) 내장 로컬 웹 UI + LAN 접속**: 폰·태블릿 원격 진행률 확인은 편하지만 LAN 인증·보안 표면이 넓어지고 네이티브 데스크톱 통합(로컬 경로·창 관리)이 약해 기각했다.
- **Tauri + 전체 프로젝트 AGPL-3.0 통일 / 인프로세스(PyO3) 결합**: AGPL·Apache-2.0·MIT·BYOB(NVIDIA RTX Video SDK)가 한 프로세스에 섞여 라이선스 충돌과 Python 의존성 지옥이 발생하므로 기각했다.

## Consequences

- LAN 원격 접속 기능은 범위에서 제외되며, 완성된 **Output Artifact** 시청은 외부 플레이어·기존 공유 수단에 위임한다.
- 모든 AI **Engine**은 표준 IPC 입출력·진행률·취소 계약을 구현해야 하며, 코어는 **Engine** 내부 라이브러리나 라이선스에 직접 링크되지 않는다.
