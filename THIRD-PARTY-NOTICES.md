# Third-Party Notices

Hinomo Studio의 코어 오케스트레이션 코드와 Engine 어댑터는 [Apache License 2.0](LICENSE)에 따라 배포한다.

외부 AI Engine은 별도 실행 환경과 독립 프로세스로 격리하며, 각 Engine의 코드·모델 가중치는 해당 원저작자의 라이선스 및 이용 조건을 따른다. 가중치는 라이선스 고지 후 사용자가 선택한 Engine에 한해 온디맨드로 다운로드한다. Engine별 라이선스 정보는 [M0 Risk Matrix](docs/M0-RISK-MATRIX.md)에 기록한다.

선택적 NVIDIA RTX Video SDK는 NVIDIA의 독점 라이선스를 따르며, 사용자가 직접 확보·설치한 SDK를 로컬에서 감지해 연동하는 BYOB 방식으로 제공한다. 본 저장소에는 외부 Engine의 모델 가중치나 독점 바이너리가 포함되지 않는다.

배포 경계는 [ADR 0001](docs/adr/0001-open-source-plugin-licensing-boundary.md)에 정의되어 있다.
