# M0 Risk Matrix & Blackwell Verification Report

조사 일시: 2026-12-22
최종 실측 반영: 2026-12-23
검증 환경: Windows 11, NVIDIA GeForce RTX 5070 Ti (16,303 MiB VRAM, Blackwell `sm_120`), NVIDIA Driver `621.01`, CUDA UMD `13.5`, AMD Ryzen 7 9800X3D, RAM 31.2 GB, C: 여유 818.5 GB, Python `3.12.10`, Rust `1.100.1`, Cargo `1.100.1`, FFmpeg(NVENC 지원), 독립 `uv 0.14.0` (임시 샌드박스 실행).
호스트 미설치 빌드 도구: `nvcc`, MSVC(`cl.exe`), `cmake`, `ninja`, 전역 `uv`.

## 1. 실측 검증 결과 (RTX 5070 Ti · Zero-Compile 확인)

| 검증 항목 | 결과 | 실측 근거 |
|---|---|---|
| 독립형 `uv 0.14.0` 부트스트랩 | 통과 | Windows 단일 바이너리 다운로드 및 Python 3.12 격리 `.venv` 생성 완료 |
| PyTorch Blackwell 휠 가용성 | 통과 | `cu128`(2.7.0–2.9.1), `cu130`(2.9–2.14.1), `cu132`(2.13–2.16.0) 모두 `cp312-win_amd64` 공식 휠 존재 |
| `venv-cu128` 설치 (`torch 2.7.1+cu128` 포함 71종) | 통과 | 의존성 해결 3.54초, 설치 5.76초, MSVC/`nvcc` 불필요 |
| Blackwell `sm_120` CUDA 커널 실행 | 통과 | `compute_capability=[12, 0]`, `arch_list`에 `sm_120` 포함; FP16·BF16·SDPA·`torchvision.ops.deform_conv2d` CUDA 실행 통과 (2,463.29 ms, 콜드 초기화 포함) |
| 핵심 라이브러리 임포트 | 통과 | `diffusers 0.43.0`, `peft 0.22.0`, `transformers 5.27.1`, `spandrel 0.4.2`, `gguf 0.19.0`, `av 19.1.0`, `faster-whisper 1.2.1`(`ctranslate2 4.9.4`), `simple-lama-inpainting 0.1.0`, `nvidia-ml-py 13.620.70` |
| FFmpeg `FFV1` 무손실 Checkpoint + NVENC | 통과 | 2초 1080p30 합성 영상 기준: `ffv1` 208 ms (8.4 MB), `hevc_nvenc` 501 ms (2.74 MB), `av1_nvenc` 602 ms (3.12 MB), 오디오 패스스루(`-c:a copy`) |
| NVML 서브프로세스 VRAM 회복 계측 | 설계 근거 확보 | 테스트 시점 외부 세션이 14.4–14.9 GB 점유 중 변동(+462 MB) 발생 → `cur_used <= base_used` 기준은 외부 앱 변동 시 실패함. **프로세스 트리 종료 확인 + `free_mb >= required_mb` + 제한 시간** 기준으로 확정 필요 |

## 2. 엔진별 의존성·라이선스·Windows 휠 해결 매트릭스

모든 7개 고위험 스택이 `uv pip compile --python-version 3.12 --python-platform x86_64-pc-windows-msvc` 드라이런을 **MSVC/`nvcc` 없이 100% 통과**했다.

| Engine (Stage) | 업스트림 원문 확인 라이선스 | PyTorch / 핵심 제약 | Windows cp312 드라이런 | 리스크 및 대응 |
|---|---|---|---|---|
| `LaMa` (`simple-lama-inpainting`) | Apache-2.0 | `torch 2.7.1+cu128`, 순수 휠 | 통과 (실제 설치 완료) | 낮음. M2 최초 수직 통합 1순위 |
| `ProPainterX` (`Zarxrax/ProPainterX`) | **S-Lab License 1.0 (비상업 전용)** | `torch 2.7.1+cu128`, `av`, `einops`, `scipy` | 통과 (34 pinned wheels) | 라이선스 주의: UI에 비상업 전용 배지 및 사용자 동의 후 선택 설치 |
| `DiffuEraser` (`lixiaowen-xw/DiffuEraser`) | Apache-2.0 | 원문 `torch==2.3.1` 핀(Blackwell 미지원) → `torch 2.7.1+cu128` + `diffusers==0.29.2`로 해결 | 통과 (37 pinned wheels) | 중상: `torch 2.7.1+cu128` 업그레이드 상태에서 실제 SD1.5/BrushNet 가중치 추론은 M4에서 최종 실측 필요 |
| `kukkiri` core (`BasicVSR++`/RF-DETR) | GPL-3.0-only AND Apache-2.0 | `torch>=2.14+cu132` 드라이런; `torch 2.14.0+cu130` 실추론, `rfdetr>=1.10`, `tensorrt>=10`, `PyNvVideoCodec>=2.0`, `mmcv` 없음 | 통과 (53 pinned wheels) | `cu128` 계열과 PyTorch 버전 정면 충돌 → `uv` 독립 `.venv` 필수(ADR 0006 입증). `kiyo-v4` 실추론 완료, Windows CUDA 런타임 DLL 복사 필요(§3) |
| `kukkiri` LTX (`LTX-2.5`) | 코드 GPL-3.0/Apache-2.0, 가중치 LTX-2.x Community License | `torch>=2.14+cu132`, `transformers==5.17.0`, `OpenImageIO`, `torchaudio --no-deps` 주의 | 통과 (62 pinned wheels) | 높음: 최소 8 GB VRAM, 32 GB RAM 권장(16 GB GPU), CPU 오프로딩 및 조건부 3패스 자동 분할. 공식 사양 확인(§3), 실추론은 M4 이월 |
| `lada` (`BasicVSR++`/YOLO) | AGPL-3.0 | `torch 2.7.1+cu128`, `ultralytics==8.4.4`, `mmengine==0.10.7`, `mmcv` 없음 | 통과 (47 pinned wheels) | 대안 백엔드로 확보. AGPL 프로세스 격리 유지 |
| `TSPAN` (`spandrel`) | MIT (`spandrel-extra-arches` 제외) | `torch 2.7.1+cu128`, 순수 휠 | 통과 (실제 설치 완료) | 낮음 |
| `FlashVSR+` (`OpenImagingLab/FlashVSR_Plus`) | Apache-2.0 | `torch>=2.5,<2.8` (`2.7.1+cu128` 부합), PyTorch SDPA 공식 폴백 | 통과 (30 pinned wheels) | 중간: 선택적 Triton/fused-attn 미설치 시 SDPA 폴백 성능은 M5에서 실측 |
| `SeedVR2` (`numz/ComfyUI-SeedVR2_VideoUpscaler`) | Apache-2.0 | 공식 저장소(`torch==2.3.0`) 대신 NumZ 포크(`diffusers>=0.33.1`, `peft>=0.17.0`, `gguf`) 채택 | 통과 (실제 설치 완료) | 3B FP8 실추론 및 `4n+1` 프레임 배치 검증 완료. 16 GB Tier의 VAE Tiling·배치·BlockSwap 기본값 확정(§3); 7B·GGUF 실측은 M4 이월 |
| `NVIDIA RTX Video SDK` | 독점 BYOB | 공식 포털 무료 다운로드, 저장소 미포함 | 해당 없음 (BYOB) | `THIRD-PARTY-NOTICES.md` 고지 및 로컬 경로 감지 어댑터로 격리 |
| `Kotoba-Whisper` (`faster-whisper`) | MIT | `ctranslate2 4.9.4` CUDA 12 프리빌트 휠 | 통과 (실제 설치 완료) | 낮음 |
| `WhisperX` | BSD-2-Clause | `torch 2.7.1+cu128`, `torchaudio 2.7.1+cu128`, `whisperx` | 통과 (115 pinned wheels) | 낮음. 화자 분리(`pyannote`) 대신 `silero-vad` 기본 사용해 HF 토큰 불필요 |

## 3. 엔진 실추론 및 공식 사양 확인 결과

### 3.1. SeedVR2 3B FP8 실추론 완료

RTX 5070 Ti 16 GB, 480p → 1920×1080, 25프레임(`4n+1`), 순수 PyTorch SDPA 조건에서 실측했다.

- 비튜닝(`tile=1024`, `batch=9`, `BlockSwap=12`): Phase 3 VAE Decode에서 16 GB를 초과해 Windows WDDM 공유 RAM 스왑 발생. 배치당 277초(30.81초/프레임).
- 튜닝(`tile=512`, `overlap=64`, `batch=5`, `BlockSwap=0`): 총 91.38초(콜드 웜업 포함), 정상 상태 **2.78초/프레임(0.36 fps)**.

| 처리 단계 | 정상 상태 소요 시간 | 피크 VRAM |
|---|---:|---:|
| Phase 1 VAE Encode | 0.64초/f | 3.55 GB |
| Phase 2 DiT 3B FP8 | 0.58초/f | 5.73 GB |
| Phase 3 VAE Decode | 1.53초/f | 4.97 GB |
| Phase 4 LAB 색보정 | 0.03초/f | 미측정 |

- NVML 전체 VRAM: 시작 2.82 GB → 피크 9.86 GB(**증가 +7.04 GB**) → 종료 직후 2.90 GB로 즉시 반환.
- 출력 `ffprobe` 검증 완료(1920×1080, 24fps, 25f, MP4 3.97 MB 표기, 실제 4,161,574 B).
- 16 GB Hardware Tier 기본 프리셋에는 `vae_encode_tile_size=512`, `vae_decode_tile_size=512`, `batch_size=5`, `blocks_to_swap=0` 고정이 필수다.

### 3.2. kukkiri `kiyo-v4` 실추론 완료

RTX 5070 Ti 16 GB, 1280×720 30fps, 300프레임(10초) 모자이크 클립, `torch 2.14.0+cu130` + `tensorrt-cu13 11.3` 환경에서 `kukkiri restore --model kiyo-v4 --sensitivity high`를 콜드·웜 각 1회 실행했다. 8초짜리 업스트림 `strawberry.mp4`의 중앙 모자이크 패널을 추출해 2초를 반복하고 정사각형 패널을 좌우 여백으로 720p에 맞췄다.

| 구분 | 전체 소요 시간 | 처리 속도 | NVML 전체 VRAM |
|---|---:|---:|---|
| 콜드(약 450 MB 가중치 다운로드 + 최초 TensorRT 엔진 빌드) | 222.06초 | 1.35 fps | 시작 4,422.41 MiB → 피크 7,830.71 MiB(약 7.83 GB), 증가 3,408.30 MiB(**+3.41 GB**) → 종료 직후 4,001.36 MiB |
| 웜(TRT 캐시 재사용) | **30.41초** | **9.87 fps**, 콜드 대비 7.3배 | 시작 3,977.67 MiB(약 3.98 GB) → 피크 7,747.51 MiB(약 7.75 GB), 증가 3,769.84 MiB(**+3.77 GB**) → 종료 직후 3,964.23 MiB(약 3.96 GB)로 즉시 반환 |

- 표의 GB 수치는 NVML MiB 원자료를 천 단위로 환산해 표기한 보고값이다. GPU 전체 VRAM을 50ms 간격으로 측정했으며 외부 프로세스 사용량도 포함된다.
- 웜의 순수 복원 구간은 Kukkiri 자체 로그 기준 약 6초(약 50 fps)였다. 전체 시간에는 초기화 및 사전 모자이크 검사 등이 포함된다.
- 콜드·웜 모두 종료 코드 0, `ffprobe` 검증 완료(1280×720, 30fps, 300f, 10초, 2,310,749 B H.264 MP4). 두 출력의 SHA-256 `b521f5ed55311717e61c6c4bfc9dac4f63e6a829f0fbace974f147a4461145c4` 완전 일치.
- Windows 설치기에서는 `nvidia-cuda-runtime-cu12`의 `cudart64_12.dll`을 `site-packages\PyNvVideoCodec\`에 복사하는 단계가 필수다.

### 3.3. kukkiri `kiyo-ltx-v1.2` (LTX-2.5 하이브리드) 공식 사양 확인

- 첫 다운로드 약 17 GB. 최소 8 GB VRAM, 가용 VRAM 7.5 GB 미만 시 중단하도록 M4 실행 가드를 적용한다.
- Windows의 16 GB GPU + 32 GB RAM 구성은 공식 권장 사양에 부합하며, VRAM 절약을 위해 3패스 자동 분할을 지원한다. RAM 36 GB 이하 Windows에서는 GPU 15 GB 미만(1080p 초과 영상에서는 20 GB 미만)에서 자동 분할하고, 단일 패스에서 OOM 발생 시에도 3패스로 전환한다. 따라서 16 GB GPU + 32 GB RAM에서 1080p 초과 영상은 자동 분할 대상이다.
- 가중치는 LTX-2.x Community License 적용. 공개하는 출력물은 AI 생성 고지가 권장된다.
- 출처: [kukkiri 공식 모델 문서](https://github.com/treehog2/kukkiri/blob/main/docs/kiyo-ltx.md), [Windows 안내](https://github.com/treehog2/kukkiri/blob/main/docs/windows.md). 사양 확인을 완료했으며 실제 추론은 M4에서 수행한다.

## 4. 미검증 항목 (다음 단계 이월)

- 테스트 시점 외부 세션이 VRAM 14.4–14.9 GB를 점유 중이어서(여유 1.08 GB) `LaMa` 720p 실추론과 `faster-whisper` CUDA 실추론은 안전 가드에 의해 건너뛰었다(VRAM 여유 확보 시 또는 M2/M3b 진입 시 즉시 실측).
- DiffuEraser·SeedVR2 7B 및 GGUF 변형·FlashVSR+·`kiyo-ltx-v1.2`의 가중치 다운로드 및 종단간 추론 속도/피크 VRAM 실측은 각 엔진 통합 마일스톤(M4·M5) 착수 전 별도 실측 게이트로 이월한다.
- Linux(CUDA) 환경 실측은 ADR 0009에 따라 Windows 11 1차 검증 이후 호환성 점검(M6)에서 수행한다.
