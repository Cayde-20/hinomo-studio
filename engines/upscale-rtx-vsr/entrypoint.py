"""NVIDIA RTX Video Super Resolution upscaler through nvidia-vfx (IPC v1)."""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sdk"))
import hinomo_ipc  # noqa: E402  (redirects fd 1 on import; must precede every native library)
import seedvr2_runner as video  # noqa: E402

ENGINE_ID = "upscale-rtx-vsr"
# nvvfx.VideoSuperRes.QualityLevel names in lowercase. highbitrate_* skips compression artifact removal.
QUALITIES = ("low", "medium", "high", "ultra",
             "highbitrate_low", "highbitrate_medium", "highbitrate_high", "highbitrate_ultra")
# Shares of red and blue in the luma of each matrix in video_color.MATRICES.
LUMA_WEIGHTS = {1: (0.2126, 0.0722), 4: (0.30, 0.11), 5: (0.299, 0.114), 7: (0.212, 0.087), 9: (0.2627, 0.0593)}


def parse_request(spec):
    request = video.parse_video_request(spec, {})
    quality = spec["params"].get("quality", "high")
    if type(quality) is not str or quality not in QUALITIES:
        video._invalid("params.quality must be one of " + ", ".join(QUALITIES))
    # An MP4 result is converted to NV12 on the GPU, which NVENC encodes without the processor.
    gpu_frames = request["output"].suffix.lower() == ".mp4" and not request["dry_run"]
    return {**request, "quality": quality, "color_correction": "none", "batch_size": 4, "gpu_frames": gpu_frames}


def to_nv12(rgb, matrix, torch):
    """Convert one 3xHxW RGB image in 0..1 to limited range NV12."""
    red, blue = LUMA_WEIGHTS[matrix]
    r, g, b = rgb.clamp(0, 1)
    luma = red * r + (1 - red - blue) * g + blue * b
    chroma = torch.stack(((b - luma) / (2 - 2 * blue), (r - luma) / (2 - 2 * red)))
    chroma = torch.nn.functional.avg_pool2d(chroma, 2)
    height, width = luma.shape
    rows = torch.cat((luma.mul(219).add(16), chroma.permute(1, 2, 0).reshape(height // 2, width).mul(224).add(128)))
    return rows.round().byte()


def prepare_model(session, request):
    return None  # The nvidia-vfx wheel contains the models.


def build_upscaler(request, modules, model):
    try:
        import torch
        import nvvfx
    except ImportError as error:
        raise video.EngineFailure("UNSUPPORTED", f"missing RTX VSR dependency: {error.name}") from error
    if not torch.cuda.is_available():
        raise video.EngineFailure("UNSUPPORTED", "RTX VSR requires an NVIDIA RTX GPU")

    effect = None

    def load(width, height):
        # RTX VSR renders any size, so the 2x/4x model scale and the Lanczos step are not needed.
        _, size = video.resolve_target(request["target"], width, height)
        try:
            loaded = nvvfx.VideoSuperRes(quality=nvvfx.QualityLevel[request["quality"].upper()])
            loaded.output_width, loaded.output_height = size
            loaded.load()
        except nvvfx.NvVFXError as error:
            if "memory" in str(error).lower():
                raise MemoryError(str(error)) from error
            raise video.EngineFailure("UNSUPPORTED", f"RTX VSR could not start: {error}") from error
        return loaded

    def upscale_batch(frames, session):
        nonlocal effect
        if effect is None:
            height, width = frames[0].shape[:2]
            effect = load(width, height)
        results = []
        for frame in frames:
            if session.cancelled.is_set():
                return None
            pixels = torch.from_numpy(frame).cuda().permute(2, 0, 1).float().div_(255).contiguous()
            output = torch.from_dlpack(effect.run(pixels).image)
            if request["gpu_frames"]:
                result = to_nv12(output, request["color"].matrix, torch)
            else:
                result = output.clamp(0, 1).mul(255).round().byte().permute(1, 2, 0).contiguous()
            # The effect reuses its output buffer: .cpu() finishes the copy before the next run.
            results.append(result.cpu().numpy())
        return results

    return upscale_batch


if __name__ == "__main__":
    raise SystemExit(video.run_engine(hinomo_ipc, ENGINE_ID, parse_request, prepare_model, build_upscaler))
