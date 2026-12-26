# Hinomo Studio v1.0.0

Windows 11 x64용 무설치 ZIP으로 배포한다. 모자이크 복원, 워터마크 제거, 업스케일링과 자막 생성·번역을 지원한다. 한국어·영어·중국어 UI, 하드웨어 프리셋, 프라이빗 모드와 익명 복구, 작업 완료 후 절전·종료 예약을 제공한다.

## 다운로드와 무결성 확인

최종 ZIP 크기는 7,048,271바이트이며 SHA-256은 `ccfd2327a60ef735e1969d4b00684c83a70c4d662e873680586117853e407794`이다.

- `HinomoStudio-v1.0.0-windows-x64-portable.zip`에는 실행 파일, 엔진 어댑터 11개, 공용 SDK 파일, README.md, README.ko.md, LICENSE, NOTICE, THIRD-PARTY-NOTICES.md가 포함된다.
- `HinomoStudio-v1.0.0-windows-x64-portable.zip.sha256`에는 소문자 SHA-256과 ZIP 파일명이 공백 두 칸으로 구분되어 있다.

두 파일을 같은 폴더에 저장하고 그 위치에서 PowerShell을 실행한다. 결과가 `True`이면 압축을 푼다.

```powershell
$zip = 'HinomoStudio-v1.0.0-windows-x64-portable.zip'
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
(Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -ceq "$hash  $zip"
```

## 실행과 데이터 저장

- Windows 11 x64, NVIDIA CUDA GPU와 드라이버, Microsoft Edge WebView2 Runtime을 준비한다. PATH에 `ffmpeg`와 `ffprobe`가 있어야 하며 영상 출력에는 NVENC가 필요하다.
- ZIP 전체를 쓰기 가능한 폴더에 풀고 `hinomo-desktop.exe`를 실행한다. 엔진 설정에서 라이선스를 확인하고 필요한 엔진만 설치한다. 인터넷 연결이 필요하며 PATH에 `uv`가 없으면 설치기가 자동으로 확보한다.
- 기본 데이터 위치는 `%LOCALAPPDATA%\HinomoStudio`다. 휴대용 모드로 쓰려면 실행 전에 실행 파일 옆에 빈 일반 파일 `portable.txt`를 만든다. 이때 데이터는 같은 폴더의 `data/`에 저장된다. 비어 있지 않은 `HINOMO_DATA_DIR` 환경변수가 두 설정보다 우선한다.

앱은 데이터 디렉터리의 절대 경로를 `HINOMO_DATA_DIR`로 엔진 프로세스에 전달하며, Hugging Face와 Torch 등 외부 Python 라이브러리는 자체 기본 캐시 디렉터리를 별도로 사용할 수 있다.

## 엔진별 추가 준비

- **ProPainterX** — `inference_propainter.py`가 있는 외부 ProPainterX 체크아웃 경로를 `HINOMO_PROPAINTERX_DIR`에 지정한다.
- **SeedVR2 3B·7B** — Python에서 NumZ의 `inference_cli`를 불러올 수 있도록 `HINOMO_SEEDVR2_DIR`에 NumZ 체크아웃 경로를 지정한다.
- **DiffuEraser** — 단계 설정에서 모델 가중치 디렉터리를 지정하거나 `<data_dir>/models/watermark-diffueraser/`에 배치한다. 해당 디렉터리에는 Diffusers 모델 파일과 `model_index.json`이 필요하다.

## 검증 범위

빌드 직후와 압축 해제 후 실행 파일에서 사용자 홈, 로컬 계정명과 저장소·워크트리 경로 검출은 ASCII와 UTF-16LE 모두 0건이었다. ZIP의 33개 파일이 허용 목록과 일치했다.

이번 릴리스의 자동화 검사에서 Node 19건, Python 15건, Rust 221건이 통과했다. 실패는 0건이고 Rust 실모델 검사 1건은 제외했다. Rust 포맷 검사와 Clippy, 프론트엔드 및 릴리스 빌드가 통과했다. 전체 빌드와 `-SkipFrontendBuild`에서 모두 실행한 Astryx doctor는 통과 27건, 경고 1건, 실패 0건, 정보 10건이었다.

Windows 11과 NVIDIA RTX 5070 Ti(16 GB)에서 직접 확인한 기존 GUI 기록은 다음과 같다.

1. 개발 서버 없이 단독 기동
2. 콘솔 창 미표시
3. KO/EN/ZH 전환, 도움말과 툴팁 표시, Dry-run 숨김
4. GPU 감지와 프리셋 전환
5. 미지원 엔진 숨김 및 라이선스 동의 안내
6. 영상 로드, 메타데이터 확인, 미리보기와 Split 비교
7. 짧은 클립 처리 후 출력 재생 및 원본 오디오 유지

다음 항목은 관련 자동화 테스트만 실행했으며 GUI 실사용 확인이 남아 있다.

8. 실행 중 GUI에서 취소
9. 프라이빗 모드의 전체 GUI 흐름
10. 완료 후 전원 제어의 GUI 카운트다운과 취소

이번 패키징에서는 GUI를 재실행하지 않았다. `#[ignore]`로 지정된 `m2_e2e_real_lama` 실모델 검사와 Linux CUDA 실측은 미완료다. Linux는 구조적 호환을 유지한다.

## 라이선스

코어와 자체 어댑터는 Apache-2.0으로 배포한다. 온디맨드 엔진과 가중치는 각 이용 조건을 따른다. kukkiri에는 GPL-3.0-only 및 Apache-2.0 조건이 적용되며 ProPainterX는 비상업용이다. NVIDIA RTX Video SDK는 사용자가 직접 확보해 등록한다. 자세한 조건은 ZIP의 `LICENSE`, `NOTICE`와 `THIRD-PARTY-NOTICES.md`를 확인한다.
