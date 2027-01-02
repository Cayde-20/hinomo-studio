import importlib.util
import sys
import tempfile
import unittest
from fractions import Fraction
from pathlib import Path
from unittest.mock import Mock, patch

import av
import numpy as np

import seedvr2_runner as runner
from video_color import BT601, BT709, SMPTE170M, source_color

UNDECLARED = 2
COLORS = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (200, 150, 120)]
DRY_RUN = {
    "watermark-lama": {"mask_regions": [[0, 0, 0.05, 0.05]], "dry_run_inpaint": True},
    "watermark-diffueraser": {"mask_regions": [[0, 0, 0.05, 0.05]], "dry_run_inpaint": True},
    "watermark-propainterx": {"mask_regions": [[0, 0, 0.05, 0.05]], "dry_run_inpaint": True},
    "mosaic-kukkiri-kiyo-v4": {"dry_run_restore": True},
    "mosaic-kukkiri-kiyo-ltx-v12": {"dry_run_restore": True},
    "upscale-seedvr2-3b": {"dry_run_upscale": True, "scale": 2, "color_correction": "none"},
    "upscale-flashvsr-plus": {"dry_run_upscale": True, "scale": 2},
    "upscale-rtx-vsr": {"dry_run_upscale": True, "scale": 2},
    "upscale-tspan": {"dry_run_upscale": True, "scale": 2},
}


def bars(width, height):
    pixels = np.zeros((height, width, 3), np.uint8)
    for index, color in enumerate(COLORS):
        pixels[:, width * index // 4:width * (index + 1) // 4] = color
    return pixels


def write_source(path, width, height, matrix, declared):
    """Write the bars with one matrix. An undeclared file leaves the matrix to the reader."""
    with av.open(str(path), "w") as sink:
        stream = sink.add_stream("libx264", rate=24, options={"crf": "4"})
        context = stream.codec_context
        context.width, context.height, context.pix_fmt = width, height, "yuv420p"
        context.colorspace = declared
        for index in range(3):
            frame = av.VideoFrame.from_ndarray(bars(width, height), format="rgb24")
            frame = frame.reformat(format="yuv420p", dst_colorspace=matrix)
            frame.pts, frame.time_base = index, Fraction(1, 24)
            sink.mux(stream.encode(frame))
        sink.mux(stream.encode(None))


def read_bars(path, matrix):
    """Return the declared color space and the bar colors that a player with this matrix shows."""
    with av.open(str(path)) as source:
        stream = source.streams.video[0]
        pixels = next(source.decode(stream)).to_ndarray(format="rgb24", src_colorspace=matrix)
        height, width = pixels.shape[:2]
        shown = [pixels[height // 2, width * (2 * index + 1) // 8] for index in range(4)]
        return int(stream.codec_context.colorspace), np.array(shown, int)


class VideoColorTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def assert_bars(self, path, matrix, colorspace):
        declared, shown = read_bars(path, matrix)
        self.assertEqual(declared, colorspace)
        self.assertLess(np.abs(shown - COLORS).max(), 6, shown)

    def run_engine(self, engine, source, output):
        entrypoint = Path(__file__).resolve().parents[1] / engine / "entrypoint.py"
        spec = importlib.util.spec_from_file_location(engine, entrypoint)
        adapter = importlib.util.module_from_spec(spec)
        session = Mock()
        session.cancelled.is_set.return_value = False
        session.receive_run.return_value = {
            "source_media": str(source), "output_path": str(output), "params": DRY_RUN[engine],
            "private_mode": False, "clip_range": None, "stage_id": "color",
        }
        ipc = Mock()
        ipc.EngineSession.return_value = session
        with patch.dict(sys.modules, hinomo_ipc=ipc), patch.object(sys, "path", sys.path.copy()):
            spec.loader.exec_module(adapter)
            if hasattr(adapter, "main"):
                code = adapter.main()
            elif hasattr(adapter, "parse_request"):
                code = runner.run_engine(ipc, engine, adapter.parse_request, Mock(), Mock())
            else:
                code = runner.main(ipc, "3b", adapter.DEFAULTS)
        session.error.assert_not_called()
        self.assertEqual(code, 0)

    def test_every_engine_keeps_the_colors_of_the_source(self):
        cases = {
            "declared": (320, 240, BT709, BT709, BT709),
            "undeclared-sd": (320, 240, BT601, UNDECLARED, SMPTE170M),
            "undeclared-hd": (640, 578, BT709, UNDECLARED, BT709),
        }
        for name, (width, height, matrix, declared, expected) in cases.items():
            source = self.root / f"{name}.mp4"
            write_source(source, width, height, matrix, declared)
            for engine in DRY_RUN:
                with self.subTest(engine=engine, source=name):
                    output = self.root / f"{engine}-{name}.mp4"
                    self.run_engine(engine, source, output)
                    self.assert_bars(output, matrix, expected)
                    lossless = output.with_suffix(".mkv")
                    self.run_engine(engine, source, lossless)
                    _, shown = read_bars(lossless, None)
                    self.assertLess(np.abs(shown - COLORS).max(), 6, shown)

    def test_rgb_sources_are_written_as_bt709(self):
        context = Mock(colorspace=0, width=320, height=240, color_primaries=UNDECLARED, color_trc=UNDECLARED)
        context.format.is_rgb = True
        self.assertEqual(source_color(context).colorspace, BT709)

    def test_frames_converted_on_the_gpu_are_saved_with_or_without_nvenc(self):
        source = self.root / "source.mp4"
        write_source(source, 320, 240, BT709, BT709)
        nv12 = av.VideoFrame.from_ndarray(bars(640, 480), format="rgb24").reformat(
            format="nv12", dst_colorspace=BT709).to_ndarray()
        for encoder in (runner.NVENC, "missing_encoder"):
            with self.subTest(encoder=encoder), patch.object(runner, "NVENC", encoder):
                output = self.root / f"{encoder}.mp4"
                request = runner.parse_request({
                    "source_media": str(source), "output_path": str(output), "private_mode": False,
                    "params": {"scale": 2},
                }, {})
                session = Mock()
                session.cancelled.is_set.return_value = False
                build = Mock(return_value=lambda frames, session: [nv12] * len(frames))
                runner.run(session, "upscale-rtx-vsr", {**request, "gpu_frames": True}, Mock(), build)
                session.result.assert_called_once_with(output)
                self.assert_bars(output, BT709, BT709)
                with av.open(str(output)) as video:
                    context = video.streams.video[0].codec_context
                    self.assertEqual((context.name, context.pix_fmt), ("h264", "yuv420p"))

    @unittest.skipUnless(importlib.util.find_spec("torch"), "PyTorch is not installed")
    def test_rtx_vsr_converts_to_nv12_like_swscale(self):
        import torch

        entrypoint = Path(__file__).resolve().parents[1] / "upscale-rtx-vsr" / "entrypoint.py"
        spec = importlib.util.spec_from_file_location("vsr", entrypoint)
        vsr = importlib.util.module_from_spec(spec)
        with patch.dict(sys.modules, hinomo_ipc=Mock()), patch.object(sys, "path", sys.path.copy()):
            spec.loader.exec_module(vsr)
        pixels = bars(64, 32)
        for matrix in vsr.LUMA_WEIGHTS:
            with self.subTest(matrix=matrix):
                expected = av.VideoFrame.from_ndarray(pixels, format="rgb24").reformat(
                    format="nv12", dst_colorspace=matrix).to_ndarray()
                rgb = torch.from_numpy(pixels).permute(2, 0, 1).float().div(255)
                result = vsr.to_nv12(rgb, matrix, torch).numpy()
                self.assertEqual(result.shape, expected.shape)
                # Skip the chroma next to the edges of the bars, where the filters differ.
                columns = [column for column in range(64) if column % 16 in range(4, 12)]
                difference = np.abs(result[:, columns].astype(int) - expected[:, columns])
                self.assertLessEqual(difference.max(), 1)


if __name__ == "__main__":
    unittest.main()
