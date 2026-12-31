import errno
import math
import os
import shutil


def _duration_tag_seconds(value):
    parts = value.strip().split(":")
    if len(parts) > 3 or not all(part.isdecimal() for part in parts[:-1]):
        return None
    try:
        seconds = float(parts[-1])
        if not math.isfinite(seconds) or seconds < 0 or (len(parts) > 1 and seconds >= 60):
            return None
        if len(parts) == 3 and int(parts[1]) >= 60:
            return None
        for power, part in enumerate(reversed(parts[:-1]), 1):
            seconds += int(part) * 60**power
    except (ValueError, OverflowError):
        return None
    return seconds if seconds > 0 else None


def video_duration_s(container, stream, *, displayed_s=None):
    if stream.duration and stream.duration > 0 and stream.time_base:
        return float(stream.duration * stream.time_base)
    for key, value in stream.metadata.items():
        if key.lower() == "duration":
            seconds = _duration_tag_seconds(value)
            if seconds is not None:
                return seconds
    if stream.frames and stream.average_rate:
        return float(stream.frames / stream.average_rate)
    if container.streams.audio or container.streams.subtitles:
        if displayed_s is not None:
            return displayed_s
        first = end = None
        for packet in container.demux(stream):
            if packet.pts is None or packet.is_discard:
                continue
            start = packet.pts * stream.time_base
            duration = (packet.duration or 0) * stream.time_base
            if not duration and stream.average_rate:
                duration = 1 / stream.average_rate
            first = start if first is None else min(first, start)
            end = start + duration if end is None else max(end, start + duration)
        if first is not None and end > first:
            return float(end - first)
    elif container.duration and container.duration > 0:
        return container.duration / 1_000_000
    raise ValueError("missing input video duration")


def validate_video(path, av, cancelled, expected_duration_s=None):
    with av.open(str(path)) as source:
        stream = source.streams.video[0]
        context = stream.codec_context
        if context.width <= 0 or context.height <= 0:
            raise ValueError("invalid video dimensions")
        context.options = {"err_detect": "explode"}
        frames = packets = 0
        first_pts = last_end = None
        for packet in source.demux(stream):
            if cancelled.is_set():
                return False
            if packet.is_corrupt:
                raise ValueError("corrupt video packet")
            if packet.size:
                packets += 1
            for frame in packet.decode():
                if frame.is_corrupt:
                    raise ValueError("corrupt video frame")
                frames += 1
                if frame.pts is not None:
                    if first_pts is None:
                        first_pts = frame.pts
                    duration = getattr(frame, "duration", None)
                    if not duration and stream.average_rate:
                        duration = 1 / (stream.average_rate * stream.time_base)
                    last_end = frame.pts + (duration or 0)
        if not frames or (stream.frames and stream.frames not in (frames, packets)):
            raise ValueError("incomplete video frames")
        if first_pts is None or last_end <= first_pts:
            raise ValueError("missing presentation timestamps")
        displayed_s = float((last_end - first_pts) * stream.time_base)
        for target in (video_duration_s(source, stream, displayed_s=displayed_s), expected_duration_s):
            if target is not None and abs(displayed_s - target) > 0.5:
                raise ValueError("inconsistent video duration")
        return not cancelled.is_set()


def publish_mp4(restored, output, private):
    output.parent.mkdir(parents=True, exist_ok=True)
    if private:
        # The scheduler owns restored.mp4 until final publication or explicit cancellation.
        try:
            os.link(restored, output)
        except FileExistsError:
            raise
        except OSError:
            with restored.open("rb") as src, output.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    else:
        try:
            os.replace(restored, output)
        except OSError as exc:
            if exc.errno != errno.EXDEV:
                raise
            shutil.move(str(restored), str(output))
