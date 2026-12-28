# 실GPU 검증과 벤치마크 제출

[공통 JSON Schema](verification-schema.json)는 CI, 미디어 시험 자료, 실GPU 실행에 같은 기록 형식을 사용한다. 각 시나리오의 실행 증거와 판정을 따로 남긴다.

## 실행 범위와 판정

| suite | category | 검증 범위 |
| --- | --- | --- |
| `ci` | `mock_integration` | 모의 엔진과 IPC, 큐, 오류 처리 계약을 검증한다. |
| `media_fixtures` | `media_verify` | 알려진 정상·손상 파일로 스트림, 디코딩, 동기화와 검은 화면을 검사한다. |
| `gpu_e2e` | `nvenc_hardware` | 실 하드웨어 인코더를 사용하는 Rust 테스트 22건을 하나의 시나리오로 검증한다. |
| `gpu_e2e` | `real_gpu_e2e` | 실제 모델을 설치하고 CUDA 연산, 추론, 출력 검사와 제거를 확인한다. |

- `passed`는 실제로 실행해 모든 필수 조건을 충족한 경우에만 기록한다. `real_gpu_e2e`는 CUDA 확인 증거도 필요하다.
- `failed`는 테스트 실패, 실행 오류 또는 명시된 기준 위반에 사용한다.
- `skipped`는 미실행, `ignored`, 사전 점검에 사용한다. `skip_reason`에 이유를 적는다.
- `inconclusive`는 실행을 시도했으나 로그 누락 등으로 판정할 수 없는 경우다. `notes`에 부족한 증거를 적는다.

모의 테스트 통과를 실GPU 결과에 합산하지 않는다. `summary.total`은 네 상태의 합과 `scenarios` 개수에 모두 일치해야 한다.

## NVENC와 LaMa 자동 검증

저장소 루트에서 Windows PowerShell 5.1 또는 PowerShell 7 이상을 사용한다. PowerShell 7에서는 아래 명령의 `powershell`을 `pwsh`로 바꾼다.

1. 환경을 점검한다. 이 단계에서는 모델 다운로드, 설치와 추론을 건너뛴다.

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts/run-gpu-verification.ps1 -DryRun
   ```

   Markdown의 `environment`와 `tools`에서 GPU, 드라이버, FFmpeg, FFprobe, Rust, Cargo, Python 정보를 확인한다. 조회할 수 없는 값은 `null`이다. JSON은 `status: "skipped"`, `skip_reason: "dry-run requested"`, `cuda_used: false`를 기록한다.

2. Git, Rust, `nvidia-smi`, NVENC 지원 FFmpeg와 FFprobe를 PATH에 준비한다. `HINOMO_PYTHON`에 `av`, `cv2`, `numpy`가 설치된 Python 3.12 실행 파일을 지정한다. [CI](../.github/workflows/ci.yml)의 `verify-core`에서 이관한 [테스트 목록](TEST-INVENTORY.md)을 확인하고 NVENC 검사를 실행한다.

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts/run-gpu-verification.ps1 -ListNvencTests
   powershell -ExecutionPolicy Bypass -File scripts/run-gpu-verification.ps1 -RunNvencSuite
   ```

   목록 조회는 파일을 만들지 않는다. NVENC 검사는 `HINOMO_STRICT_TESTS=1`을 설정하고 전체 이름을 `--exact`로 선택한다. Cargo 종료 코드 0, 건너뛰기 메시지 0건, `evidence.expected_tests`와 `evidence.passed_tests`의 이름과 개수 일치가 필요하다. 모의 모델과 실제 인코더를 사용하며 CUDA 추론을 측정하지 않으므로 `cuda_used`는 `false`다.

3. 다른 빌드와 겹치지 않게 LaMa를 단독 실행한다. CUDA와 NVENC를 사용할 수 있는 RTX GPU와 설치 파일을 내려받을 네트워크가 필요하다. [LaMa 테스트](../apps/desktop/src-tauri/tests/m2_e2e_real_lama.rs)는 임시 디렉터리의 `hinomo-m2-e2e`를 시작 시 재생성하므로 해당 위치에 보관할 파일이 없는지 확인한다.

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts/run-gpu-verification.ps1 -RunRealLama
   ```

   내부 명령은 `cargo test -p hinomo-desktop --locked --test m2_e2e_real_lama -- --ignored --nocapture`이다. 실행 모드는 한 번에 하나만 선택한다. 생략하면 환경만 점검한다. `workflow_dispatch`에서 `run_gpu_e2e=true`를 선택하면 `verify-real-gpu`가 NVENC를 먼저 실행한다. NVENC 단계가 실패하면 LaMa 단계는 건너뛰고 이미 생성된 보고서만 보관한다. 두 단계가 모두 실행되어 보고서를 생성한 경우에만 JSON과 Markdown 두 쌍이 보관된다.

4. 기본 출력 위치 `dist/verification`에서 실행별로 같은 UTC 시각의 `verification-<timestamp>.json`과 `verification-<timestamp>.md`를 확인한다. `-OutputDir`로 위치를 바꿀 수 있고 상대 경로는 저장소 루트 기준이다. `-KeepRawLog`를 지정하면 수집된 Cargo 로그를 마스킹해 같은 이름의 `.log`로 추가 저장한다.

   Cargo 종료 코드 0, 테스트 1건 통과, CUDA 확인, 설치·미리보기·작업·MP4·ROI·제거 증거가 모두 있어야 `passed`다. `CUDA check`의 `device`가 비어 있지 않고 `matmul_finite`가 불리언 `true`인 경우에만 `cuda_used`를 `true`로 기록한다. 실패와 판정 불가는 스크립트 종료 코드 1을 반환한다. 사전 점검의 종료 코드 0은 리포트 생성 성공을 뜻한다.

자동 검증은 1280×720 합성 영상으로 프라이빗 미리보기 3프레임과 일반 모드 90프레임 작업을 실행한다. 최종 MP4의 HEVC 영상, AAC 오디오와 관심 영역(ROI)의 픽셀 변화를 확인한다. `duration_sec`은 Cargo 실행 전체 시간이고 `evidence.full_job.duration_sec`은 작업 자체의 시간이다. `metrics.fps`는 처리 속도이며 `evidence.ffprobe`의 프레임률은 출력 영상 속성이다.

## VRAM 등급별 추가 시나리오

아래는 [엔진 카탈로그](../catalog/engines.toml)를 바탕으로 한 수동 시험 예시다. 등급은 GPU의 명목 용량을 뜻한다. 실제 총량과 여유 VRAM을 MiB로 기록하고 엔진별 최소 요구량을 확인한다. 각 열의 시험은 개별 시나리오로 기록한다.

| VRAM | 엔진 및 입력 해상도 | 장시간 처리 | 연속 큐 | 취소 | 프라이빗 모드 | 전원 제어 |
| --- | --- | --- | --- | --- | --- | --- |
| 8GB | LaMa, TSPAN 2× · 720p | LaMa 30분 | 3건 순차 실행 | 미리보기 중 취소 | 미리보기 임시 파일 확인 | 대기 작업 중 예약 차단 |
| 12GB | LaMa, FlashVSR+ · 1080p | LaMa 60분 | 두 엔진 교대로 4건 | 추론 중 취소 | 완료 후 이력 검사 | 유예 중 새 작업 제출 |
| 16GB | LaMa, SeedVR2 3B · 1080p | LaMa 90분 | 6건 중 1건 실패 | 인코딩 중 취소 | 취소 후 재시작 | 실패한 큐의 예약 차단 |
| 24GB+ | LaMa, SeedVR2 7B · 2160p | LaMa 120분 | 야간 10건 | 연속 큐 중간 작업 취소 | 비정상 종료 후 재시작 | 전용 장비에서 절전 및 복귀 |

- 장시간·연속 큐에서는 작업별 VRAM 변화, 원본 보존, 출력 재생과 오디오·자막을 확인한다. 메모리 부족 시 재시도 횟수와 다음 작업 진행 여부를 남긴다.
- 취소 후 자식 프로세스 종료와 임시 파일 정리를 확인한다. 프라이빗 모드에서는 이력, 로그, 썸네일에 원본 경로와 파일명이 남는지 검사한다.
- 전원 제어는 기본 비활성이다. 전용 시험 장비에서만 실행하고 예약·실행 직전의 활성 작업, 유예 중 취소와 중복 실행 여부를 확인한다. [릴리스 체크리스트](M6-RELEASE-CHECKLIST.md)의 야간 큐와 전원 제어 항목을 따른다.

## 외부 기여자 및 사용자 제출 양식

[verification-schema.json](verification-schema.json) Draft 2020-12에 맞춘 JSON을 제출한다. 자동 실행 결과는 생성된 JSON을 사용하고 수동 시험은 아래 항목을 채운다. Markdown은 선택 첨부 자료다.

| 항목 | 기록 방법 |
| --- | --- |
| 실행 식별 | `schema_version`은 `"1.0"`, `commit_sha`는 전체 Git HEAD SHA, `timestamp_utc`는 UTC 시각과 끝의 `Z`를 기록한다. `suite`는 실행 범위에 맞춘다. |
| 환경 | `environment`에 OS, GPU 이름·총 VRAM·드라이버 및 FFmpeg, Rust, Python 버전을 적는다. 확인할 수 없는 GPU·도구 값은 `null`로 둔다. |
| 시나리오 | `id`, `category`, `status`, `engine_id`, `model_version`, `cuda_used`, `duration_sec`, `skip_reason`, `notes`를 기록한다. 건너뛴 경우 외에는 `skip_reason`을 `null`로 둔다. 모델 버전을 알 수 없으면 `null`로 두고 확인된 가중치 식별자를 적는다. |
| 실행 조건 | `notes`에 입력 해상도·길이·프레임률, 엔진 옵션, 큐 크기, 취소 시점과 반복 횟수를 적는다. |
| 측정과 기준 | `metrics`에 실측치만 적는다. 미측정 항목은 생략한다. 합격 기준은 `thresholds`에 별도로 적는다. 예를 들어 `"metrics": {"fps": 12.4}`와 `"thresholds": {"fps": {"min": 10}}`을 구분한다. |
| 출력 검사 | `artifact_verification`에 `overall`과 `checks`를 넣는다. 출력 검사를 하지 않았다면 `null`로 둔다. |
| 집계 | `summary`의 `passed`, `failed`, `skipped`, `inconclusive`, `total`을 시나리오 목록과 대조한다. |

`DeepVerifyReport`에서 공개할 때는 `path`를 제외하고 `overall`과 각 검사 `status`를 `pass`, `warn`, `fail`, `inconclusive` 중 하나로 소문자 변환한다. `checks`의 각 항목에 `name`, `status`, `message`, `metrics`를 기록한다. 검사별 기준값은 `checks[].thresholds`로 옮긴다. `media_info`는 선택 항목이다.

제출 전 모든 문자열에서 계정명, 홈 디렉터리, 저장소 절대경로, 호스트명을 각각 `<USER>`, `<HOME>`, `<REPO>`, `<HOST>`로 바꾼다. 하네스는 저장 전에 이 값을 검사한다. 수동 작성 자료와 추가 로그는 원본 파일명, 다른 계정의 경로, 인증정보까지 확인한 뒤 공유한다.
