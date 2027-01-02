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


def parse_request(spec):
    request = video.parse_video_request(spec, {})
    quality = spec["params"].get("quality", "high")
    if type(quality) is not str or quality not in QUALITIES:
        video._invalid("params.quality must be one of " + ", ".join(QUALITIES))
    return {**request, "quality": quality, "color_correction": "none", "batch_size": 4}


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
            # The effect reuses its output buffer: .cpu() finishes the copy before the next run.
            rgb = output.clamp(0, 1).mul(255).round().byte().permute(1, 2, 0).contiguous()
            results.append(rgb.cpu().numpy())
        return results

    return upscale_batch


if __name__ == "__main__":
    raise SystemExit(video.run_engine(hinomo_ipc, ENGINE_ID, parse_request, prepare_model, build_upscaler))
