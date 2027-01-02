# Linux + NVIDIA CUDA 호환성 가이드

v1의 공식 검증 대상은 Windows 11과 NVIDIA CUDA다. **Linux는 미리보기** 상태다. CI가 Ubuntu에서 빌드와 GPU 없는 테스트를 실행하고, 일부 엔진은 실제 GPU로 확인했다. 지원 범위는 [ADR 0009](adr/0009-v1-platform-scope-windows-cuda-first.md)를 따른다.

| 환경 | 확인 범위 |
|---|---|
| Windows 11 · RTX 5070 Ti | [M0 실측](M0-RISK-MATRIX.md)에서 Python 3.12 격리 환경, `cu128` CUDA 연산, FFV1 및 HEVC·AV1 NVENC, 오디오 복사, SeedVR2 3B FP8 단독 추론을 확인했다. `cu130`은 Windows 휠 가용성을 확인했다. |
| Ubuntu 24.04, GPU 없음 | CI의 `verify-linux`가 포맷, Clippy, 프론트엔드, Python SDK, 고지 목록, GPU 없는 Rust 테스트와 릴리스 빌드를 확인한다. |
| CachyOS, KDE Wayland, RTX 4080 SUPER, 드라이버 620.85.02, FFmpeg 9.1 | NVENC를 포함한 Rust 테스트, 앱 창 표시, 아래 엔진의 설치와 추론, 작업 취소 후 프로세스와 VRAM 정리를 확인했다. 자격 증명 저장과 전원 동작은 미실측이다. |

### 엔진별 실측 결과

앱의 설치기로 설치했다. 따로 적지 않은 항목은 1280×720 입력을 작업 대기열로 처리했다.

| 엔진 | 확인한 내용 |
|---|---|
| LaMa | 마스크 영역 복원, HEVC 출력 |
| TSPAN | 2배 확대, LaMa 다음 단계로 이어서 실행 |
| kukkiri kiyo-ltx-v1.2 | 1920×1080 영상의 5초 샘플 복원. 최초 실행 시 모델 내려받기와 TensorRT 엔진 생성 |
| kukkiri kiyo-v4 | 최초 실행 시 TensorRT 엔진 생성, 이후 재사용, 네트워크 없이 실행, 취소 |
| Kotoba-Whisper | 영상의 음성을 자막으로 변환하고 복원과 확대 단계까지 이어서 실행 |
| NVIDIA RTX VSR | 2배, 4배, 1920×1080 직접 지정, kiyo-v4 다음 단계로 이어서 실행, 취소 |

ProPainterX, DiffuEraser, FlashVSR+, SeedVR2 3B와 7B, WhisperX는 Linux에서 실행해 보지 않았다.

## 배포 파일

[package-linux.sh](../scripts/package-linux.sh)는 `HinomoStudio-v<버전>-linux-x64.tar.gz`와 체크섬을 만든다. 실행 파일의 로컬 경로와 압축 파일 목록을 검사한다. [install-desktop-entry.sh](../scripts/install-desktop-entry.sh)는 압축을 푼 폴더를 현재 사용자의 앱 메뉴에 등록한다. CI의 `verify-linux-archive`는 Ubuntu 22.04에서 배포 파일을 만들고 가상 화면에서 앱이 시작되는지 확인한다.

앱 안의 FFmpeg 자동 설치와 업데이트 설치는 Windows 전용이다. Linux에서는 배포판의 FFmpeg를 사용하고 새 배포 파일을 직접 받는다.

## 엔진별 Python 환경

[데스크톱 런타임](../apps/desktop/src-tauri/src/runtime.rs)은 Linux에서 비어 있지 않은 `HINOMO_DATA_DIR`을 우선 사용한다. 그다음 실행 파일 옆에 `portable.txt` 일반 파일이 있으면 같은 위치의 `data/`를 사용한다. 두 조건이 모두 해당하지 않으면 `$XDG_DATA_HOME/hinomo-studio`, `$HOME/.local/share/hinomo-studio`, 시스템 임시 디렉터리 아래 `hinomo-studio` 순으로 경로를 선택한다.

[설치기](../crates/runtime/src/installer.rs)는 `uv`를 확보한 뒤 앱 데이터 디렉터리 아래 `engines-env/envs/<engine-id>/.venv`에 Python 3.12 환경을 만든다. Linux 실행 파일은 `.venv/bin/python`이다. [ADR 0006](adr/0006-uv-isolated-engine-provisioning.md)에 따라 엔진마다 별도 환경을 사용한다.

| [카탈로그](../catalog/engines.toml)의 PyTorch 휠 인덱스 | 적용 대상 |
|---|---|
| `https://download.pytorch.org/whl/cu128` | LaMa, DiffuEraser, TSPAN, SeedVR2 3B·7B, WhisperX, [ProPainterX](../engines/watermark-propainterx/pyproject.toml), [FlashVSR+](../engines/upscale-flashvsr-plus/pyproject.toml), [RTX VSR](../engines/upscale-rtx-vsr/pyproject.toml). lada BasicVSR++는 인덱스만 지정돼 있다. |
| `https://download.pytorch.org/whl/cu130` | kukkiri kiyo-v4 및 kiyo-ltx-v1.2. 두 프로젝트는 NVIDIA 추가 인덱스와 Torch-TensorRT 의존성도 선언한다. CUDA 런타임 DLL 복사는 Windows 전용이다. |
| 빈 값 | Kotoba-Whisper는 faster-whisper 경로를 사용한다. Linux에서는 CTranslate2에 필요한 cuBLAS를 `nvidia-cublas-cu12`로 함께 설치한다. NVIDIA RTX Video SDK는 Windows용 BYOB 항목으로 사용자가 확보한 SDK를 등록한다. Linux 검증 대상에서 제외한다. |

- [LaMa](../engines/watermark-lama/pyproject.toml)는 [uv.lock](../engines/watermark-lama/uv.lock)에 따라 `uv sync --frozen --no-install-project`로 설치한다. 잠금 파일이 없는 엔진은 `uv pip install`로 각 `pyproject.toml`의 의존성을 설치한다.
- [SeedVR2](../engines/sdk/seedvr2_runner.py)는 NumZ의 `inference_cli` 모듈이 필요하다. `HINOMO_SEEDVR2_DIR`에 체크아웃 경로를 지정할 수 있다. [ProPainterX](../engines/watermark-propainterx/entrypoint.py)는 `HINOMO_PROPAINTERX_DIR`에 신뢰할 수 있는 체크아웃을 지정한다. [FlashVSR+](../engines/upscale-flashvsr-plus/entrypoint.py)는 `flashvsr_plus` 모듈과 CUDA를 사용한다.
- 동의 후 설치한 PyTorch 엔진의 디렉터리에서 아래 명령으로 휠 버전과 CUDA 장치 접근을 확인한다. 실제 입력으로 추론을 별도 시험한다. SeedVR2, ProPainterX, FlashVSR+의 Linux 실측은 보류 중이다.

```sh
nvidia-smi
.venv/bin/python -c 'import torch; print(torch.__version__, torch.version.cuda); assert torch.cuda.is_available(); print(torch.cuda.get_device_name(0))'
```

[프로세스 감독기](../crates/runtime/src/supervisor.rs)는 `nvidia-smi`로 GPU 메모리를 조회하고 Unix 프로세스 그룹을 관리한다. 취소 후 자식 프로세스가 남지 않는지와 다음 작업에 필요한 가용 VRAM이 확보되는지 확인한다.

## FFmpeg와 NVENC

[미디어 처리 코드](../crates/media/src/lib.rs)와 [파이프라인](../crates/runtime/src/pipeline.rs)의 기본 무손실 FFV1 및 선택형 준무손실 HEVC NVENC 중간 산출물과 최종 인코더 `hevc_nvenc`, `av1_nvenc`, `h264_nvenc`를 검사한다. 저장소 루트에서 [왕복 테스트](../crates/media/tests/ffmpeg_roundtrip.rs)를 실행한다.

```sh
ffmpeg -version
ffprobe -version
ffmpeg -hide_banner -encoders | grep nvenc
cargo test -p hinomo-media --test ffmpeg_roundtrip -- --nocapture
```

도구가 없으면 테스트가 `SKIP`을 출력하고 반환한다. HEVC 왕복 테스트는 원본 보존, 프레임률과 오디오 패킷을 검사한다. AV1과 H.264는 실제 출력과 FFprobe 결과를 각각 확인한다.

## OS Keyring과 Secret Service

[런타임 의존성](../crates/runtime/Cargo.toml)은 Windows에서 `windows-native`, Linux에서 `linux-native`를 선택한다. Linux는 커널 키링(`linux-keyutils`)을 사용한다. **Secret Service 연동은 미구현**이다. 데스크톱의 Secret Service에 저장되거나 재로그인·재부팅 후에도 키가 유지된다고 가정하지 않는다.

[OsSecretStore](../crates/runtime/src/keyring.rs)는 `Hinomo Studio`와 식별자로 키를 저장·조회·삭제한다. 항목이 없으면 조회는 빈 값, 삭제는 성공으로 처리한다. 다른 저장소 오류는 호출자에게 전달한다. 테스트용 키로 앱 재시작과 세션 변경 후 조회 및 삭제를 확인하고, 실패 시 평문 설정이나 로그에 키가 남지 않는지 검사한다. [ADR 0008](adr/0008-privacy-keyring-and-ephemeral-previews.md)을 참조한다.

## 절전과 종료

[전원 제어](../crates/runtime/src/power.rs)는 Linux에서 절전에 `systemctl suspend`, 종료에 `systemctl poweroff`를 호출한다. 기본 설정은 비활성이며 예약 시 기본 유예는 60초다. 두 동작 모두 미실측이다.

전용 시험 장비에서 작업을 저장하고 큐와 모든 분기가 끝난 뒤 명시적으로 선택한 동작만 시험한다. 권한 거부와 절전 복귀 후 상태를 확인한다. 자동화의 통과 조건은 [M6 체크리스트](M6-RELEASE-CHECKLIST.md)를 따른다.
