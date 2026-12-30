# Mac에서 DiffuEraser와 Diffusers 구분하기

**원본 DiffuEraser의 영상 추론은 아직 지원하지 않는다.** [기존 엔진](../engines/watermark-diffueraser/entrypoint.py)은 여러 장을 버퍼에 모은 뒤 각 프레임의 마스크 영역을 한 장씩 채운다. 프레임 사이에 움직임이나 잠재 표현을 전달하지 않는다. `chunk_frames`를 늘려도 이 동작은 같다. Mac 실험 경로를 실행하면 이 차이를 IPC 경고로 알린다.

## 원본을 실행하려면

- [공식 가중치](https://huggingface.co/lixiaowen/diffuEraser/tree/main)에는 `brushnet`과 `unet_main`이 있다. [원본 실행기](https://github.com/lixiaowen-xw/DiffuEraser/blob/master/run_diffueraser.py)는 ProPainter로 먼저 영상을 복원한다. [전용 파이프라인](https://github.com/lixiaowen-xw/DiffuEraser/blob/master/diffueraser/diffueraser.py)은 그 결과와 마스크, SD 1.5 구성 요소, 별도 VAE, PCM LoRA, BrushNet, 모션 UNet을 함께 사용한다. 입력 영상과 마스크, ProPainter 결과 각각에 최소 22프레임이 필요하다.
- 공개 코드의 [장치 선택 함수](https://github.com/lixiaowen-xw/DiffuEraser/blob/master/propainter/model/misc.py#L60-L71)는 MPS를 인식한다. 실제 이식에는 전용 모델 코드를 신뢰할 수 있는 버전으로 고정하고, [원본 의존성](https://github.com/lixiaowen-xw/DiffuEraser/blob/master/requirements.txt)과 현재 Mac 환경의 차이를 해소해야 한다. 예를 들어 [폐기된 torchvision 영상 읽기 API](https://docs.pytorch.org/vision/main/generated/torchvision.io.read_video.html)를 교체하고, [원본 가중치 구성](https://github.com/lixiaowen-xw/DiffuEraser#prepare-pretrained-models)의 `.pth`·`.bin`도 검증된 형식으로 별도 준비해야 한다.
- 이후 같은 프레임 수와 시간 정보를 유지하면서 ProPainter와 시간축 추론을 MPS에서 연속으로 실행하고, 취소·메모리 부족·비공개 작업 정리와 최종 영상까지 검증해야 한다. 원본 폴더를 현재 어댑터에 전달하면 `UNSUPPORTED`가 반환된다.

## 프레임별 이미지 인페인팅 실험

[Mac 로더](../engines/sdk/apple_diffueraser.py)는 `HINOMO_COMPUTE_BACKEND=apple_mps`일 때만 사용한다. [Stable Diffusion](https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-inpainting/blob/main/model_index.json)과 [SDXL](https://huggingface.co/diffusers/stable-diffusion-xl-1.0-inpainting-0.1/blob/main/model_index.json)의 내장 인페인팅 클래스만 허용한다. 링크는 모델 인덱스 형식의 예시다. 저장소 전체 파일이 그대로 허용된다는 의미는 아니다.

- `params.model_path`에 로컬 절대 경로를 지정한다. 생략하면 `$HINOMO_DATA_DIR/models/watermark-diffueraser`를 사용한다. 기본 데이터 폴더는 `~/Library/Application Support/io.hinomo.studio`다.
- `model_index.json`과 명시된 구성 요소별 폴더를 준비한다. UNet과 VAE에는 `diffusion_pytorch_model.safetensors`, 텍스트 인코더 등에는 `model.safetensors`가 필요하다. `.fp16.safetensors`도 인식한다. 심볼릭 링크, 외부 코드, 피클 가중치, 분할 인덱스와 외부 어댑터는 거부한다.
- 비공개 모드와 일반 모드 모두 [Hub 오프라인 설정](https://huggingface.co/docs/huggingface_hub/en/package_reference/environment_variables#hfhuboffline)을 적용한다. 자동 다운로드와 원격 코드 실행을 끄고, [MPS에서 FP16과 attention slicing](https://huggingface.co/docs/diffusers/en/optimization/mps)을 사용한다. `device`는 `auto` 또는 `mps`만 허용한다. CPU 폴백이 켜져 있거나 모델의 일부가 CPU에 남으면 중단한다. 중간 영상은 FFV1 MKV로 저장한다.

## 검증 범위

M4 Pro에서 환경 잠금과 의존성 54개를 확인하고 단위 검사 및 [오프라인 호환성 검사](../engines/watermark-diffueraser/macos-arm64/check_inpaint.py)를 실행했다. 호환성 검사는 임시 폴더에 작은 미학습 모델을 만든다. 고정 시드로 초기화한 9채널 UNet, CLIP 텍스트 인코더와 VAE를 safetensors로 저장한 뒤 앱의 Python 진입점을 통해 MPS에서 실행했다. 비공개 모드로 CPU 자동 전환을 끄고 128×128 FFV1 합성 영상 한 프레임을 처리했다. 중앙 64×64 마스크 안에서 4,096픽셀이 바뀌었고 바깥에서는 0픽셀이 바뀌었다.

이 결과는 연산 호환성과 마스크 경계 검사다. 학습된 SD·SDXL 가중치 및 공식 영상 모델의 추론, 앱 실행과 화질은 미검증 상태다. 마지막 명령은 Mac용 격리 환경에서 실행한다. 이미 보유한 호환 가중치를 검사할 때는 모델 폴더의 절대 경로를 마지막 인수로 줄 수 있다.

```sh
uv lock --check --offline --project engines/watermark-diffueraser/macos-arm64
python -B -m unittest discover -s engines/sdk -p 'test_apple_diffueraser.py'
uv run --project engines/watermark-diffueraser/macos-arm64 --frozen --no-install-project python -B engines/watermark-diffueraser/macos-arm64/check_inpaint.py
```
