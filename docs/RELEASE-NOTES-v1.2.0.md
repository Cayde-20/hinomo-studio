# Hinomo Studio v1.2.0

Hinomo Studio는 Windows 11 x64용 무설치 ZIP으로 제공됩니다. 모자이크 복원, 워터마크 제거, 업스케일링과 자막 생성·번역을 지원합니다. 한국어·영어·중국어 UI와 하드웨어 프리셋을 제공하며, 프라이빗 모드와 익명 복구 기능을 사용할 수 있습니다. 작업이 끝난 뒤 절전 모드로 전환하거나 시스템을 종료하도록 예약할 수도 있습니다.

## v1.2.0 주요 변경점 (v1.1.0 대비)

- 원클릭 설치 창에서 포터블 모드를 포함한 현재 데이터 폴더를 기준으로 기본 경로를 추천합니다. 설치 위치를 바꾸거나 기존 외부 폴더를 연결할 수 있습니다. 소스 경로는 환경변수, UI에 저장한 경로, 기본 관리 경로 순으로 적용합니다. 연결한 외부 소스 폴더는 앱이 자동으로 덮어쓰거나 삭제하지 않습니다.
- v1.0과 v1.1에서 만든 가상환경과 이전 형식의 설치 마커를 계속 읽을 수 있습니다. 향후 복원에 필요한 설치 정보를 기록할 수 있도록 v2 설치 마커 구조를 도입했습니다.
- SeedVR2 3B·7B와 ProPainterX를 원클릭으로 설치할 수 있습니다. ProPainterX는 비상업용 이용 조건에 동의한 뒤 설치해 주세요. 두 엔진의 소스는 고정 커밋의 ZIP으로 내려받고 소스와 가중치의 SHA-256을 검증합니다. kukkiri kiyo-v4와 kiyo-ltx-v12도 `main.zip` 대신 고정 커밋의 ZIP을 사용합니다.
- DiffuEraser는 실험적 기능으로 유지합니다. GUI에서 호환 모델 폴더를 지정하면 앱이 safetensors 가중치 등 준비 상태를 확인합니다. NVIDIA RTX Video SDK는 고급 옵션으로 분리했습니다. MPC-BE 등에서 실시간 업스케일링으로 재생할 때는 등록할 필요가 없습니다.
- 엔진 설정에 업스트림 오픈소스 업데이트 알림 칸을 추가했습니다. kukkiri, SeedVR2, ProPainterX, FlashVSR+의 새 커밋을 확인하고 변경 내역을 보거나 현재 검증 버전을 유지할 수 있습니다. 자동 조회에는 ETag와 24시간 캐시를 사용합니다. 프라이빗 모드로 전환하면 진행 중인 자동 조회와 해당 결과의 캐시 저장을 즉시 차단합니다. 수동 조회는 가능합니다.
- `zip` 등 새 런타임 의존성 8개를 포함해 Windows x64용 Rust 런타임 의존성 204개의 라이선스 고지를 `THIRD-PARTY-NOTICES.md`에 반영했습니다.

## 다운로드와 무결성 확인

최종 ZIP 크기는 7,437,756바이트이며 SHA-256은 `e8e9851613a50e6c2cc844823acb98c67e7188e0aa6653c61fa5b4d1d3c5fd7f`입니다.

- `HinomoStudio-v1.2.0-windows-x64-portable.zip`에는 실행 파일, 엔진 어댑터 11개, 공용 SDK 파일, README.md, README.ko.md, LICENSE, NOTICE, THIRD-PARTY-NOTICES.md가 포함되어 있습니다.
- `HinomoStudio-v1.2.0-windows-x64-portable.zip.sha256`에는 소문자로 표기한 SHA-256과 ZIP 파일명이 공백 두 칸으로 구분되어 있습니다.

두 파일을 같은 폴더에 저장하고 그 폴더에서 PowerShell을 열어 아래 명령을 실행해 주세요. 결과가 `True`이면 압축을 풀어 주세요.

```powershell
$zip = 'HinomoStudio-v1.2.0-windows-x64-portable.zip'
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
(Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -ceq "$hash  $zip"
```

## 실행과 데이터 저장

- Windows 11 x64, NVIDIA CUDA GPU와 드라이버, Microsoft Edge WebView2 Runtime을 준비해 주세요. 영상 출력에는 GPU와 FFmpeg의 NVENC 지원이 필요합니다.
- 쓰기 가능한 폴더에 ZIP 전체를 풀고 `hinomo-desktop.exe`를 실행해 주세요. FFmpeg가 없으면 자동 설치를 진행해 주세요. 엔진 설정에서 라이선스를 확인한 뒤 필요한 엔진만 설치해 주세요. 설치에는 인터넷 연결이 필요합니다. PATH에 `uv`가 없으면 설치 프로그램이 자동으로 내려받습니다.
- 기본 데이터 저장 위치는 `%LOCALAPPDATA%\HinomoStudio`입니다. 휴대용 모드를 사용하려면 앱을 실행하기 전에 실행 파일 옆에 `portable.txt`라는 빈 일반 파일을 만들어 주세요. 데이터는 같은 폴더의 `data/`에 저장됩니다. `HINOMO_DATA_DIR` 환경변수에 값이 있으면 두 설정보다 우선 적용됩니다.

앱은 `HINOMO_DATA_DIR`를 통해 엔진 프로세스에 데이터 디렉터리의 절대 경로를 전달합니다. Hugging Face와 Torch 같은 외부 Python 라이브러리는 자체 기본 캐시 디렉터리를 별도로 사용할 수 있습니다.

## 엔진별 추가 준비

- **SeedVR2 3B·7B** — 원클릭 설치 시 고정 커밋의 소스(Apache-2.0)를 `<data_dir>/sources/seedvr2/<commit>/`에 설치하고 SHA-256을 검증한 가중치를 `<data_dir>/models/upscale-seedvr2-3b/` 또는 `<data_dir>/models/upscale-seedvr2-7b/`에 저장합니다.
- **ProPainterX** — 비상업용 조건(S-Lab License 1.0)에 동의하면 고정 커밋의 소스를 `<data_dir>/sources/propainterx/<commit>/`에 설치하고 가중치 3종의 SHA-256을 검증해 `<data_dir>/models/watermark-propainterx/`에 저장합니다.
- **설치 위치** — 두 엔진 모두 설치 창이나 엔진 설정에서 기본 추천 경로를 변경하거나 기존 폴더를 연결할 수 있습니다. 소스 경로는 각각 `HINOMO_SEEDVR2_DIR`과 `HINOMO_PROPAINTERX_DIR` 환경변수가 UI에 저장한 경로보다 우선합니다.
- **DiffuEraser (실험적)** — 호환 Diffusers 모델을 직접 준비해 주세요. `model_index.json`과 safetensors 가중치를 포함한 폴더를 `<data_dir>/models/watermark-diffueraser/`에 두거나 GUI에서 모델 폴더를 선택합니다.
- **NVIDIA RTX Video SDK (BYOB, 고급 옵션)** — MPC-BE 등에서 실시간 업스케일링으로 재생할 때는 필요 없습니다. 파일을 재인코딩할 때만 선택적으로 등록해 주세요.
- **업스트림 업데이트 알림** — 엔진 설정에서 kukkiri, SeedVR2, ProPainterX, FlashVSR+의 새 커밋을 확인하고 변경 내역 링크를 열거나 현재 검증 버전을 유지할 수 있습니다. 프라이빗 모드에서는 자동 조회를 차단하고 수동 조회만 허용합니다.

## 검증 범위

빌드 직후와 압축 해제 후에 실행 파일을 검사했습니다. 사용자 경로, 로컬 계정명, 저장소·워크트리 경로는 두 검사 모두 ASCII 0건, UTF-16LE 0건이었습니다. ZIP에 포함된 33개 파일이 허용 목록과 일치했습니다. ZIP의 SHA-256과 `.sha256` 파일을 대조하고, ZIP 안의 `README.md`와 `README.ko.md`가 저장소의 최종본과 바이트 단위로 일치하는지 확인했습니다.

이번 릴리스의 자동화 검사에서는 Node 26건, Python 19건, Rust 246건이 통과했으며 실패는 0건입니다. Rust 통합 테스트 `m2_e2e_real_lama`에 있는 `m2_wave3_real_lama_cuda_vertical_e2e` 1건은 검사에서 제외했습니다. Rust 포맷 검사, Clippy, 프론트엔드 빌드와 Rust 릴리스 빌드를 통과했습니다. Windows 런타임 고지 검사에서 누락과 초과 항목은 각각 0건이었습니다. Astryx doctor는 통과 27건, 경고 1건, 실패 0건, 정보 10건을 기록했습니다.

이번 패키징에서는 GUI 실행, 실제 모델을 사용한 종단 간 처리와 Linux CUDA 실행을 별도로 확인하지 않았습니다.

## 라이선스

코어와 자체 어댑터는 Apache-2.0으로 배포합니다. 필요할 때 설치하는 엔진과 가중치에는 각각의 이용 조건이 적용됩니다. kukkiri에는 GPL-3.0-only와 Apache-2.0 조건이 모두 적용되며 ProPainterX는 비상업용으로만 사용할 수 있습니다. NVIDIA RTX Video SDK는 직접 확보해 등록해 주세요. 자세한 조건은 ZIP의 `LICENSE`, `NOTICE`와 `THIRD-PARTY-NOTICES.md`에서 확인할 수 있습니다.
