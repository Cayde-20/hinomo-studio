# Hinomo Studio v1.1.0

Hinomo Studio는 Windows 11 x64용 무설치 ZIP으로 제공됩니다. 모자이크 복원, 워터마크 제거, 업스케일링과 자막 생성·번역을 지원합니다. 한국어·영어·중국어 UI와 하드웨어 프리셋을 제공하며, 프라이빗 모드와 익명 복구 기능을 사용할 수 있습니다. 작업이 끝난 뒤 절전 모드로 전환하거나 시스템을 종료하도록 예약할 수도 있습니다.

## v1.1.0 주요 변경점 (v1.0.0 대비)

- 앱이 FFmpeg와 FFprobe를 자동으로 감지합니다. 두 도구가 준비되지 않았다면 상단 배너나 엔진 설정에서 **FFmpeg 자동 설치**를 눌러 주세요. 공식 `FFmpeg-Builds`의 Windows x64 LGPL ZIP을 내려받아 SHA-256을 검증한 뒤 두 실행 파일을 `<data_dir>/tools/ffmpeg/bin`에 설치합니다.
- 작업대에서 미디어 정보와 처리 단계 설정을 확인하기 쉽도록 화면을 정리했습니다. 엔진 설정에서는 원클릭 설치가 가능한 엔진과 추가 준비가 필요한 엔진을 구분해 표시합니다. 한국어·영어·중국어 안내 문구도 다듬었습니다.
- 미디어 도구 탐색을 개선하고 프라이빗 작업 폴더의 링크 검사를 강화했습니다. 스케줄러는 FFprobe로 영상을 확인할 수 없을 때 작업 재개를 차단하고 점검할 항목을 안내합니다.
- README의 스크린샷에 RTX 5070 Ti에서 `watermark-lama`로 워터마크를 제거하고 `upscale-tspan`으로 2배 확대한 실제 결과 프레임을 반영했습니다. 분할 비교 화면에서 640×360 원본과 1280×720 결과를 함께 볼 수 있습니다.

## 다운로드와 무결성 확인

최종 ZIP 크기는 7,163,579바이트이며 SHA-256은 `19bb57fcaac21bc9419371792eb1a764ccc9a782fd8ad6d3c86f73aee73907ff`입니다.

- `HinomoStudio-v1.1.0-windows-x64-portable.zip`에는 실행 파일, 엔진 어댑터 11개, 공용 SDK 파일, README.md, README.ko.md, LICENSE, NOTICE, THIRD-PARTY-NOTICES.md가 포함되어 있습니다.
- `HinomoStudio-v1.1.0-windows-x64-portable.zip.sha256`에는 소문자로 표기한 SHA-256과 ZIP 파일명이 공백 두 칸으로 구분되어 있습니다.

두 파일을 같은 폴더에 저장하고 그 폴더에서 PowerShell을 열어 아래 명령을 실행해 주세요. 결과가 `True`이면 압축을 풀어 주세요.

```powershell
$zip = 'HinomoStudio-v1.1.0-windows-x64-portable.zip'
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
(Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -ceq "$hash  $zip"
```

## 실행과 데이터 저장

- Windows 11 x64, NVIDIA CUDA GPU와 드라이버, Microsoft Edge WebView2 Runtime을 준비해 주세요. 영상 출력에는 GPU와 FFmpeg의 NVENC 지원이 필요합니다.
- 쓰기 가능한 폴더에 ZIP 전체를 풀고 `hinomo-desktop.exe`를 실행해 주세요. FFmpeg가 없으면 자동 설치를 진행해 주세요. 엔진 설정에서 라이선스를 확인한 뒤 필요한 엔진만 설치해 주세요. 설치에는 인터넷 연결이 필요합니다. PATH에 `uv`가 없으면 설치 프로그램이 자동으로 내려받습니다.
- 기본 데이터 저장 위치는 `%LOCALAPPDATA%\HinomoStudio`입니다. 휴대용 모드를 사용하려면 앱을 실행하기 전에 실행 파일 옆에 `portable.txt`라는 빈 일반 파일을 만들어 주세요. 데이터는 같은 폴더의 `data/`에 저장됩니다. `HINOMO_DATA_DIR` 환경변수에 값이 있으면 두 설정보다 우선 적용됩니다.

앱은 `HINOMO_DATA_DIR`를 통해 엔진 프로세스에 데이터 디렉터리의 절대 경로를 전달합니다. Hugging Face와 Torch 같은 외부 Python 라이브러리는 자체 기본 캐시 디렉터리를 별도로 사용할 수 있습니다.

## 엔진별 추가 준비

- **ProPainterX** — `inference_propainter.py`가 있는 외부 ProPainterX 체크아웃 경로를 `HINOMO_PROPAINTERX_DIR`에 지정해 주세요.
- **SeedVR2 3B·7B** — Python에서 NumZ의 `inference_cli`를 불러올 수 있도록 `HINOMO_SEEDVR2_DIR`에 NumZ 체크아웃 경로를 지정해 주세요.
- **DiffuEraser** — 단계 설정에서 모델 가중치 디렉터리를 지정하거나 `<data_dir>/models/watermark-diffueraser/`에 가중치를 넣어 주세요. 해당 디렉터리에는 Diffusers 모델 파일과 `model_index.json`이 필요합니다.

## 검증 범위

빌드 직후와 압축 해제 후에 실행 파일을 검사했습니다. 사용자 홈 경로, 로컬 계정명, 저장소·워크트리 경로는 ASCII와 UTF-16LE 모두에서 0건으로 확인됐습니다. ZIP에 포함된 33개 파일은 모두 허용 목록과 일치했습니다.

이번 릴리스의 자동화 검사에서 Node 19건, Python 15건, Rust 233건이 통과했으며 실패는 0건입니다. Rust 실모델 검사 1건은 제외했습니다. Rust 포맷 검사와 Clippy, 프론트엔드 및 릴리스 빌드도 통과했습니다. Astryx doctor는 통과 27건, 경고 1건, 실패 0건, 정보 10건을 기록했습니다.

이번 패키징에서는 GUI를 다시 실행하지 않았습니다. `m2_e2e_real_lama` 실모델 검사와 Linux CUDA 실측은 이번 검증 범위에서 제외했습니다.

## 라이선스

코어와 자체 어댑터는 Apache-2.0으로 배포합니다. 필요할 때 설치하는 엔진과 가중치에는 각각의 이용 조건이 적용됩니다. kukkiri에는 GPL-3.0-only와 Apache-2.0 조건이 모두 적용되며 ProPainterX는 비상업용으로만 사용할 수 있습니다. NVIDIA RTX Video SDK는 직접 확보해 등록해 주세요. 자세한 조건은 ZIP의 `LICENSE`, `NOTICE`와 `THIRD-PARTY-NOTICES.md`에서 확인할 수 있습니다.
