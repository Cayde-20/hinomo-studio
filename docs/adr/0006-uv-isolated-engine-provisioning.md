# uv 기반 Engine별 격리 Python 런타임 자동 프로비저닝

v1에 포함되는 AI **Engine**들(ProPainterX, DiffuEraser, BasicVSR++, LTX-2.5, FlashVSR+, SeedVR2, Kotoba-Whisper, WhisperX)은 서로 충돌하는 PyTorch·CUDA·diffusers·mmcv 버전을 요구한다. Rust 코어는 `uv`를 자동 내장·호출해 각 **Engine** 전용 격리 가상환경(`.venv`)과 모델 가중치를 앱 데이터 디렉터리 아래 원클릭으로 설치·제거하며, 사용자의 전역 Python 환경을 오염시키지 않는다.

## Considered Options

- **Docker 컨테이너 기반 Engine 실행**: 환경 격리는 완벽하지만 Windows 일반 오픈소스 사용자의 Docker Desktop 및 NVIDIA Container Toolkit 설치 장벽이 지나치게 높아 기각했다.
- **단일 공유 Python venv / 수동 설치**: 의존성 버전 충돌이 필연적이고 일반 사용자 설치 이탈률이 높아 기각했다.

## Consequences

- 디스크에 **Engine**별 독립 가상환경이 생성되므로 `uv`의 전역 패키지 하드링크 캐시를 적극 활용해 중복 디스크 사용량을 최소화해야 한다.
- 각 **Engine** 어댑터는 고정된 락파일(lockfile)과 지원 CUDA/Python 버전을 선언해야 재현 가능한 설치가 보장된다.
