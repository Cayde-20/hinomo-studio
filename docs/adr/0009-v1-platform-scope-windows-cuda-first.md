# v1 공식 지원 플랫폼 범위: Windows 11(NVIDIA CUDA) 우선 검증 및 Linux 호환 유지

v1에서는 NVIDIA CUDA 기반 **Engine** 생태계와 BYOB RTX Video SDK 수요가 집중된 Windows 11(NVIDIA CUDA)을 1차 공식 검증 대상으로 삼는다. 다만 경로 처리·프로세스 제어·`uv` 런타임 계층은 OS 종속성을 추상화해 Linux(NVIDIA CUDA) 호환 구조를 유지하며, macOS(Apple Silicon)와 AMD ROCm 지원은 v2 커뮤니티 확장 범위로 분리한다.

## Considered Options

- **Windows·Linux·macOS v1 동시 공식 검증**: 초기 도달 범위는 넓지만 CUDA 전용 커널·TensorRT·RTX SDK 대체 경로를 v1부터 모두 떠안아야 해 개발·CI 비용이 과도해져 기각했다.

## Consequences

- Windows 전용 기능(예: BYOB NVIDIA RTX Video SDK)은 플랫폼 가드 뒤의 선택 **Engine**으로 격리해 Linux 빌드와 테스트가 깨지지 않도록 유지한다.
