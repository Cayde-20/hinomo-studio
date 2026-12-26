# Third-Party Notices

Hinomo Studio의 코어 오케스트레이션 코드와 Engine 어댑터는 [Apache License 2.0](LICENSE)에 따라 배포한다.

외부 AI Engine은 별도 실행 환경과 독립 프로세스로 격리하며, 각 Engine의 코드·모델 가중치는 해당 원저작자의 라이선스 및 이용 조건을 따른다. 가중치는 라이선스 고지 후 사용자가 선택한 Engine에 한해 온디맨드로 다운로드한다. Engine별 라이선스 정보는 [M0 Risk Matrix](docs/M0-RISK-MATRIX.md)에 기록한다.

선택적 NVIDIA RTX Video SDK는 NVIDIA의 독점 라이선스를 따르며, 사용자가 직접 확보·설치한 SDK를 로컬에서 감지해 연동하는 BYOB 방식으로 제공한다. 본 저장소에는 외부 Engine의 모델 가중치나 독점 바이너리가 포함되지 않는다.

배포 경계는 [ADR 0001](docs/adr/0001-open-source-plugin-licensing-boundary.md)에 정의되어 있다.

## Wave 2 엔진 고지

[카탈로그](catalog/engines.toml)의 13개 항목을 기준으로 정리했다. 실행 어댑터의 포함 여부와 별개로 실제 배포 버전의 코드·가중치 원문, 저작권 표시 및 재배포 조건은 공개 전에 확인한다.

| 엔진 | 카탈로그 라이선스 및 이용 조건 | 연동 상태 |
|---|---|---|
| [watermark-lama](engines/watermark-lama/entrypoint.py) | Apache-2.0 | 실행 어댑터 포함 |
| [watermark-propainterx](engines/watermark-propainterx/entrypoint.py) | S-Lab License 1.0 | Zarxrax/ProPainterX. 비상업 전용, 동의 후 선택 설치. 외부 체크아웃 필요 |
| [watermark-diffueraser](engines/watermark-diffueraser/entrypoint.py) | Apache-2.0 | 실행 어댑터 포함 |
| [mosaic-kukkiri-kiyo-v4](engines/mosaic-kukkiri-kiyo-v4/entrypoint.py) | GPL-3.0-only AND Apache-2.0 | 실행 어댑터 포함 |
| [mosaic-kukkiri-kiyo-ltx-v12](engines/mosaic-kukkiri-kiyo-ltx-v12/entrypoint.py) | GPL-3.0-only AND Apache-2.0; weights: LTX-2.x Community License | 실행 어댑터 포함 |
| `mosaic-lada-basicvsrpp` | AGPL-3.0 | 계획 항목. 실행 어댑터 없음 |
| [upscale-tspan](engines/upscale-tspan/entrypoint.py) | MIT (spandrel); default weights: Apache-2.0 | 실행 어댑터 포함 |
| [upscale-flashvsr-plus](engines/upscale-flashvsr-plus/entrypoint.py) | Apache-2.0 | OpenImagingLab/FlashVSR_Plus CUDA 파이프라인 |
| [upscale-seedvr2-3b](engines/upscale-seedvr2-3b/entrypoint.py) | Apache-2.0 | NumZ 실행기 연결 |
| [upscale-seedvr2-7b](engines/upscale-seedvr2-7b/entrypoint.py) | Apache-2.0 | NumZ 실행기 연결 |
| `upscale-rtx-byob` | NVIDIA proprietary SDK license | Windows BYOB 등록 전용 |
| [stt-kotoba-whisper](engines/stt-kotoba-whisper/entrypoint.py) | MIT (faster-whisper); model terms apply | 실행 어댑터 포함 |
| [stt-whisperx](engines/stt-whisperx/entrypoint.py) | BSD-2-Clause; model terms apply | 실행 어댑터 포함 |

SeedVR2 3B·7B는 [공통 실행기](engines/sdk/seedvr2_runner.py)에서 NumZ의 ComfyUI-SeedVR2_VideoUpscaler를 호출한다. NumZ와 AInVFX 가중치 조건을 각각 확인한다.

ProPainterX의 [자동 탐지](engines/sdk/watermark_detect.py)는 Florence-2와 OCR을 지원한다. Florence-2의 MIT 표기는 M5 고지 기준이다. [의존성 선언](engines/watermark-propainterx/pyproject.toml)에 포함된 RapidOCR ONNX Runtime, 선택형 EasyOCR 및 탐지 모델 가중치는 채택 버전별로 고지를 확인한다.
