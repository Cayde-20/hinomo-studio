# Hinomo Studio v1.0.0

Hinomo Studio는 Windows 11 x64용 무설치 ZIP으로 제공됩니다. 모자이크 복원, 워터마크 제거, 업스케일링과 자막 생성·번역을 지원합니다. 한국어·영어·중국어 UI와 하드웨어 프리셋을 제공하며, 프라이빗 모드와 익명 복구 기능을 사용할 수 있습니다. 작업이 끝난 뒤 절전 모드로 전환하거나 시스템을 종료하도록 예약할 수도 있습니다.

## 다운로드와 무결성 확인

최종 ZIP 크기는 7,163,235바이트이며 SHA-256은 `487d55a5f1f93602506892d249195b158ddc8d6455b714fe513e50ae1b115411`입니다.

- `HinomoStudio-v1.0.0-windows-x64-portable.zip`에는 실행 파일, 엔진 어댑터 11개, 공용 SDK 파일, README.md, README.ko.md, LICENSE, NOTICE, THIRD-PARTY-NOTICES.md가 포함되어 있습니다.
- `HinomoStudio-v1.0.0-windows-x64-portable.zip.sha256`에는 소문자로 표기한 SHA-256과 ZIP 파일명이 공백 두 칸으로 구분되어 있습니다.

두 파일을 같은 폴더에 저장하고 그 폴더에서 PowerShell을 열어 아래 명령을 실행해 주세요. 결과가 `True`이면 압축을 풀어 주세요.

```powershell
$zip = 'HinomoStudio-v1.0.0-windows-x64-portable.zip'
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
(Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -ceq "$hash  $zip"
```

## 실행과 데이터 저장

- Windows 11 x64, NVIDIA CUDA GPU와 드라이버, Microsoft Edge WebView2 Runtime을 준비해 주세요. 영상 출력에는 NVENC가 필요합니다.
- 쓰기 가능한 폴더에 ZIP 전체를 풀고 `hinomo-desktop.exe`를 실행해 주세요. 엔진 설정에서 라이선스를 확인한 뒤 필요한 엔진만 설치해 주세요. 설치에는 인터넷 연결이 필요합니다. PATH에 `uv`가 없으면 설치 프로그램이 자동으로 내려받습니다.
- FFmpeg가 없으면 상단 배너나 엔진 설정에서 **FFmpeg 자동 설치**를 한 번 누르세요. 앱에서 체크섬을 검증한 뒤 `ffmpeg.exe`와 `ffprobe.exe`를 `<data_dir>/tools/ffmpeg/bin`에 설치합니다.
- 기본 데이터 저장 위치는 `%LOCALAPPDATA%\HinomoStudio`입니다. 휴대용 모드를 사용하려면 앱을 실행하기 전에 실행 파일 옆에 `portable.txt`라는 빈 일반 파일을 만들어 주세요. 데이터는 같은 폴더의 `data/`에 저장됩니다. `HINOMO_DATA_DIR` 환경변수에 값이 있으면 두 설정보다 우선 적용됩니다.

앱은 `HINOMO_DATA_DIR`를 통해 엔진 프로세스에 데이터 디렉터리의 절대 경로를 전달합니다. Hugging Face와 Torch 같은 외부 Python 라이브러리는 자체 기본 캐시 디렉터리를 별도로 사용할 수 있습니다.

## 엔진별 추가 준비

- **ProPainterX** — `inference_propainter.py`가 있는 외부 ProPainterX 체크아웃 경로를 `HINOMO_PROPAINTERX_DIR`에 지정해 주세요.
- **SeedVR2 3B·7B** — Python에서 NumZ의 `inference_cli`를 불러올 수 있도록 `HINOMO_SEEDVR2_DIR`에 NumZ 체크아웃 경로를 지정해 주세요.
- **DiffuEraser** — 단계 설정에서 모델 가중치 디렉터리를 지정하거나 `<data_dir>/models/watermark-diffueraser/`에 가중치를 넣어 주세요. 해당 디렉터리에는 Diffusers 모델 파일과 `model_index.json`이 필요합니다.

## 검증 범위

빌드 직후와 압축 해제 후에 실행 파일을 검사했습니다. 사용자 홈 경로, 로컬 계정명, 저장소·워크트리 경로는 ASCII와 UTF-16LE 모두에서 0건으로 확인됐습니다. ZIP에 포함된 33개 파일은 모두 허용 목록과 일치했습니다.

Node 19건, Python 15건, Rust 233건이 통과했고 실패는 0건입니다. Rust 실모델 테스트 1건은 `#[ignore]` 설정에 따라 실행하지 않았습니다. Rust 포맷 검사와 Clippy, 프론트엔드 및 릴리스 빌드도 통과했습니다. 이번 패키징에서 Astryx doctor는 통과 27건, 경고 1건, 실패 0건, 정보 10건을 기록했습니다.

Windows 11과 NVIDIA RTX 5070 Ti(16 GB) 환경에서 이전에 GUI로 직접 확인한 항목은 다음과 같습니다.

1. 개발 서버 없이 단독 기동
2. 콘솔 창 미표시
3. KO/EN/ZH 전환, 도움말과 툴팁 표시, Dry-run 숨김
4. GPU 감지와 프리셋 전환
5. 미지원 엔진 숨김 및 라이선스 동의 안내
6. 영상 로드, 메타데이터 확인, 미리보기와 Split 비교
7. 짧은 클립 처리 후 출력 재생 및 원본 오디오 유지

다음 항목은 관련 자동화 테스트만 진행했으며, GUI에서 직접 확인하는 작업은 남아 있습니다.

8. 실행 중 GUI에서 취소
9. 프라이빗 모드의 전체 GUI 흐름
10. 완료 후 전원 제어의 GUI 카운트다운과 취소

이번 패키징 과정에서는 GUI를 다시 실행하지 않았습니다. `#[ignore]`로 지정된 `m2_e2e_real_lama` 실모델 검사와 Linux CUDA 실측은 아직 완료하지 못했습니다. Linux와의 구조적 호환성은 유지하고 있습니다.

## 라이선스

코어와 자체 어댑터는 Apache-2.0으로 배포합니다. 필요할 때 설치하는 엔진과 가중치에는 각각의 이용 조건이 적용됩니다. kukkiri에는 GPL-3.0-only와 Apache-2.0 조건이 모두 적용되며 ProPainterX는 비상업용으로만 사용할 수 있습니다. NVIDIA RTX Video SDK는 직접 확보해 등록해 주세요. 자세한 조건은 ZIP의 `LICENSE`, `NOTICE`와 `THIRD-PARTY-NOTICES.md`에서 확인할 수 있습니다.
