# Hinomo Studio

Hinomo Studio는 로컬 영상 복원, 워터마크 제거, 업스케일링 및 자막 번역을 한곳에서 처리하기 위한 오픈소스 데스크톱 워크벤치다. Windows 11 및 NVIDIA CUDA를 우선 대상으로 하며 Linux CUDA 호환 구조를 유지한다.

## 주요 기능

- 불변 Source Media와 선택적 Clip Range, 사용자가 조정하는 Stage Order(기본 워터마크 제거 → 모자이크 복원 → 업스케일링).
- 별도 Python 환경에서 실행되는 교체 가능한 Engine, FFV1 Checkpoint 기반 재개와 NVENC Output Artifact 및 오디오 패스스루.
- Mask Region·Mask Preset과 1~5초 Preview Sample로 복원 품질을 확인하는 데스크톱 워크벤치.
- Subtitle Track, 원격·로컬 Translation Profile, Term Dictionary, 청크 단위 로컬 폴백 및 Private Mode.

M1은 Rust 실행 기반, IPC 계약, 모의 Engine, 카탈로그와 프로세스 감독·분할 큐·SQLite·Keyring·Private Mode 실행 경계를 제공한다. 기본 산출물 검증은 `NonEmptyFile`(할당된 경로의 비어 있지 않은 일반 파일)이며, `Media` 검증을 지정하면 FFprobe 메타데이터까지 확인한다. 실제 AI Engine 설치 및 복원 파이프라인과 Tauri/Astryx UI는 이후 마일스톤에서 통합한다.

## Hardware Tier

M1은 가용 MiB 기준 Hardware Tier 판별과 Engine 카탈로그 기본 파라미터 적용, 작업별 VRAM 실행 가드를 제공한다. Hardware Tier별 프리셋의 자동 선택 및 실제 Engine 연결은 M3a에서 구현한다. 아래 값은 예정된 등급별 설정 기준이다.

| 가용 GPU 메모리 | Hardware Tier | 용도 |
|---|---|---|
| 8,000 MiB 미만 | 8GB 미만 | 메모리 제한 및 실행 가드 적용 |
| 8,000–11,999 MiB | 8GB | 저메모리 설정 |
| 12,000–15,999 MiB | 12GB | 타일링 및 제한 배치 |
| 16,000–23,999 MiB | 16GB | SeedVR2 3B FP8 기본 VAE 타일 512, 배치 5, BlockSwap 0 |
| 24,000 MiB 이상 | 24GB+ | 지원 Engine의 더 큰 배치·타일 설정 |

## 개발 시작

Rust/Cargo와 Python 3.12를 설치한다. 미디어 실측 테스트에는 FFmpeg 및 FFprobe가 PATH에 있어야 하며, NVIDIA NVENC를 지원하는 GPU와 드라이버가 필요하다.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python tests/fixtures/mock_engine.py
```

Cargo Workspace는 `hinomo-core`, `hinomo-media`, `hinomo-runtime`, `hinomo-desktop` 네 크레이트로 구성된다. Core는 순수 도메인 정책을 소유하고 Runtime은 실행을, Media는 미디어 도구를, Desktop은 UI 진입점을 담당한다. 외부 AI Engine은 별도 프로세스와 엔진별 격리 환경으로 연결한다.

## 문서

- [도메인 용어집](GLOSSARY.md)
- [아키텍처 및 마일스톤](docs/ARCHITECTURE.md)
- [IPC v1 계약](docs/IPC.md)
- [Engine 카탈로그](catalog/engines.toml)
- [Architecture Decision Records](docs/adr/)
- [M0 위험 조사 및 실측 결과](docs/M0-RISK-MATRIX.md)
- [제3자 라이선스 고지](THIRD-PARTY-NOTICES.md)

## 라이선스

Hinomo Studio 코어는 [Apache License 2.0](LICENSE)으로 배포된다. 별도 프로세스의 AI Engine 코드와 모델 가중치는 각 원저작자 라이선스를 따르며 개별 다운로드로 제공한다. NVIDIA RTX Video SDK는 선택적 BYOB(사용자 직접 확보·설치) 방식으로 연동한다. 독점 바이너리와 모델 가중치는 저장소에 포함하지 않는다.
