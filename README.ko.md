<p align="center">
  <img src="docs/assets/icon.svg" width="112" alt="Hinomo Studio">
</p>

<h1 align="center">Hinomo Studio</h1>

<p align="center">로컬 GPU에서 영상을 복원하고 확대하며 자막을 만든다.</p>

<p align="center"><a href="README.md">English</a> · <a href="README.ko.md">한국어</a></p>

<p align="center">
  <img alt="Version" src="https://img.shields.io/badge/Version-v1.0.0-2563eb">
  <img alt="License" src="https://img.shields.io/badge/License-Apache--2.0-16804b">
  <img alt="Platform" src="https://img.shields.io/badge/Platform-Windows%2011%20x64-0078d4">
  <img alt="GPU" src="https://img.shields.io/badge/GPU-NVIDIA%20CUDA-76b900">
  <img alt="UI" src="https://img.shields.io/badge/UI-EN%20%7C%20KO%20%7C%20ZH-7654c4">
</p>

무설치 ZIP에는 영문·한국어 안내와 라이선스 문서가 들어 있다. 스크린샷과 소스 링크는 GitHub 저장소에서 볼 수 있다.

## 스크린샷

실제 프론트엔드에 모의 데스크톱 응답과 직접 만든 합성 장면을 사용했다. 비교 화면에는 합성한 두 프레임을 표시했다.

![작업대](docs/assets/screenshot-workbench.png)

**작업대** · 12초 합성 영상의 마스크, 미디어 정보와 균형 프리셋.

![분할 비교](docs/assets/screenshot-split-compare.png)

**분할 비교** · 왼쪽에는 표식 없는 합성 프레임, 오른쪽에는 같은 프레임에 테스트 표식을 넣은 모습을 표시한다.

![엔진 설정](docs/assets/screenshot-engines.png)

**엔진 설정** · 카탈로그에서 최소 VRAM, 라이선스와 ProPainterX의 비상업 제한을 확인할 수 있다.

## 주요 기능

| 기능 | 사용 방법 |
|---|---|
| 모자이크 복원 | kukkiri 모델을 선택하고 감도를 조절한다. |
| 워터마크 제거 | 마스크를 그리거나 ProPainterX의 자동 탐지와 보호 영역을 사용한다. |
| 업스케일링 | 엔진을 선택하고 타일 크기나 배치 설정을 조절한다. |
| 자막 생성·번역 | 음성을 자막으로 변환하고 자막 트랙을 번역하며 용어 사전을 적용한다. 원격 번역에 실패한 구간은 설정한 로컬 프로필로 재시도할 수 있다. |
| 영상 처리 | 단계 순서와 구간을 정하고 1~5초 샘플을 비교한다. 무손실 FFV1 체크포인트에서 재개하고 NVENC로 인코딩하며 원본 오디오는 그대로 복사한다. |
| 프라이빗 모드 | 영속 이력에 원본 경로를 남기지 않고 원격 번역은 작업마다 승인한다. 비정상 종료 후 유효한 세션을 익명으로 복구할 수 있다. |
| 완료 후 전원 제어 | 큐 완료 후 절전이나 종료를 예약할 수 있다. 기본 60초 카운트다운 중 취소할 수 있다. |
| UI와 프리셋 | 영어·한국어·중국어를 전환하고 도움말, 툴팁과 VRAM·시스템 RAM 기반 프리셋을 사용한다. |

## 무설치 ZIP 실행

Windows 11 x64, NVIDIA CUDA GPU와 드라이버, Microsoft Edge WebView2 Runtime을 준비하고 `ffmpeg`와 `ffprobe`를 PATH에 추가한다. 영상 출력에는 GPU와 FFmpeg의 NVENC 지원이 필요하다. GPU 감지에는 `nvidia-smi`를 사용한다.

1. ZIP과 `.sha256` 파일을 같은 폴더에 내려받는다. 해당 폴더에서 다음 명령을 실행해 `True`를 확인한다.

```powershell
$zip = 'HinomoStudio-v1.0.0-windows-x64-portable.zip'
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
(Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -ceq "$hash  $zip"
```

2. 쓰기 가능한 폴더에 ZIP 전체를 풀고 `engines/`를 `hinomo-desktop.exe` 옆에 둔다. 휴대용 저장을 사용하려면 실행 전에 같은 폴더에 빈 일반 파일 `portable.txt`를 만든다.
3. `hinomo-desktop.exe`를 실행하고 엔진 설정에서 필요한 엔진의 이용 조건을 확인한 뒤 설치에 동의한다. 설치기는 PATH의 `uv`를 사용하거나 자동으로 내려받아 체크섬을 확인한다. 설치에는 인터넷 연결과 여유 공간이 필요하다.

### 데이터 저장 위치

앱은 시작 시 아래에서 처음 일치하는 조건을 적용한다. 저장 위치를 바꿔도 기존 데이터는 자동으로 이동하지 않는다.

| 순위 | 조건 | 위치 |
|---|---|---|
| 1 | 비어 있지 않은 `HINOMO_DATA_DIR` | 지정 경로 |
| 2 | 실행 파일 옆에 `portable.txt` 일반 파일 존재 | 실행 파일 옆 `data/` |
| 3 | Windows 기본값 | `%LOCALAPPDATA%\HinomoStudio` |

이 폴더에 SQLite 데이터, 엔진 환경, 작업 파일과 프라이빗 세션이 저장된다. 일반 작업은 사용자가 출력 폴더 또는 원본 위치를 지정한다. 프라이빗 세션 복구 시 출력 위치가 없으면 `<data_dir>/outputs`를 기본 대체 경로로 사용한다.

앱은 데이터 디렉터리의 절대 경로를 `HINOMO_DATA_DIR`로 엔진 프로세스에 전달하며, Hugging Face와 Torch 등 외부 Python 라이브러리는 자체 기본 캐시 디렉터리를 별도로 사용할 수 있다.

## 아키텍처

프론트엔드는 Tauri 비동기 명령으로 작업을 제출한다. 스케줄러는 GPU 사용을 제어하고 격리된 엔진 프로세스를 감독한다. 미디어 계층은 디코딩과 출력을 처리한다.

```mermaid
flowchart LR
    UI["React + Astryx"] -->|"Async IPC"| Tauri["Tauri commands"]
    Tauri --> Scheduler
    subgraph Runtime["Rust runtime"]
        Scheduler["Scheduler"] --> Gate["GpuGate"]
        Scheduler --> Privacy["Privacy and recovery"]
        Scheduler --> Core["Core job rules"]
    end
    Gate -->|"IPC v1"| Engines["Isolated Python engine subprocesses"]
    Scheduler --> Media["Media pipeline"]
    Media --> FFmpeg["FFprobe / FFmpeg / NVENC"]
    Engines -->|"Progress and results"| Scheduler
    Scheduler -->|"Events"| Tauri
    Tauri --> UI
```

[아키텍처 기록](docs/ARCHITECTURE.md) · [엔진 통신 규약](docs/IPC.md) · [프라이버시](docs/adr/0008-privacy-keyring-and-ephemeral-previews.md)

## 디렉토리 구조

저장소 구조에서 반복되는 엔진 파일과 테스트는 디렉토리 단위로 묶었다.

```text
Hinomo Studio/
|-- apps/
|   `-- desktop/
|       |-- src/
|       |   |-- components/
|       |   |-- lib/
|       |   |   `-- __tests__/
|       |   |-- pages/
|       |   |-- App.tsx
|       |   `-- main.tsx
|       |-- src-tauri/
|       |   |-- capabilities/
|       |   |-- src/
|       |   |   |-- lib.rs
|       |   |   |-- main.rs
|       |   |   `-- runtime.rs
|       |   |-- tests/
|       |   |-- build.rs
|       |   |-- Cargo.toml
|       |   `-- tauri.conf.json
|       |-- tests/
|       |-- astryx-themes.ts
|       |-- index.html
|       |-- package.json
|       |-- package-lock.json
|       |-- tsconfig.json
|       `-- vite.config.ts
|-- catalog/
|   `-- engines.toml
|-- contracts/
|   `-- ipc-v1.schema.json
|-- crates/
|   |-- core/
|   |   |-- Cargo.toml
|   |   `-- src/                 (domain, ipc, job, translation)
|   |-- media/
|   |   |-- Cargo.toml
|   |   |-- src/
|   |   `-- tests/
|   `-- runtime/
|       |-- Cargo.toml
|       |-- src/                 (catalog, installer, keyring, persistence,
|       |                         pipeline, power, privacy, scheduler,
|       |                         supervisor, translate)
|       `-- tests/
|-- docs/
|   |-- adr/
|   |-- assets/
|   |-- ARCHITECTURE.md
|   |-- IPC.md
|   |-- LINUX-CUDA-COMPAT.md
|   |-- M0-RISK-MATRIX.md
|   |-- M6-RELEASE-CHECKLIST.md
|   `-- RELEASE-NOTES-v1.0.0.md
|-- engines/
|   |-- mosaic-kukkiri-kiyo-ltx-v12/
|   |-- mosaic-kukkiri-kiyo-v4/
|   |-- sdk/
|   |   |-- hinomo_ipc.py
|   |   |-- seedvr2_runner.py
|   |   |-- test_watermark_detect.py
|   |   |-- upscale_weights.json
|   |   `-- watermark_detect.py
|   |-- stt-kotoba-whisper/
|   |-- stt-whisperx/
|   |-- upscale-flashvsr-plus/
|   |-- upscale-seedvr2-3b/
|   |-- upscale-seedvr2-7b/
|   |-- upscale-tspan/
|   |-- watermark-diffueraser/
|   |-- watermark-lama/
|   `-- watermark-propainterx/
|-- scripts/
|   `-- package-portable-zip.ps1
|-- tests/
|   `-- fixtures/
|       |-- lama_video_tool.py
|       `-- mock_engine.py
|-- .gitignore
|-- Cargo.lock
|-- Cargo.toml
|-- GLOSSARY.md
|-- LICENSE
|-- NOTICE
|-- README.md
|-- README.ko.md
`-- THIRD-PARTY-NOTICES.md
```

| 디렉토리 | 역할과 설계 경계 |
|---|---|
| `apps/desktop/` | React·Astryx 화면, 번역, 환경설정과 프리셋 선택을 담당한다. TypeScript 브리지가 명령을 보내고 이벤트를 구독한다. |
| `apps/desktop/src-tauri/` | Tauri 진입점과 비동기 명령을 제공한다. AppRuntime이 경로를 결정하고 공유 상태를 초기화해 프론트엔드와 Rust 크레이트를 연결한다. |
| `crates/core/` | 작업, 시간 구간, 단계 순서, 하드웨어 등급, IPC 메시지와 번역 폴백 규칙을 정의한다. Tauri, DB, GPU 드라이버에 의존하지 않는다. |
| `crates/media/` | FFprobe 메타데이터, 프레임 시간, FFV1 중간 파일, NVENC 인코딩과 오디오 스트림 복사를 담당한다. |
| `crates/runtime/` | 큐와 GPU 사용 제어, 자식 프로세스 감독, 격리 설치, SQLite 저장, 키링, 프라이빗 세션과 전원 제어를 담당한다. |
| `engines/` | 어댑터 11개는 각각 entrypoint.py와 pyproject.toml을 갖는다. LaMa에는 uv.lock도 있다. 설치기는 엔진별로 독립 환경을 만든다. |
| `engines/sdk/` | Python 공용 메시지 처리, 워터마크 탐지, SeedVR2 실행기와 가중치 체크섬 목록을 제공한다. |
| `catalog/` | 엔진 ID, 최소 VRAM, 라이선스, 진입점, 패키지 인덱스와 기본값을 정의한다. 런타임에 카탈로그가 내장된다. |
| `contracts/` | Rust와 엔진 자식 프로세스가 주고받는 메시지의 버전별 JSON 스키마다. |
| `docs/` | 아키텍처, IPC, 플랫폼 안내, 릴리스 검사와 스크린샷을 모아 둔다. |
| `docs/adr/` | 주요 설계 결정과 선택 근거를 기록한다. |
| `scripts/` | Windows 패키징, 경로·계정명 검사, 파일 허용 목록 및 압축 해제 검증을 담당한다. |
| `tests/` | 공용 합성 시험 자료와 모의 엔진이 있다. 크레이트별 통합 테스트는 각 크레이트의 tests 폴더에 둔다. |

## 지원 엔진 및 하드웨어 프리셋

[카탈로그](catalog/engines.toml)는 실행 어댑터 11개, 사용자가 직접 준비하는 NVIDIA RTX Video SDK(BYOB)와 계획 항목 1개를 포함한다. 엔진 설정은 기본적으로 계획 항목을 숨긴다.

| 작업 | 엔진 | 최소 VRAM(MiB) | 제공 방식 |
|---|---|---:|---|
| 워터마크 | LaMa | 4,096 | 어댑터 |
| 워터마크 | ProPainterX | 8,192 | 비상업용 어댑터 |
| 워터마크 | DiffuEraser | 12,288 | 어댑터 |
| 모자이크 | kukkiri kiyo-v4 | 6,000 | 어댑터 |
| 모자이크 | kukkiri kiyo-ltx-v1.2 (LTX-2.5) | 7,680 | 어댑터 |
| 모자이크 | lada BasicVSR++ | 6,144 | 계획 항목 |
| 업스케일링 | TSPAN | 4,096 | 어댑터 |
| 업스케일링 | FlashVSR+ | 8,192 | 어댑터 |
| 업스케일링 | SeedVR2 3B FP8 | 8,192 | 어댑터 |
| 업스케일링 | SeedVR2 7B | 16,384 | 어댑터 |
| 업스케일링 | NVIDIA RTX Video SDK (BYOB) | 4,096 | BYOB, Windows 전용 |
| 음성 인식 | Kotoba-Whisper (faster-whisper) | 4,096 | 어댑터 |
| 음성 인식 | WhisperX | 6,144 | 어댑터 |

### 엔진별 추가 준비

- **ProPainterX** — `inference_propainter.py`가 있는 외부 ProPainterX 체크아웃 경로를 `HINOMO_PROPAINTERX_DIR`에 지정한다.
- **SeedVR2 3B·7B** — Python에서 NumZ의 `inference_cli`를 불러올 수 있도록 `HINOMO_SEEDVR2_DIR`에 NumZ 체크아웃 경로를 지정한다.
- **DiffuEraser** — 단계 설정에서 모델 가중치 디렉터리를 지정하거나 `<data_dir>/models/watermark-diffueraser/`에 배치한다. 해당 디렉터리에는 Diffusers 모델 파일과 `model_index.json`이 필요하다.

### 하드웨어 등급과 추천 설정

[하드웨어 등급](crates/core/src/domain.rs)은 총 VRAM(MiB) 기준으로 8,000 미만, 8,000~11,999, 12,000~15,999, 16,000~23,999, 24,000 이상의 다섯 구간이다. 실행할 때는 가용 VRAM도 검사한다.

[프리셋 표](apps/desktop/src/lib/hardwarePresets.ts)는 총 VRAM과 시스템 RAM을 함께 사용한다. 감지에 성공하면 위에서부터 처음 일치하는 행을 적용한다.

| 조건 | 빠름 | 균형 | 최고 품질 |
|---|---|---|---|
| VRAM 8,192 MiB 미만 또는 RAM 16 GB 미만 | TSPAN 256 | TSPAN 256 | TSPAN 256 |
| VRAM 12,288 MiB 미만 또는 RAM 24 GB 미만 | TSPAN 512 | FlashVSR+ | SeedVR2 3B, 배치 1 |
| VRAM 15,360 MiB 미만 | FlashVSR+ | SeedVR2 3B | SeedVR2 3B + DiffuEraser |
| VRAM 20,480 MiB 이상 및 RAM 30 GB 이상 | FlashVSR+ | SeedVR2 3B | SeedVR2 7B + DiffuEraser + LTX |
| 나머지 | FlashVSR+ | SeedVR2 3B | SeedVR2 3B + DiffuEraser + LTX |
| 감지 실패 | TSPAN 256 | TSPAN 512 | FlashVSR+ |

각 프리셋의 기본 조합은 kukkiri kiyo-v4와 LaMa다. 표에서 LTX는 kiyo-v4를, DiffuEraser는 LaMa를 대체한다. 모자이크 감도는 빠름·균형·최고 품질 순으로 낮음·중간·높음이다.

TSPAN의 숫자는 타일 크기다. FlashVSR+의 기본 타일 크기는 Below8Gb·Gb8에서 256, Gb12에서 384, Gb16 이상에서 512다. SeedVR2 추천 프리셋은 512를 사용한다. SeedVR2 추천 배치는 표의 배치 1 예외를 제외하고 5다. 블록 교체는 3B에서 16개, 7B에서 8개다. 추천값은 엔진 기본값과 다를 수 있다.

## 빌드·검증·패키징

Windows에서 Git, Rust/Cargo MSVC 도구 체인, Node.js와 npm을 준비한다. 테스트는 Python 3.12 환경에 av, cv2, numpy를 설치하고 해당 환경을 활성화한 뒤 실행한다. `apps/desktop/astryx-themes.ts`는 LF 줄바꿈을 유지한다.

```powershell
Push-Location apps/desktop
npm.cmd ci
node --experimental-strip-types --test src/lib/__tests__/*.test.ts
npm.cmd run build
npx.cmd astryx doctor --built dist
Pop-Location
$env:HINOMO_PYTHON = (Get-Command python).Source
python -m unittest discover -s engines/sdk -p "test_watermark_detect.py" -v
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p hinomo-desktop --release --locked --features custom-protocol
```

배포용 ZIP은 저장소 루트에서 [패키징 스크립트](scripts/package-portable-zip.ps1)로 만든다. 버전은 `Cargo.toml`에서 읽으며 기본 출력은 `dist/release/`다. `-Version`과 `-OutputDir`로 변경할 수 있다. 기존 `apps/desktop/dist/`를 사용하려면 `-SkipFrontendBuild`를 지정한다. 이 경우에도 Astryx doctor 검사는 실행한다.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-portable-zip.ps1
```

스크립트는 빌드 경로를 치환하고 실행 파일과 압축 해제본에서 로컬 계정명과 절대 경로를 검사한다. 허용된 33개 파일과 SHA-256도 확인한다.

## 검증 범위 및 플랫폼 지원

Windows 11과 NVIDIA RTX 5070 Ti(16 GB) 환경에서 콘솔 창 없는 단독 기동, 언어 전환, 도움말과 툴팁, GPU 감지와 프리셋, 엔진 표시와 라이선스 동의 안내, 영상 로드와 분할 비교, 짧은 영상 출력과 오디오 재생을 직접 확인했다.

실행 중 GUI 취소, 프라이빗 모드 전체 흐름, 전원 제어 카운트다운과 취소는 자동화 검사만 수행했다. 제외된 `m2_e2e_real_lama` 검사와 Linux CUDA 실행은 미실측이다. Linux는 구조적 호환을 유지한다.

[릴리스 노트](docs/RELEASE-NOTES-v1.0.0.md) · [검증 체크리스트](docs/M6-RELEASE-CHECKLIST.md) · [Linux CUDA 가이드](docs/LINUX-CUDA-COMPAT.md)

## 라이선스 및 제3자 고지

Hinomo 코어와 자체 어댑터는 Apache-2.0을 사용한다. 선택형 엔진은 별도 Python 환경에서 실행하며 코드와 모델의 이용 조건을 각각 따른다. NVIDIA RTX Video SDK는 사용자가 직접 준비한다. MPL-2.0 의존성, 글꼴과 Windows 네이티브 구성요소는 제3자 고지에 설명한다.

[LICENSE](LICENSE) · [NOTICE](NOTICE) · [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
