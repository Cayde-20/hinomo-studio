"""Shared SeedVR2 (3B / 7B) IPC v1 runner. Callers must import hinomo_ipc first."""

import math
import os
import sys
from fractions import Fraction
from pathlib import Path

CODECS = {".mkv": "ffv1", ".mp4": "libx264"}
SCALES = (2, 4)
PRECISIONS = ("fp8", "bf16", "fp16")
ATTENTIONS = ("sdpa", "flash_attn")
COLOR_CORRECTIONS = ("lab", "none")
DEVICES = ("auto", "cuda", "cpu")
MIN_VAE_TILE = 128
PROGRESS_MESSAGE = "upscale batch"


class EngineFailure(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def _invalid(message):
    raise EngineFailure("INVALID_INPUT", message)


def parse_request(spec, defaults):
    params = spec["params"]
    source = Path(spec["source_media"])
    output = Path(spec["output_path"])
    if not source.is_file():
        _invalid("source media does not exist")
    if output.suffix.lower() not in CODECS:
        _invalid("output extension must be .mkv or .mp4")
    if output.exists():
        _invalid("output path already exists")

    scale = params.get("scale", defaults.get("scale", 2))
    if type(scale) is not int or scale not in SCALES:
        _invalid("params.scale must be 2 or 4")

    precision = params.get("precision", defaults.get("precision", "fp8"))
    if type(precision) is not str or precision not in PRECISIONS:
        _invalid("params.precision must be fp8, bf16 or fp16")

    attention = params.get("attention", defaults.get("attention", "sdpa"))
    if type(attention) is not str or attention not in ATTENTIONS:
        _invalid("params.attention must be sdpa or flash_attn")

    color_correction = params.get("color_correction", defaults.get("color_correction", "lab"))
    if type(color_correction) is not str or color_correction not in COLOR_CORRECTIONS:
        _invalid("params.color_correction must be lab or none")

    enc_tile = params.get("vae_encode_tile_size", defaults.get("vae_encode_tile_size", 512))
    if type(enc_tile) is not int or enc_tile < MIN_VAE_TILE:
        _invalid(f"params.vae_encode_tile_size must be an integer >= {MIN_VAE_TILE}")

    dec_tile = params.get("vae_decode_tile_size", defaults.get("vae_decode_tile_size", 512))
    if type(dec_tile) is not int or dec_tile < MIN_VAE_TILE:
        _invalid(f"params.vae_decode_tile_size must be an integer >= {MIN_VAE_TILE}")

    vae_overlap = params.get("vae_overlap", defaults.get("vae_overlap", 64))
    min_tile = min(enc_tile, dec_tile)
    if type(vae_overlap) is not int or vae_overlap < 0 or vae_overlap * 2 >= min_tile:
        _invalid("params.vae_overlap must satisfy 0 <= vae_overlap < min(encode_tile, decode_tile) / 2")

    batch_size = params.get("batch_size", defaults.get("batch_size", 5))
    if type(batch_size) is not int or batch_size < 1 or (batch_size - 1) % 4 != 0:
        _invalid("params.batch_size must satisfy 4n+1 (1, 5, 9, ...)")

    blocks_to_swap = params.get("blocks_to_swap", defaults.get("blocks_to_swap", 0))
    if type(blocks_to_swap) is not int or blocks_to_swap < 0:
        _invalid("params.blocks_to_swap must be a non-negative integer")

    device = params.get("device", "auto")
    if type(device) is not str or device not in DEVICES:
        _invalid("params.device must be auto, cuda or cpu")

    model_path = params.get("model_path")
    if model_path is not None:
        if type(model_path) is not str or not model_path.strip():
            _invalid("params.model_path must be a non-empty string when provided")
        model_path = Path(model_path)

    dry_run = params.get("dry_run_upscale", False)
    if type(dry_run) is not bool:
        _invalid("params.dry_run_upscale must be a boolean")

    return {
        "source": source,
        "output": output,
        "scale": scale,
        "precision": precision,
        "attention": attention,
        "color_correction": color_correction,
        "vae_encode_tile_size": enc_tile,
        "vae_decode_tile_size": dec_tile,
        "vae_overlap": vae_overlap,
        "batch_size": batch_size,
        "blocks_to_swap": blocks_to_swap,
        "device": device,
        "model_path": model_path,
        "dry_run": dry_run,
        "clip_range": spec.get("clip_range"),
    }


def is_out_of_memory(error):
    torch = sys.modules.get("torch")
    oom_type = getattr(getattr(torch, "cuda", None), "OutOfMemoryError", None)
    return isinstance(error, MemoryError) or (oom_type is not None and isinstance(error, oom_type))


def load_modules():
    try:
        import av
        import cv2
        import numpy
    except ImportError as error:
        raise EngineFailure("UNSUPPORTED", f"required Python package is missing: {error.name}") from error
    return av, cv2, numpy


def resolve_default_model_dir(variant):
    override = os.environ.get("HINOMO_DATA_DIR")
    if override:
        base = Path(override)
    elif os.name == "nt" and os.environ.get("LOCALAPPDATA"):
        base = Path(os.environ["LOCALAPPDATA"]) / "HinomoStudio"
    else:
        xdg = os.environ.get("XDG_DATA_HOME")
        if xdg:
            base = Path(xdg) / "hinomo-studio"
        else:
            base = Path.home() / ".local" / "share" / "hinomo-studio"
    return base / "models" / f"upscale-seedvr2-{variant}"


def apply_lab_color_correction(reference_rgb, target_rgb, cv2, numpy):
    ref_lab = cv2.cvtColor(reference_rgb, cv2.COLOR_RGB2LAB).astype(numpy.float32)
    tgt_lab = cv2.cvtColor(target_rgb, cv2.COLOR_RGB2LAB).astype(numpy.float32)
    ref_mean = ref_lab.mean(axis=(0, 1), keepdims=True)
    ref_std = numpy.maximum(ref_lab.std(axis=(0, 1), keepdims=True), 1e-4)
    tgt_mean = tgt_lab.mean(axis=(0, 1), keepdims=True)
    tgt_std = numpy.maximum(tgt_lab.std(axis=(0, 1), keepdims=True), 1e-4)
    corrected = (tgt_lab - tgt_mean) * (ref_std / tgt_std) + ref_mean
    corrected = numpy.clip(corrected + 0.5, 0, 255).astype(numpy.uint8)
    return cv2.cvtColor(corrected, cv2.COLOR_LAB2RGB)


def build_dry_run_batch_upscaler(request, cv2, numpy):
    scale = request["scale"]
    use_lab = request["color_correction"] == "lab"

    def upscale_batch(frames, session):
        out = []
        for frame_rgb in frames:
            if session.cancelled.is_set():
                return None
            h, w = frame_rgb.shape[:2]
            upscaled = cv2.resize(frame_rgb, (w * scale, h * scale), interpolation=cv2.INTER_CUBIC)
            if use_lab:
                upscaled = apply_lab_color_correction(frame_rgb, upscaled, cv2, numpy)
            out.append(upscaled)
        return out

    return upscale_batch


def build_seedvr2_batch_upscaler(variant, request, cv2, numpy):
    try:
        import torch
    except ImportError as error:
        raise EngineFailure("UNSUPPORTED", "torch is not installed in the Engine environment") from error

    cuda_available = torch.cuda.is_available()
    if request["device"] == "cuda" and not cuda_available:
        raise EngineFailure("UNSUPPORTED", "CUDA was requested but is not available")

    try:
        import diffusers  # noqa: F401
        import einops  # noqa: F401
        import gguf  # noqa: F401
        import peft  # noqa: F401
    except ImportError as error:
        raise EngineFailure("UNSUPPORTED", f"required SeedVR2 package is missing: {error.name}") from error

    model_dir = request["model_path"] or resolve_default_model_dir(variant)
    if not model_dir.exists():
        raise EngineFailure(
            "MODEL_MISSING",
            f"SeedVR2-{variant.upper()} model weights not found. Provide model_path or place weights in the default models directory.",
        )

    try:
        import seedvr2_videoupscaler  # noqa: F401
    except ImportError as error:
        raise EngineFailure(
            "MODEL_MISSING",
            f"NumZ SeedVR2 runtime package (seedvr2_videoupscaler) is not installed for SeedVR2-{variant.upper()}. Use dry-run mode or install the NumZ runtime and weights.",
        ) from error

    raise EngineFailure(
        "UNSUPPORTED",
        f"SeedVR2-{variant.upper()} real inference is not yet connected to the installed NumZ runtime entrypoint; use dry_run_upscale=true until provisioned.",
    )


def estimate_total(container, stream, rate, clip_range):
    if clip_range is not None:
        return max(1, math.ceil((clip_range["end_ms"] - clip_range["start_ms"]) / 1000.0 * float(rate)))
    if stream.frames:
        return stream.frames
    if stream.duration and stream.time_base:
        return max(1, math.ceil(float(stream.duration * stream.time_base * rate)))
    if container.duration:
        return max(1, math.ceil(container.duration / 1_000_000.0 * float(rate)))
    return 1


def encode_frames(session, variant, request, modules, upscaler_factory):
    av, _, _ = modules
    output = request["output"]
    codec = CODECS[output.suffix.lower()]
    clip = request["clip_range"]
    scale = request["scale"]
    batch_size = request["batch_size"]
    start_seconds = clip["start_ms"] / 1000.0 if clip else 0.0
    end_seconds = clip["end_ms"] / 1000.0 if clip else math.inf

    try:
        source = av.open(str(request["source"]))
    except (av.error.FFmpegError, OSError) as error:
        raise EngineFailure("INVALID_INPUT", "source media cannot be opened") from error

    with source:
        if not source.streams.video:
            _invalid("source media has no video stream")
        stream = source.streams.video[0]
        stream.codec_context.thread_type = "AUTO"
        rate = stream.average_rate or stream.guessed_rate
        if not rate:
            _invalid("source frame rate is unknown")
        total = estimate_total(source, stream, rate, clip)
        session.progress(
            0,
            total,
            f"loading seedvr2-{variant} (precision={request['precision']}, batch={batch_size}, swap={request['blocks_to_swap']})",
        )

        upscale_batch = upscaler_factory()
        in_width, in_height = stream.codec_context.width, stream.codec_context.height
        out_width, out_height = in_width * scale, in_height * scale
        if codec == "libx264":
            out_width -= out_width % 2
            out_height -= out_height % 2
        if clip:
            source.seek(clip["start_ms"] * 1000, backward=True)

        output.parent.mkdir(parents=True, exist_ok=True)
        with av.open(str(output), "w") as sink:
            video = sink.add_stream(codec, rate=rate)
            context = video.codec_context
            context.width, context.height = out_width, out_height
            if codec == "ffv1":
                context.pix_fmt = "bgr0"
                context.options = {"level": "3", "slicecrc": "1"}
            else:
                context.pix_fmt = "yuv420p"
                context.options = {"crf": "18", "preset": "medium"}
            time_base = Fraction(rate.denominator, rate.numerator)
            context.time_base = time_base

            done = 0
            batch_idx = 0
            buffer = []

            def flush_batch():
                nonlocal done, batch_idx
                if not buffer:
                    return True
                if session.cancelled.is_set():
                    return False
                batch_idx += 1
                results = upscale_batch(buffer, session)
                buffer.clear()
                if results is None or session.cancelled.is_set():
                    return False
                for upscaled in results:
                    if session.cancelled.is_set():
                        return False
                    clipped = upscaled[:out_height, :out_width]
                    frame = av.VideoFrame.from_ndarray(clipped, format="rgb24").reformat(format=context.pix_fmt)
                    frame.pts, frame.time_base = done, time_base
                    for packet in video.encode(frame):
                        sink.mux(packet)
                    done += 1
                session.progress(
                    done,
                    max(total, done),
                    f"{PROGRESS_MESSAGE} {batch_idx} (4n+1={batch_size}, tile={request['vae_encode_tile_size']}/{request['vae_decode_tile_size']}, swap={request['blocks_to_swap']})",
                )
                return True

            for decoded in source.decode(stream):
                moment = decoded.time if decoded.time is not None else start_seconds
                if moment < start_seconds:
                    continue
                if moment >= end_seconds:
                    break
                if session.cancelled.is_set():
                    return False
                buffer.append(decoded.to_ndarray(format="rgb24")[:in_height, :in_width].copy())
                if len(buffer) >= batch_size:
                    if not flush_batch():
                        return False
            if not flush_batch():
                return False
            if session.cancelled.is_set():
                return False
            if done == 0:
                _invalid("no frames fall inside the requested range")
            for packet in video.encode(None):
                sink.mux(packet)
        session.progress(done, done, f"upscale complete (seedvr2-{variant})")
    return True


def run(session, variant, request):
    modules = load_modules()
    _, cv2, numpy = modules
    if request["dry_run"]:
        factory = lambda: build_dry_run_batch_upscaler(request, cv2, numpy)
    else:
        factory = lambda: build_seedvr2_batch_upscaler(variant, request, cv2, numpy)
    finished = False
    try:
        finished = encode_frames(session, variant, request, modules, factory)
    finally:
        if not finished:
            request["output"].unlink(missing_ok=True)
    if not finished:
        session.emit("cancelled")
        return 0
    session.result(request["output"])
    return 0


def main(hinomo_ipc, variant, defaults):
    session = hinomo_ipc.EngineSession()
    try:
        spec = session.receive_run()
    except (EOFError, ValueError):
        return 2
    session.emit("ready")
    try:
        return run(session, variant, parse_request(spec, defaults))
    except EngineFailure as failure:
        session.error(failure.code, str(failure))
        return 1
    except Exception as error:
        if is_out_of_memory(error):
            torch = sys.modules.get("torch")
            if torch is not None and torch.cuda.is_available():
                torch.cuda.empty_cache()
            session.error("OOM", f"out of memory during SeedVR2-{variant.upper()} upscaling")
        elif type(error).__module__.startswith("av") and type(error).__name__ == "InvalidDataError":
            session.error("INVALID_INPUT", "source media is corrupt")
        else:
            session.error("ENGINE_CRASH", f"unexpected {type(error).__name__}")
        return 1
