"""Synthetic video generator and output verifier for the watermark-lama smoke test.

    python lama_video_tool.py make OUT.mkv [FRAMES]
    python lama_video_tool.py verify SOURCE OUTPUT X Y W H PADDING CODEC [FRAMES]
    python lama_video_tool.py count VIDEO

Exit code 77 means a required Python package is missing and the test should be skipped.
"""

import json
import math
import sys
from fractions import Fraction

WIDTH, HEIGHT, RATE = 160, 96, 24
SKIP = 77


def modules():
    try:
        import av
        import numpy
    except ImportError:
        raise SystemExit(SKIP)
    return av, numpy


def make(path, frames):
    av, numpy = modules()
    rows = numpy.arange(HEIGHT, dtype=numpy.uint16)[:, None]
    columns = numpy.arange(WIDTH, dtype=numpy.uint16)[None, :]
    with av.open(path, "w") as container:
        stream = container.add_stream("ffv1", rate=RATE)
        context = stream.codec_context
        context.width, context.height, context.pix_fmt = WIDTH, HEIGHT, "yuv444p"
        context.time_base = Fraction(1, RATE)
        for index in range(frames):
            image = numpy.zeros((HEIGHT, WIDTH, 3), numpy.uint8)
            image[..., 0] = (columns * 255 // WIDTH + index) % 256
            image[..., 1] = (rows * 255 // HEIGHT + 2 * index) % 256
            image[..., 2] = ((rows + columns) * 3) % 256
            image[int(HEIGHT * 0.7):int(HEIGHT * 0.9), int(WIDTH * 0.6):int(WIDTH * 0.9)] = 255
            frame = av.VideoFrame.from_ndarray(image, format="rgb24").reformat(format="yuv444p")
            frame.pts, frame.time_base = index, Fraction(1, RATE)
            for packet in stream.encode(frame):
                container.mux(packet)
        for packet in stream.encode(None):
            container.mux(packet)


def decode(av, path):
    with av.open(path) as container:
        stream = container.streams.video[0]
        info = (stream.codec_context.name, stream.codec_context.width, stream.codec_context.height, stream.average_rate)
        return info, [frame.to_ndarray(format="rgb24") for frame in container.decode(stream)]


def verify(source, output, region, padding, codec, frames):
    av, numpy = modules()
    source_info, source_frames = decode(av, source)
    output_info, output_frames = decode(av, output)
    assert output_info[0] == codec, output_info
    assert output_info[1:3] == source_info[1:3], (output_info, source_info)
    assert output_info[3] == source_info[3], (output_info, source_info)
    expected = frames or len(source_frames)
    assert len(output_frames) == expected, (len(output_frames), expected)
    x, y, w, h = region
    left, top = math.floor(x * WIDTH), math.floor(y * HEIGHT)
    right, bottom = math.ceil((x + w) * WIDTH), math.ceil((y + h) * HEIGHT)
    outer = (max(0, left - padding), max(0, top - padding), min(WIDTH, right + padding), min(HEIGHT, bottom + padding))
    lossless = codec == "ffv1"
    for before, after in zip(source_frames, output_frames):
        untouched = numpy.ones((HEIGHT, WIDTH), bool)
        untouched[outer[1]:outer[3], outer[0]:outer[2]] = False
        if lossless:
            assert numpy.array_equal(before[untouched], after[untouched]), "pixels outside the padded ROI changed"
        changed = numpy.abs(before[top:bottom, left:right].astype(int) - after[top:bottom, left:right].astype(int)).mean()
        assert changed > 1.0, f"ROI was not inpainted (mean delta {changed})"
    print(json.dumps({"frames": len(output_frames), "codec": output_info[0], "size": output_info[1:3]}))


if __name__ == "__main__":
    command, arguments = sys.argv[1], sys.argv[2:]
    if command == "make":
        make(arguments[0], int(arguments[1]) if len(arguments) > 1 else 24)
    elif command == "verify":
        region = tuple(float(value) for value in arguments[2:6])
        frames = int(arguments[8]) if len(arguments) > 8 else 0
        verify(arguments[0], arguments[1], region, int(arguments[6]), arguments[7], frames)
    elif command == "count":
        av, _ = modules()
        print(len(decode(av, arguments[0])[1]))
    else:
        raise SystemExit(2)
