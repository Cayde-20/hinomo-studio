# Hinomo Studio Architecture & Milestone Blueprint

본 문서는 [GLOSSARY.md](../GLOSSARY.md) 및 [ADR 0001](./adr/0001-open-source-plugin-licensing-boundary.md)~[ADR 0009](./adr/0009-v1-platform-scope-windows-cuda-first.md)에서 확정된 Hinomo Studio의 저장소 구조, 깊은 모듈 경계(Seam), Rust↔Python IPC 계약, 프라이버시·완료 불변식, 구현 마일스톤(M0~M6)을 정의한다.

## 1. Repository Layout (Cargo Workspace + Isolated Engines)

```text
C:/Projects/Hinomo/
├── GLOSSARY.md                     # 도메인 용어집 (구현 세목 제외)
├── Cargo.toml                      # Rust Workspace (총 4크레이트)
├── apps/
│   └── desktop/                    # React + Astryx(@astryxdesign/core: ide, settings-sidebar)
│       └── src-tauri/              # [Crate 1] Tauri 데스크톱 진입점, 명령·이벤트, OS 연동
├── crates/
│   ├── core/                       # [Crate 2] 순수 도메인 모델·상태 머신·정책 (외부 IO 0%)
│   │   └── src/translation/        # 청킹·거부 판정·Term Dictionary 정책·폴백 결정
│   ├── runtime/                    # [Crate 3] 큐·감독·IPC·설치·번역 실행·저장·프라이버시
│   │   └── src/                    # scheduler / supervisor / installer / translate / persistence / privacy
│   └── media/                      # [Crate 4] FFprobe·Clip Range·FFV1 Checkpoint·NVENC·오디오 패스스루
├── contracts/                      # IPC NDJSON 스키마, 엔진 명세 스키마, 호환성 테스트
├── catalog/                        # 엔진 버전·라이선스·Hardware Tier VRAM 매트릭스·가중치 체크섬
├── engines/
│   ├── sdk/                        # 공통 Python IPC 실행기 (표준 라이브러리 전용)
│   └── <engine-id>/                # 엔진별 어댑터 (pyproject.toml + uv.lock 격리)
├── tests/fixtures/                 # 합성 영상, 마스크, 자막, 모의(Mock) 엔진
└── docs/
    ├── ARCHITECTURE.md
    └── adr/0001..0009
```

## 2. Deep Module Boundaries (Seams)

- **`crates/core`**: **Job**, **Clip Range**, **Stage Order**, **Hardware Tier**, OOM 1회 완화, 번역 청킹·거부 판정·폴백 결정 등 순수 도메인 규칙만 소유한다. Tauri, SQLite, FFmpeg, HTTP, GPU 드라이버에 의존하지 않는다.
- **`crates/runtime`**: `core`가 내린 결정을 실행한다.
  - `scheduler`: 단일 GPU 자원 소유권과 원격 API 병렬 분기를 조율한다.
  - `supervisor`: **Engine** 서브프로세스 생성·취소·트리 종료·가용 VRAM 회복 확인을 담당한다.
  - `installer`: `uv` 기반 **Engine**별 격리 `.venv` 및 온디맨드 가중치 설치·제거와 BYOB(NVIDIA RTX Video SDK) 감지를 담당한다.
  - `translate`: OpenAI 호환 HTTP 클라이언트(DeepSeek·Basalt·Ollama 등), 응답 정규화, 타임아웃·재시도 실행을 담당하며 폴백 여부는 `core`에 위임한다.
  - `persistence` & `privacy`: 일반 모드 SQLite·OS Keyring 관리와 **Private Mode** 메모리 전용 상태·난수 임시 디렉터리 정리를 담당한다.
- **`crates/media`**: 프레임 타임코드, 색공간, 오디오 동기화, 무손실 **Checkpoint**(FFV1), **Preview Sample**(1~5초), 최종 NVENC(H.265/AV1/H.264) + 오디오 패스스루를 내부에 은폐한다.
- **`apps/desktop`**: Astryx 디자인 시스템(`ide` 워크벤치 + `settings-sidebar` 설정)으로 UI를 구성한다. 큐·재시도 정책을 소유하지 않고 Rust 제어 평면에 명령을 전달하고 이벤트만 렌더링한다.

## 3. Rust ↔ Python IPC Contract (P0 Invariants)

- **실행 수명**: v1 기본은 Stage 실행 시도당 단발 서브프로세스 + 양방향 NDJSON + 실행별 난수 작업 디렉터리 파일 전달이다. (대형 모델의 반복 **Preview Sample**에서 모델 로딩이 전체 대기시간의 절반 이상임이 실측될 때만 해당 엔진에 유휴 만료 상주 워커를 예외 허용하며, 동일 NDJSON 계약을 재사용한다.)
- **메시지 집합**:
  - Rust → Python: `run`, `cancel`
  - Python → Rust: `ready`, `progress`, `heartbeat`, `warning`, `result`, `error`, `cancelled`
  - 공통 필드: `protocol_version`, `job_id`, `stage_id`, `attempt_id`, `sequence`
  - 표준 오류 코드: `OOM`, `INVALID_INPUT`, `MODEL_MISSING`, `UNSUPPORTED`, `ENGINE_CRASH`
- **이벤트 채널 격리 (P0)**: PyTorch·FFmpeg·네이티브 C/C++ 라이브러리의 임의 `stdout` 출력이 NDJSON을 오염시키지 않도록 전용 OS 이벤트 파이프(또는 OS 파일 디스크립터 수준 `stdout → stderr` 전환)를 사용한다. 일반 임시 파일(`--events-file`)은 **Private Mode** 잔존 위험 때문에 기본안에서 제외한다. Rust는 이벤트 채널과 `stderr` 진단 출력을 독립적으로 상시 드레인한다.
- **완료·취소·VRAM 회복 규칙**:
  - **3중 완료 게이트**: `result` 수신 + 프로세스 정상 종료(exit 0) + Rust 측 산출물 검증을 모두 통과해야 **Stage**를 확정한다. `attempt_id` 불일치 이벤트는 폐기한다.
  - **취소**: 협조적 `cancel` 후 유예 시간 초과 시 자식 프로세스 트리 전체를 강제 종료한다.
  - **VRAM 회복**: 관리 대상 프로세스 트리 종료와 다음 작업에 필요한 가용 VRAM 확보를 제한 시간 내에 확인하며, NVML 조회 실패나 외부 앱 점유 때문에 무한 대기하지 않는다.
- **Job 완료 배리어**: 하나의 **Job**은 영상 파이프라인과 자막/로컬 폴백을 포함해 활성화된 모든 분기가 종료된 뒤에만 완료·임시 **Checkpoint** 정리·완료 후 절전/종료를 수행한다.

## 4. Implementation Milestones (M0 ~ M6)

| 단계 | 구현 범위 | 통과 기준 (DoD) |
|---|---|---|
| **M0 위험 조사** | 전 모델 의존성·라이선스·Windows 11 Blackwell(`sm_120`) CUDA 호환성 조사, 고위험 모델(`DiffuEraser`·`LTX-2.5`·`SeedVR2`·`BasicVSR++`) 최소 추론 검증 | 전 **Engine**의 설치 가능성·차단 요인·실측 VRAM/속도 매트릭스 문서화 |
| **M1 실행 기반** | Rust 4크레이트, IPC v1 계약, 모의 엔진, 프로세스 감독, GPU·원격 분할 스케줄러, Job 완료 배리어, SQLite/Keyring/**Private Mode** | 취소·충돌·OOM 1회 완화·`stderr` 폭주·**Private Mode**·병렬 분기 자동화 테스트 통과 |
| **M2 최초 수직 통합** | Astryx `ide`/`settings-sidebar` 최소 UI, `uv` 원클릭 설치, `LaMa`, 수동 ROI, **Clip Range**, 1~5초 **Preview Sample**, FFV1, NVENC+오디오 패스스루 | 실제 영상 1편을 엔진 설치부터 워터마크 제거·스플릿 미리보기·최종 출력까지 완주 |
| **M3a 다단계 복원** | `BasicVSR++`, `TSPAN`, **Stage Order** 재정렬, 무손실 **Checkpoint** 저장·재개, **Hardware Tier** VRAM 프리셋 | 기본 3단계 및 커스텀 순서 처리, 중단 후 완료 단계 건너뛰기 재개 검증 |
| **M3b 자막·듀얼 번역** | `Kotoba-Whisper`, `WhisperX`, DeepSeek/Basalt 듀얼 번역, 검열·오류 청크 로컬 폴백, **Term Dictionary**, `.srt`/소프트 먹싱/이중 자막 | GPU 영상 처리 중 원격 병렬 번역, 실패 청크 유휴 시 로컬 폴백, 이중 실패 원문 유지, **Private Mode** 원격 차단 검증 |
| **M4 고위험 디퓨전** | `DiffuEraser`, `LTX-2.5`, `SeedVR2`(3B/7B FP8·BlockSwap·VAE Tiling) | 대형 모델 VRAM 회복·OOM 1회 완화·장시간 안정성 실측 검증 |
| **M5 전 엔진 완성** | `ProPainterX`, `FlashVSR+`, `Florence-2`/OCR 자동 탐지, **Mask Preset**, BYOB NVIDIA RTX Video SDK | v1 전체 영상 **Engine**의 공통 계약 동작·원클릭 설치/제거·BYOB 격리 검증 |
| **M6 출시 안정화** | Windows 11 장시간 야간 큐·절전/종료·오류 복구·프라이버시 감사·Linux 호환 점검·Apache-2.0/`THIRD-PARTY-NOTICES.md` 배포 검증 | 지원 **Hardware Tier**별 회귀 테스트 완료 및 v1 오픈소스 릴리즈 체크리스트 통과 |
