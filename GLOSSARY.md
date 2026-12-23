# Hinomo Studio

오픈소스 배포를 목표로 하는 오프라인 영상 복원·워터마크 제거·업스케일·자막 번역 워크벤치의 도메인 용어집.

## Language

### Core Pipeline

**Source Media**:
처리를 위해 제출된 원본 영상 파일. **Source Media**는 엄격히 불변이며 어떠한 **Job**도 이를 수정하거나 덮어쓰지 않는다.
_Avoid_: Input file, raw video, original

**Clip Range**:
하나의 **Job**이 대상으로 삼는 **Source Media** 내부의 시작·종료 시간 구간. 생략하면 **Source Media** 전체를 처리한다.
_Avoid_: Segment, trim, slice, cut

**Job**:
하나의 **Source Media**(또는 그 **Clip Range**)를 대상으로 정해진 **Stage Order**의 **Stage**들을 실행해 **Output Artifact**를 생성하는 단일 종단간 처리 단위.
_Avoid_: Task, run, process, batch item

**Stage**:
**Job** 내부의 개별 처리 단계(워터마크 제거, 모자이크 복원, 업스케일링, 음성 인식, 자막 번역 등)로, 선택된 하나의 **Engine**이 실행한다.
_Avoid_: Step, phase, filter, pass

**Stage Order**:
하나의 **Job** 안에서 영상 **Stage**들이 실행되는 순서. 기본값은 워터마크 제거 → 모자이크 복원 → 업스케일링이며 사용자가 재정렬할 수 있다.
_Avoid_: Graph, flow, chain

**Engine**:
명시된 라이선스와 **Hardware Tier** 호환성 프로필 아래 특정 **Stage**를 수행하는 교체 가능한 실행 구현체.
_Avoid_: Model, backend, plugin, runner

**Checkpoint**:
하나의 **Stage**가 완료된 직후 보존되는 내구성 있는 중간 산출물. 중단된 **Job**이 완료된 단계를 반복하지 않고 재개할 수 있게 한다.
_Avoid_: Cache, temp file, snapshot

**Output Artifact**:
완료된 **Job**이 전용 출력 폴더에 기록하는 최종 사용자 산출물(복원 영상 파일, **Subtitle Track** 등).
_Avoid_: Result, export, rendered file

### Masking & Preview

**Mask Region**:
워터마크 제거 **Stage**에서 지워야 할 워터마크나 하드코딩 자막의 공간 영역. 수동 지정, **Mask Preset** 불러오기, 또는 자동 탐지로 정의한다.
_Avoid_: ROI, bounding box, overlay box

**Mask Preset**:
반복적으로 등장하는 영상 출처나 채널에 재사용하기 위해 이름을 붙여 저장한 **Mask Region** 묶음.
_Avoid_: Template, watermark profile, saved ROI

**Preview Sample**:
전체 **Job**을 실행하기 전에 전후 복원 품질을 스플릿 와이프로 검증하기 위해 즉석 처리하는 짧은 구간(1~5초) 산출물.
_Avoid_: Test render, quick clip, dry run

### Subtitles & Translation

**Subtitle Track**:
**Source Media**의 음성 인식과 선택적 번역으로 생성된 시간 동기화 자막 산출물로, 외부 파일·내부 소프트 트랙·이중 언어 트랙 형태로 출력된다.
_Avoid_: Captions, transcript, SRT

**Translation Profile**:
자막 번역에 사용할 제공자, 실행 위치(원격 또는 로컬), 폴백 우선순위를 정의한 이름 있는 설정.
_Avoid_: API config, translator, LLM setting

**Term Dictionary**:
하나의 **Job**이나 라이브러리 전반에서 고유명사와 반복 표현의 번역을 일관되게 유지하기 위해 제공하는 사용자 용어 사전.
_Avoid_: Prompt hint, vocabulary list, word map

### Hardware & Scheduling

**Hardware Tier**:
호스트 GPU의 가용 메모리에서 판별되는 성능 등급으로, 각 **Engine**의 안전한 기본 프리셋과 메모리 절감 옵션을 결정한다.
_Avoid_: GPU level, spec bucket, device profile

**Private Mode**:
완료 후 파일 경로·썸네일·실행 이력을 영구 기록에 남기지 않는 **Job** 실행 모드.
_Avoid_: Incognito, anonymous mode, no-log mode
