"""IPC v1. Opt-in non-commercial ProPainterX (S-Lab License 1.0).

HINOMO_PROPAINTERX_DIR points to a trusted Zarxrax/ProPainterX checkout.
model_path selects a weights directory or its parent, never executable code.
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sdk"))
import hinomo_ipc

import math
import os
import subprocess
import tempfile
from fractions import Fraction
from itertools import islice

import watermark_detect as wm
from watermark_detect import EngineFailure, require

WEIGHTS = ("ProPainter.pth", "raft-things.pth", "recurrent_flow_completion.pth")
CODECS = {".mkv": "ffv1", ".mp4": "libx264rgb"}


def parse_request(spec):
    source, output = Path(spec["source_media"]), Path(spec["output_path"])
    require(source.is_file() and not output.exists() and output.suffix.lower() in CODECS, "media paths")
    p = spec["params"].copy()
    for key, default in (("fp16", True), ("allow_download", True), ("dry_run_inpaint", False)):
        require(type(p.setdefault(key, default)) is bool, key)
    for key, default, minimum in (("neighbor_length", 10, 2), ("ref_stride", 10, 1),
                                  ("subvideo_length", 80, 2), ("raft_iter", 20, 1),
                                  ("mask_dilation", 4, 0), ("crop_padding", 64, 0)):
        value = p.setdefault(key, default)
        require(type(value) is int and minimum <= value <= 4096, key)
    if "model_path" in p:
        require(isinstance(p["model_path"], str) and p["model_path"].strip(), "model_path")
    p["static"] = wm.regions(p.get("mask_regions", []))
    p["zones"] = wm.regions(p.get("keep_zones", []))
    p["cfg"] = wm.parse_auto_detect(
        p.get("auto_detect", {"enabled": False}), has_manual_mask=bool(p["static"])
    )
    require(p["static"] or p["cfg"]["enabled"], "mask_regions or auto_detect")
    p["offline"] = spec["private_mode"] or not p["allow_download"]
    return source, output, p


def prepare_model(p):
    root = Path(os.getenv("HINOMO_PROPAINTERX_DIR", Path(__file__).parent / "ProPainterX")).resolve()
    weights = Path(p.get("model_path", root / "weights")).resolve()
    if (weights / "weights").is_dir():
        weights /= "weights"
    if p["offline"] or "model_path" in p:
        if not all((weights / name).is_file() and (weights / name).stat().st_size >= 1024 for name in WEIGHTS):
            raise EngineFailure("MODEL_MISSING", "ProPainterX RAFT weights missing")
    script = root / "inference_propainter.py"
    if not script.is_file():
        raise EngineFailure("UNSUPPORTED", "set HINOMO_PROPAINTERX_DIR to a ProPainterX checkout")
    return script, weights


class Cancelled(Exception):
    pass


def check_cancel(session):
    if session.cancelled.is_set():
        raise Cancelled()


def run_cli(session, args, cwd, offline):
    env = os.environ.copy()
    if offline:
        env.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1")
    with tempfile.TemporaryFile() as log:
        with subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                              stdout=log, stderr=subprocess.STDOUT) as child:
            while child.poll() is None:
                if session.cancelled.wait(0.2):
                    child.kill()
                    raise Cancelled()
        if child.returncode:
            log.seek(max(0, log.tell() - 8192))
            tail = log.read().lower()
            if b"out of memory" in tail:
                raise EngineFailure("OOM", "ProPainterX out of memory")
            if b"modulenotfounderror" in tail or b"importerror" in tail:
                raise EngineFailure("UNSUPPORTED", "ProPainterX dependencies unavailable")
            if b"urlerror" in tail or b"httperror" in tail or b"filenotfounderror" in tail:
                raise EngineFailure("MODEL_MISSING", "ProPainterX model unavailable")
            raise EngineFailure("ENGINE_CRASH", f"ProPainterX exited with {child.returncode}")


def inpaint(session, batch, p, model, directory):
    import cv2
    import numpy as np

    union = np.maximum.reduce([mask for _, mask in batch])
    x, y, w, h = cv2.boundingRect(union)
    if not w:
        return
    pad = p["crop_padding"]
    roi = np.s_[max(0, y-pad):y+h+pad, max(0, x-pad):x+w+pad]
    if p["dry_run_inpaint"]:
        for rgb, mask in batch:
            check_cancel(session)
            if mask.any():
                crop, active = rgb[roi], mask[roi]
                result = cv2.inpaint(crop, active, 3, cv2.INPAINT_TELEA)
                np.copyto(crop, result, where=active[..., None] != 0)
        return

    script, weights = model
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        work = Path(tmp).resolve()
        frames, masks = work / "input", work / "masks"
        frames.mkdir()
        masks.mkdir()
        # The upstream CLI looks up weights relative to cwd and downloads missing files.
        cwd = script.parent
        if p["offline"] or "model_path" in p:
            import shutil
            cwd = work
            (work / "weights").mkdir()
            for name in WEIGHTS:
                try:
                    os.link(weights / name, work / "weights" / name)
                except OSError:
                    shutil.copyfile(weights / name, work / "weights" / name)
        for index in range(max(2, len(batch))):
            check_cancel(session)
            rgb, mask = batch[min(index, len(batch)-1)]
            crop = rgb[roi]
            height, width = crop.shape[:2]
            # RAFT needs a pyramid with a non-degenerate coarsest level.
            bottom = max(128-height, -height % 8)
            right = max(128-width, -width % 8)
            image = cv2.copyMakeBorder(crop[:, :, ::-1], 0, bottom, 0, right, cv2.BORDER_REPLICATE)
            active = cv2.copyMakeBorder(mask[roi], 0, bottom, 0, right, cv2.BORDER_CONSTANT)
            name = f"{index:06}.png"
            if not cv2.imwrite(str(frames / name), image) or not cv2.imwrite(str(masks / name), active):
                raise EngineFailure("ENGINE_CRASH", "cannot stage ProPainterX frames")
        args = [sys.executable, str(script), "-i", str(frames), "-m", str(masks), "-o", str(work / "out"),
                "--flow_model", "raft", "--save_frames", "--mask_dilation", "0"]
        for key in ("neighbor_length", "ref_stride", "subvideo_length", "raft_iter"):
            args.extend(["--" + key, str(p[key])])
        if not p["fp16"]:
            args.append("--no-fp16")
        run_cli(session, args, cwd, p["offline"])
        for index, (rgb, mask) in enumerate(batch):
            result = cv2.imread(str(work / "out" / "input" / "frames" / f"{index:04}.png"))
            if result is None or result.shape != image.shape:
                raise EngineFailure("ENGINE_CRASH", "invalid ProPainterX output frame")
            np.copyto(rgb[roi], result[:height, :width, ::-1], where=mask[roi][..., None] != 0)


def masked_frames(session, source, stream, clip, p, detector):
    cfg = p["cfg"]
    interval = cfg["sample_interval_frames"] if cfg["enabled"] else 1
    pending = []
    previous = None

    def flush(current):
        for i, rgb in enumerate(pending):
            check_cancel(session)
            dynamic, keep = (wm.interpolate(a, b, i / len(pending), cfg)
                             for a, b in zip(previous, current))
            yield rgb, wm.render_mask(rgb.shape[1], rgb.shape[0], p["static"], dynamic,
                                      p["zones"], cfg, p["mask_dilation"], keep)

    index = 0
    for frame in source.decode(stream):
        check_cancel(session)
        if clip:
            ms = frame.time * 1000 if frame.time is not None else clip["start_ms"]
            if ms < clip["start_ms"]:
                continue
            if ms >= clip["end_ms"]:
                break
        rgb = frame.to_ndarray(format="rgb24").copy()
        if index % interval == 0:
            current = wm.select(detector(index, rgb), cfg, p["zones"])
            yield from flush(current)
            previous = current
            pending.clear()
        pending.append(rgb)
        index += 1
    if len(pending) > 1:
        last = pending.pop()
        current = wm.select(detector(index-1, last), cfg, p["zones"])
        yield from flush(current)
        previous = current
        pending = [last]
    yield from flush(previous)


def encode(session, path, output, clip, p, model, detector):
    import av

    try:
        source = av.open(str(path))
    except (av.error.FFmpegError, OSError) as exc:
        raise EngineFailure("INVALID_INPUT", "cannot open video") from exc
    with source:
        require(source.streams.video, "video stream")
        stream = source.streams.video[0]
        rate = stream.average_rate or stream.guessed_rate
        require(rate and rate > 0, "frame rate")
        duration = (clip["end_ms"]-clip["start_ms"])/1000 if clip else (source.duration or 0)/1e6
        total = max(1, math.ceil(duration * rate) if clip else stream.frames or math.ceil(duration * rate))
        session.progress(0, total, "detect masks")
        if clip:
            source.seek(clip["start_ms"] * 1000, backward=True)
        codec = CODECS[output.suffix.lower()]
        with av.open(str(output), "w") as sink:
            video = sink.add_stream(codec, rate=rate)
            video.width, video.height = stream.width, stream.height
            video.pix_fmt = "bgr0" if codec == "ffv1" else "rgb24"
            if codec == "libx264rgb":
                video.options = {"crf": "0"}
            video.time_base = Fraction(1, rate)
            frames = masked_frames(session, source, stream, clip, p, detector)
            done = 0
            while batch := list(islice(frames, p["subvideo_length"])):
                inpaint(session, batch, p, model, output.parent)
                for rgb, _ in batch:
                    check_cancel(session)
                    frame = av.VideoFrame.from_ndarray(rgb, format="rgb24")
                    frame.pts, frame.time_base = done, Fraction(1, rate)
                    for packet in video.encode(frame):
                        sink.mux(packet)
                    done += 1
                session.progress(done, max(done, total), "inpaint chunk")
            require(done, "empty clip")
            for packet in video.encode(None):
                sink.mux(packet)
        session.progress(done, done, "inpaint complete")


def main():
    session = hinomo_ipc.EngineSession()
    try:
        spec = session.receive_run()
    except (EOFError, ValueError):
        return 2
    session.emit("ready")
    try:
        source, output, p = parse_request(spec)
        model = None if p["dry_run_inpaint"] else prepare_model(p)
        detector = wm.make_detector(p["cfg"], private_mode=spec["private_mode"],
                                    allow_download=p["allow_download"])
        output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
            staged = Path(tmp) / output.name
            encode(session, source, staged, spec.get("clip_range"), p, model, detector)
            check_cancel(session)
            staged.rename(output)
        session.result(output)
        return 0
    except Cancelled:
        session.emit("cancelled")
        return 0
    except EngineFailure as exc:
        session.error(exc.code, str(exc))
    except ImportError:
        session.error("UNSUPPORTED", "video dependencies unavailable")
    except Exception as exc:
        if isinstance(exc, MemoryError) or "out of memory" in str(exc).lower():
            session.error("OOM", "out of memory during inpainting")
        elif type(exc).__name__ == "InvalidDataError":
            session.error("INVALID_INPUT", "corrupt video")
        else:
            session.error("ENGINE_CRASH", f"unexpected {type(exc).__name__}")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
