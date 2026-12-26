# Hinomo Studio M6 공개 릴리스 체크리스트

GitHub 공개 후보의 커밋, OS, GPU, 드라이버, [Hardware Tier](../GLOSSARY.md), 실행 명령, 종료 코드와 결과를 기록한다. [M6 완료 기준](ARCHITECTURE.md)에 따라 필수 항목이 실패하거나 미확인 상태이면 공개를 보류한다. 아래 목록은 검증 절차이며 통과 기록은 별도로 남긴다.

## 공개 범위와 라이선스

- [ ] 공개 브랜치와 태그, 소스 아카이브, 첨부 파일에 [Apache-2.0 라이선스](../LICENSE)와 [제3자 고지](../THIRD-PARTY-NOTICES.md)가 포함되는지 확인한다. 코어와 자체 어댑터의 배포 범위를 [ADR 0001](adr/0001-open-source-plugin-licensing-boundary.md)과 대조한다.
- [ ] [카탈로그](../catalog/engines.toml)의 kukkiri 두 항목(GPL-3.0-only AND Apache-2.0), lada BasicVSR++(AGPL-3.0), ProPainterX(S-Lab License 1.0, 비상업 전용)를 별도 프로세스와 독립 환경으로 격리한다. 코어에 직접 링크하거나 기본 설치에 포함하지 않는다. 원본 코드와 가중치의 이용 조건을 각각 확인한다.
- [ ] [설치기](../crates/runtime/src/installer.rs)와 UI에서 라이선스, 최소 VRAM, 비상업 제한을 사전 표시하는지 확인한다. 사용자가 엔진을 선택하고 명시적으로 동의하기 전에는 설치·다운로드를 시작하지 않는다. 동의 거부와 취소를 시험한다.
- [ ] FlashVSR+와 NumZ SeedVR2의 Apache-2.0, Florence-2의 MIT 고지를 실제 채택 버전의 원문과 대조한다. OCR 백엔드와 LTX-2.x 가중치 등 별도 조건도 확인한다. 배포물에 모델 가중치, 독점 바이너리, 로컬 SDK, 가상환경이 없는지 검사한다.
- [ ] NVIDIA RTX Video SDK는 Windows에서 사용자 제공 경로와 동의를 받아 등록한다. 등록 해제 후 원본 SDK가 유지되는지 확인한다. Linux에서는 해당 연동을 실행할 수 없어야 한다.

## 개인정보와 시크릿

- [ ] 공개할 전체 Git 이력, 파일명, 문서, 테스트 데이터, 빌드 결과와 압축 해제한 첨부 파일을 검사한다. 개인 이름·홈 경로·이메일, API 키·토큰·개인 키, 실제 영상·자막·썸네일·로그·데이터베이스를 확인한다. 공개할 커밋의 작성자와 커미터 이메일도 검토한다.
- [ ] 아래 검색은 저장소 루트에서 실행한다. 파일명과 커밋 식별자만 출력한다. `git grep`의 종료 코드 0은 후보 발견, 1은 일치 없음이다. `git log`는 출력된 커밋을 검토한다. 이력과 바이너리는 별도 시크릿 검사로 보완한다. 민감한 값은 결과에 복사하지 않는다.

```sh
git grep -IlEi '([a-z]:[/\\]Users[/\\]|/home/|[[:alnum:]._%+-]+@[[:alnum:].-]+\.[[:alpha:]]{2,}|api[_-]?key|token|password|BEGIN .*PRIVATE KEY)' HEAD
git log --all --format=%H -G '([a-zA-Z]:[/\\]Users[/\\]|/home/|[[:alnum:]._%+-]+@[[:alnum:].-]+\.[[:alpha:]]{2,}|api[_-]?key|token|password|BEGIN .*PRIVATE KEY)'
```

- [ ] 실제 비밀이 발견되면 공개를 중단하고 해당 자격 증명을 폐기·교체한 뒤 공개 대상 전체를 다시 검사한다. 코드의 변수명 등 정상적인 일치는 검토 결과를 기록한다.
- [ ] [Private Mode](adr/0008-privacy-keyring-and-ephemeral-previews.md)에서 완료·취소·비정상 종료 후 재시작을 시험한다. 영속 DB, 이력, 로그와 썸네일에 원본 경로와 파일명이 남지 않는지, 정상 완료·취소 시 임시 파일이 정리되는지 확인한다. 원격 전송은 작업별 승인 전 차단하고 로컬 실패 시 자동 전환하지 않는다.

## 빌드와 자동화 검사

- [ ] 저장소 루트에서 다음 명령을 순서대로 실행한다. [데스크톱 빌드](../apps/desktop/package.json)는 TypeScript 검사와 Vite 빌드를 포함한다. [Astryx 지침](../apps/desktop/AGENTS.md)에 따라 생성된 `dist`를 검사한다. 각 명령이 성공하고 doctor가 통과해야 한다.

```sh
cd apps/desktop
npm ci
node --experimental-strip-types --test src/lib/__tests__/*.test.ts
npm run build
npx astryx doctor --built dist
cd ../..
python -m unittest discover -s engines/sdk -p "test_watermark_detect.py" -v
cargo fmt --all -- --check
cargo build --workspace --release --locked
cargo build -p hinomo-desktop --release --locked --features custom-protocol
cargo test --workspace --locked -- --nocapture
cargo clippy --workspace --all-targets --locked -- -D warnings
```

- [ ] 프론트엔드 빌드 후 위 `custom-protocol` 명령으로 만든 `target/release/hinomo-desktop.exe`를 개발 서버 없이 실행해 화면이 열리는지 확인한다.
- [ ] [Tauri 설정](../apps/desktop/src-tauri/tauri.conf.json)의 `bundle.active`는 `false`다. 설치 패키지를 공개할 경우 실제 패키지 생성과 설치·제거를 별도로 검증한다.
- [ ] `SKIP`과 `ignored`를 확인한다. FFmpeg·FFprobe를 PATH에 두고 `HINOMO_PYTHON`에 av, cv2, numpy가 설치된 Python 실행 파일을 지정해 [M2 통합 검사](../crates/runtime/tests/m2_pipeline_integration.rs)를 다시 실행한다. 실제 RTX GPU와 다운로드가 가능한 시험 환경에서 [LaMa 종단간 검사](../apps/desktop/src-tauri/tests/m2_e2e_real_lama.rs)를 별도로 실행한다.

```sh
cargo test -p hinomo-runtime --test m2_pipeline_integration -- --nocapture
cargo test -p hinomo-desktop --test m2_e2e_real_lama -- --ignored --nocapture
```

## 엔진 공개 상태

- [x] Wave 2 [엔진 설정](../apps/desktop/src/pages/EngineSettingsPage.tsx)은 기본적으로 진입점이 없는 일반 엔진을 숨긴다. BYOB는 별도 등록 대상으로 표시한다. [워크벤치](../apps/desktop/src/pages/WorkbenchPage.tsx)의 영상 단계 선택지에 lada BasicVSR++는 없다.
- [ ] 새 사용자 환경에서 기본 목록과 계획 항목 표시 전환, 미지원 엔진 선택 차단을 확인한다.
- [x] [데스크톱 런타임](../apps/desktop/src-tauri/src/runtime.rs)의 설치 대상에 [ProPainterX](../engines/watermark-propainterx/pyproject.toml)와 [FlashVSR+](../engines/upscale-flashvsr-plus/pyproject.toml)가 포함된다. lada BasicVSR++는 설치 프로젝트가 없다.
- [ ] 공개 엔진별 설치·실행·취소·제거와 [IPC 계약](IPC.md), 결과 파일을 검사한다. SeedVR2는 NumZ 실행기, FlashVSR+는 CUDA 파이프라인, ProPainterX는 외부 체크아웃과 [Florence-2/OCR 탐지](../engines/sdk/watermark_detect.py) 및 보호 영역을 연결했다. 실제 모델 추론과 성능은 별도 검증한다.

## 야간 큐와 전원 제어

- [ ] Windows 11에서 지원 등급별로 여러 작업을 야간에 연속 실행한다. 시작·종료 시간, 작업별 결과, VRAM 회복과 자식 프로세스 종료를 기록한다. 원본 해시, 출력 재생, 오디오와 자막을 확인한다.
- [ ] [스케줄러](../crates/runtime/src/scheduler.rs)에서 취소, 엔진 충돌, 메모리 부족, 원격 번역 지연을 시험한다. [OOM 완화 정책](adr/0007-lossless-checkpoints-and-vram-tier-oom-backoff.md)에 따라 완화 가능한 경우 한 번만 재시도하고, 실패해도 다음 작업이 진행되는지 확인한다.
- [ ] 일반 모드는 중단 후 검증된 Checkpoint에서 재개하고 최종 성공 시 임시 파일을 정리한다. Private Mode는 재시작 시 무효 세션을 삭제하고 유효한 파트 또는 최종 영상이 있는 세션만 익명으로 표시한다. FFprobe 실행 불가 또는 복합 작업 미완료 시 세션이 보존되고 복구가 차단되는지 확인한다. 병합 후 재시도 시 추론을 건너뛰고 원본 오디오가 보존되는지 확인한다. 사용자가 재개를 선택하면 kukkiri LTX가 완료된 파트를 건너뛰는지 확인한다. 재개 성공 또는 폐기 후 해당 세션이 삭제되고 원본은 유지되어야 한다.
- [ ] 전원 제어는 기본 비활성이다. 예약과 실행 직전에 전체 대기·실행 작업 및 미리보기·설치·제거 등 보호 작업이 없는지 확인한다. 유예 중 새 작업이 시작되면 예약이 취소되어야 한다. OS 권한 거부는 실패로 보고한다.
- [ ] 제출·재개한 현재 큐의 `tracked_job_ids`만 성공 판정에 사용한다. `only_if_all_succeeded=true`(기본값)이면 모두 `completed`여야 한다. 실패·취소·중단이 있으면 실행하지 않는다. 옵션을 끄면 실패·취소·중단 후에도 전체 활성 작업이 끝나면 예약할 수 있다. 이전 큐의 실패 이력은 새 큐를 차단하지 않는다.
- [ ] [IPC 완료 정책](IPC.md)에 따라 영상·자막·로컬 폴백과 출력 검증이 끝난 뒤 완료를 판정한다. 일반 작업의 완료 또는 취소 상태는 `cleanup_pending`과 함께 저장한다. 폴더 삭제 실패만으로 완료 상태나 완료 후 동작을 취소하지 않는다. 다음 시작에서 소유 경로 확인 후 삭제를 재시도한다.
- [x] [전원 제어](../crates/runtime/src/power.rs)와 [예약·취소 IPC](../apps/desktop/src-tauri/src/lib.rs)를 연결했다. 기본 동작은 비활성이며 예약 시 기본 유예는 60초다.
- [ ] 전용 시험 장비에서 카운트다운 취소와 큐 성공 후 절전 또는 종료가 한 번만 실행되는지 확인한다. 절전 복귀 후 상태와 중복 호출 여부를 검사한다.
- [ ] [Linux CUDA 호환성 가이드](LINUX-CUDA-COMPAT.md)에 따라 구조적 호환과 실측 결과를 구분해 공개한다. Linux 미실측 항목은 Windows의 통과 기록으로 대체하지 않는다.

## v1.0.0 후보 검증 기록

2026-12-26 기준 `feat/v0.1-portable-zip` 워크트리에서 기준 커밋 `9f29f7794fe9cf3cee891cf9225d03f246ca6218`에 후보 변경을 적용해 검사했다. 아래 결과는 상단 체크리스트의 미확인 항목을 대체하지 않는다.

| 실행 명령 | 종료 코드 | 결과 |
|---|---:|---|
| `npm.cmd ci` | 0 | 데스크톱 의존성 설치 |
| `node --experimental-strip-types --test src/lib/__tests__/*.test.ts` | 0 | 19건 통과, 실패·건너뜀 0건 |
| `python -m unittest discover -s engines/sdk -p "test_watermark_detect.py" -v` | 0 | 엔진 시험용 Python 가상환경에서 15건 통과 |
| `cargo fmt --all -- --check` | 0 | 포맷 검사 통과 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 | 경고 없이 통과 |
| `cargo test --workspace --locked` | 0 | `HINOMO_PYTHON`에 엔진 시험용 Python 지정, 단일 스레드로 221건 통과, 실패 0건, 제외 1건 |
| `powershell -ExecutionPolicy Bypass -File scripts/package-portable-zip.ps1` | 0 | LF 검사, 프론트엔드 및 `custom-protocol` 릴리스 빌드, ZIP 검증 통과 |

`powershell -ExecutionPolicy Bypass -File scripts/package-portable-zip.ps1 -SkipFrontendBuild`도 종료 코드 0으로 통과했다. 두 실행에서 Astryx doctor 결과는 통과 27건, 경고 1건, 실패 0건, 정보 10건이다. 경고는 PATH에서 찾은 Astryx 실행 파일에 관한 것이다. Vite는 500 kB 초과 번들 청크, Cargo는 실행 파일과 라이브러리의 PDB 파일명 충돌을 경고했다. PDB는 ZIP에 포함되지 않았다.

- `dist/release/HinomoStudio-v1.0.0-windows-x64-portable.zip`은 7,048,436바이트다. SHA-256은 `190585171abcf8b88e227c63076d2fd3baafa2914ae8bb681e29ab26f0135c16`이며 동봉한 `.sha256`과 일치한다.
- 빌드 직후, 스테이징 및 새 임시 폴더에 압축 해제한 실행 파일에서 사용자 홈, 계정명, 프로필 폴더명과 저장소·워크트리 절대 경로를 검사했다. ASCII와 UTF-16LE 모두 각 0건이다.
- 압축 해제본에서 실행 파일, 엔진 11개의 진입점과 프로젝트 파일, 공용 SDK 파일 4개, LaMa 잠금 파일, 문서 5개를 확인했다. 총 33개 파일이 허용 목록과 일치했고 테스트 파일, 캐시, 가상환경, 모델 가중치는 0건이다.
- 휴대용 모드의 TSPAN 경로 회귀 테스트에서 앱과 Python 엔진이 동일한 가중치 파일을 조회했다. Vite 독립 모듈 14개와 StyleX 내부 `styleq`의 고지를 대조하고 Tauri API의 `tslib` 허가문도 포함했다.
- 합성 입력으로 계정명과 프로필 폴더명을 ASCII 및 UTF-16LE 두 오프셋에서 각각 검사해 6건 모두 차단했다. 추적 목록과 임시 스테이징의 PDB 및 예상 외 파일, 필수 잠금 파일 누락도 차단했다.
- 홈 경로 검색에서는 이 문서의 검사 명령 예시가 검출됐다. 이메일 검색에서는 제3자 라이선스 원문의 저작자 연락처가 검출됐다. 시크릿 키워드 후보에는 코드 식별자와 테스트용 값이 포함됐다. 전체 Git 이력과 작성자 정보 검사는 별도 확인이 필요하다.

Windows 11과 NVIDIA RTX 5070 Ti(16 GB)에서 직접 확인한 기존 GUI 기록은 1~7번이다. 단독 기동, 콘솔 창 미표시, KO/EN/ZH·도움말·툴팁·Dry-run 숨김, GPU 감지와 프리셋 전환, 미지원 엔진 숨김과 라이선스 동의 안내, 영상 로드·메타데이터·미리보기 및 Split 비교, 짧은 클립 처리와 출력 재생·오디오 유지를 확인했다. 이번 패키징에서는 GUI를 다시 실행하지 않았다.

GUI 8~10번은 관련 자동화 검사만 수행했다. 실행 중 취소, 프라이빗 모드 전체 흐름, 완료 후 전원 제어 카운트다운과 취소는 GUI 미실측이다. `m2_e2e_real_lama` 실모델 검사, Linux CUDA 실측, 원격 GitHub 게시는 미완료다.
