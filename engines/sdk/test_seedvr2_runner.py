import runpy
import sys
import tempfile
import unittest
import wave
from functools import partial
from pathlib import Path
from unittest.mock import ANY, Mock, patch

import av

import seedvr2_runner as runner


class UpscaleValidationTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.video = self.root / "source.mkv"
        with av.open(str(self.video), "w") as container:
            stream = container.add_stream("ffv1", rate=24)
            stream.codec_context.width, stream.codec_context.height = 162, 98
            frame = av.VideoFrame(162, 98, "yuv420p")
            for packet in [*stream.encode(frame), *stream.encode(None)]:
                container.mux(packet)

    def check_request(self, source, width, height, expected="INVALID_INPUT"):
        for engine in ("upscale-seedvr2-3b", "upscale-seedvr2-7b", "upscale-flashvsr-plus"):
            with self.subTest(engine=engine, size=(width, height), source=source.name):
                ipc = Mock()
                session = ipc.EngineSession.return_value
                session.cancelled.is_set.return_value = False
                output = self.root / "out.mp4"
                session.receive_run.return_value = {
                    "source_media": str(source), "output_path": str(output), "private_mode": False,
                    "params": {"dry_run_upscale": False, "allow_download": True,
                               "output_size": {"width": width, "height": height}},
                }
                entrypoint = Path(__file__).resolve().parents[1] / engine / "entrypoint.py"
                with patch.dict(sys.modules, hinomo_ipc=ipc), patch.object(sys, "path", sys.path.copy()):
                    adapter = runpy.run_path(str(entrypoint))
                if engine == "upscale-flashvsr-plus":
                    parse = adapter["parse_request"]
                else:
                    parse = partial(runner.parse_request, defaults=adapter["DEFAULTS"])
                prepare = Mock(side_effect=runner.EngineFailure("MODEL_MISSING", "unexpected prepare"))
                build = Mock()
                self.assertEqual(runner.run_engine(ipc, engine, parse, prepare, build), 1)
                if expected == "INVALID_INPUT":
                    prepare.assert_not_called()
                else:
                    prepare.assert_called_once()
                session.error.assert_called_once_with(expected, ANY)
                build.assert_not_called()
                self.assertFalse(output.exists())

    def test_oversized_target_rejected_before_weight_preparation(self):
        self.check_request(self.video, 650, 392)
        self.check_request(self.video, 648, 394)

    def test_exact_four_times_limit_reaches_weight_preparation(self):
        self.check_request(self.video, 648, 392, "MODEL_MISSING")

    def test_unreadable_and_audio_only_sources_do_not_prepare_weights(self):
        corrupt = self.root / "corrupt.mkv"
        corrupt.write_bytes(b"invalid")
        self.check_request(corrupt, 320, 192)
        audio = self.root / "audio.wav"
        with wave.open(str(audio), "wb") as out:
            out.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
            out.writeframes(bytes(1600))
        self.check_request(audio, 320, 192)
