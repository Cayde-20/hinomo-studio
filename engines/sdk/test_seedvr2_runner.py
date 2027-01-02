import importlib.util
import subprocess
import sys
import tempfile
import unittest
import wave
from functools import partial
from pathlib import Path
from unittest.mock import ANY, MagicMock, Mock, patch

import av
import numpy as np

import seedvr2_runner as runner


def load_adapter(engine, ipc):
    entrypoint = Path(__file__).resolve().parents[1] / engine / "entrypoint.py"
    spec = importlib.util.spec_from_file_location(engine, entrypoint)
    adapter = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, hinomo_ipc=ipc), patch.object(sys, "path", sys.path.copy()):
        spec.loader.exec_module(adapter)
    return adapter


class KotobaWhisperTests(unittest.TestCase):
    def test_cublas_is_loaded_before_the_model_on_linux(self):
        adapter = load_adapter("stt-kotoba-whisper", MagicMock())
        package = Mock(submodule_search_locations=["/env/nvidia/cublas"])
        for platform, found, expected in (
            ("linux", package, ["libcublasLt.so.12", "libcublas.so.12"]),
            ("linux", None, []),
            ("win32", package, []),
        ):
            with self.subTest(platform=platform, found=found is not None), \
                    patch.object(adapter.sys, "platform", platform), \
                    patch.object(adapter.importlib.util, "find_spec", return_value=found), \
                    patch.object(adapter.ctypes, "CDLL") as load:
                adapter.load_cublas()
                self.assertEqual([Path(call.args[0]).name for call in load.call_args_list], expected)
        with patch.object(adapter.sys, "platform", "linux"), \
                patch.object(adapter.importlib.util, "find_spec", side_effect=ModuleNotFoundError):
            adapter.load_cublas()


class UpscaleValidationTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.video = self.root / "source.mkv"
        self.make_video(self.video, "ffv1")

    @staticmethod
    def make_video(path, codec, count=1):
        with av.open(str(path), "w") as container:
            stream = container.add_stream(codec, rate=24)
            stream.codec_context.width, stream.codec_context.height = 162, 98
            for index in range(count):
                pixels = np.full((98, 162, 3), index * 10, dtype=np.uint8)
                container.mux(stream.encode(av.VideoFrame.from_ndarray(pixels, format="rgb24")))
            for packet in stream.encode(None):
                container.mux(packet)

    def check_request(self, source, width, height, expected="INVALID_INPUT", clip=None):
        for engine in ("upscale-seedvr2-3b", "upscale-seedvr2-7b", "upscale-flashvsr-plus", "upscale-rtx-vsr", "upscale-tspan"):
            with self.subTest(engine=engine, size=(width, height), source=source.name):
                ipc = Mock()
                session = ipc.EngineSession.return_value
                session.cancelled.is_set.return_value = False
                output = self.root / "out.mp4"
                session.receive_run.return_value = {
                    "source_media": str(source), "output_path": str(output), "private_mode": False,
                    "clip_range": clip,
                    "params": {"dry_run_upscale": False, "allow_download": True,
                               "output_size": {"width": width, "height": height}},
                }
                adapter = load_adapter(engine, ipc)
                prepare = Mock(side_effect=runner.EngineFailure("MODEL_MISSING", "unexpected prepare"))
                if engine == "upscale-tspan":
                    with patch.object(adapter, "resolve_weights", prepare):
                        self.assertEqual(adapter.main(), 1)
                else:
                    parse = (adapter.parse_request if engine in ("upscale-flashvsr-plus", "upscale-rtx-vsr")
                             else partial(runner.parse_request, defaults=adapter.DEFAULTS))
                    build = Mock()
                    self.assertEqual(runner.run_engine(ipc, engine, parse, prepare, build), 1)
                    build.assert_not_called()
                if expected == "INVALID_INPUT":
                    prepare.assert_not_called()
                else:
                    prepare.assert_called_once()
                session.error.assert_called_once_with(expected, ANY)
                self.assertFalse(output.exists())

    def test_oversized_target_rejected_before_weight_preparation(self):
        self.check_request(self.video, 650, 392)
        self.check_request(self.video, 648, 394)

    def test_exact_four_times_limit_reaches_weight_preparation(self):
        self.check_request(self.video, 648, 392, "MODEL_MISSING")

    def test_empty_clip_rejected_before_weight_preparation(self):
        self.check_request(self.video, 320, 192, clip={"start_ms": 500, "end_ms": 750})

    def test_unreadable_and_audio_only_sources_do_not_prepare_weights(self):
        corrupt = self.root / "corrupt.mkv"
        corrupt.write_bytes(b"invalid")
        self.check_request(corrupt, 320, 192)
        audio = self.root / "audio.wav"
        with wave.open(str(audio), "wb") as out:
            out.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
            out.writeframes(bytes(1600))
        self.check_request(audio, 320, 192)

    def test_corrupt_first_packet_rejected_before_weight_preparation(self):
        path = self.root / "corrupt.mp4"
        self.make_video(path, "libx264")
        with av.open(str(path)) as source:
            packet = next(source.demux(video=0))
        with path.open("r+b") as file:
            file.seek(packet.pos)
            file.write(bytes(packet.size))
        with av.open(str(path)) as source:
            context = source.streams.video[0].codec_context
            self.assertEqual((context.width, context.height), (162, 98))
            with self.assertRaises(av.error.InvalidDataError):
                next(source.decode(video=0))
        self.check_request(path, 320, 192)

    def test_mp3_cover_rejected_before_weight_preparation(self):
        path = self.root / "cover.mp3"
        with av.open(str(path), "w") as sink:
            audio = sink.add_stream("libmp3lame", rate=44100)
            cover = sink.add_stream("mjpeg", rate=1)
            cover.disposition = av.stream.Disposition.attached_pic
            cover.codec_context.width, cover.codec_context.height = 162, 98
            cover.codec_context.pix_fmt = "yuvj420p"
            silence = av.AudioFrame("s16", layout="stereo", samples=4410)
            silence.sample_rate = 44100
            for plane in silence.planes:
                plane.update(bytes(plane.buffer_size))
            for stream, frame in [(cover, av.VideoFrame(162, 98, "yuvj420p")), (audio, silence)]:
                for packet in [*stream.encode(frame), *stream.encode(None)]:
                    sink.mux(packet)
        with av.open(str(path)) as source:
            self.assertTrue(source.streams.video[0].disposition & av.stream.Disposition.attached_pic)
        self.check_request(path, 320, 192)

    def test_failed_preparation_preserves_concurrent_output(self):
        output = self.root / "out.mp4"
        other = self.root / "other.mp4"
        self.make_video(other, "libx264")
        original = other.read_bytes()
        request = runner.parse_request({
            "source_media": str(self.video), "output_path": str(output),
            "params": {"dry_run_upscale": False}, "private_mode": False,
        }, {})

        def prepare(session, request):
            other.rename(output)
            raise runner.EngineFailure("MODEL_MISSING", "preparation failed")

        session = Mock()
        session.cancelled.is_set.return_value = False
        with self.assertRaisesRegex(runner.EngineFailure, "preparation failed"):
            runner.run(session, "upscale-seedvr2-3b", request, prepare, Mock())
        self.assertEqual(output.read_bytes(), original)

    def test_tspan_failed_weights_preserve_external_process_output(self):
        output = self.root / "out.mp4"
        other = self.root / "other.mp4"
        self.make_video(other, "libx264")
        original = other.read_bytes()
        ipc = Mock()
        session = ipc.EngineSession.return_value
        session.cancelled.is_set.return_value = False
        session.receive_run.return_value = {
            "source_media": str(self.video), "output_path": str(output),
            "params": {"allow_download": False}, "private_mode": False,
        }
        tspan = load_adapter("upscale-tspan", ipc)

        def fail_weights(request):
            subprocess.run([sys.executable, "-c", "import shutil, sys; shutil.copyfile(*sys.argv[1:])",
                            str(other), str(output)], check=True)
            raise runner.EngineFailure("MODEL_MISSING", "preparation failed")

        with patch.object(tspan, "resolve_weights", side_effect=fail_weights) as prepare:
            self.assertEqual(tspan.main(), 1)
        prepare.assert_called_once()
        session.error.assert_called_once_with("MODEL_MISSING", ANY)
        self.assertEqual(output.read_bytes(), original)

    def test_rtx_vsr_renders_the_output_size_directly_and_maps_errors(self):
        vsr = load_adapter("upscale-rtx-vsr", Mock())
        spec = {
            "source_media": str(self.video), "output_path": str(self.root / "out.mkv"),
            "params": {"scale": 1.5, "quality": "highbitrate_ultra"}, "private_mode": False,
        }
        request = vsr.parse_request(spec)
        for quality in ("bicubic", "HIGH", 3, None):
            with self.subTest(quality=quality), self.assertRaises(runner.EngineFailure) as error:
                vsr.parse_request({**spec, "params": {"quality": quality}})
            self.assertEqual(error.exception.code, "INVALID_INPUT")

        class NvVFXError(Exception):
            pass

        torch = MagicMock()
        levels = MagicMock()
        nvvfx = Mock(NvVFXError=NvVFXError, QualityLevel=levels)
        effect = nvvfx.VideoSuperRes.return_value
        session = Mock()
        session.cancelled.is_set.return_value = False
        frames = [np.zeros((98, 162, 3), dtype=np.uint8)] * 2
        with patch.dict(sys.modules, torch=torch, nvvfx=nvvfx):
            upscale = vsr.build_upscaler(request, None, None)
            self.assertEqual(len(upscale(frames, session)), 2)
            self.assertEqual(len(upscale(frames, session)), 2)
            levels.__getitem__.assert_called_once_with("HIGHBITRATE_ULTRA")
            self.assertEqual((effect.output_width, effect.output_height), (244, 148))
            effect.load.assert_called_once_with()
            self.assertEqual(effect.run.call_count, 4)
            session.cancelled.is_set.return_value = True
            self.assertIsNone(upscale(frames, session))
            self.assertEqual(effect.run.call_count, 4)
            session.cancelled.is_set.return_value = False
            effect.load.side_effect = NvVFXError("unsupported GPU")
            with self.assertRaises(runner.EngineFailure) as error:
                vsr.build_upscaler(request, None, None)(frames, session)
            self.assertEqual(error.exception.code, "UNSUPPORTED")
            effect.load.side_effect = NvVFXError("Not enough memory")
            with self.assertRaises(MemoryError):
                vsr.build_upscaler(request, None, None)(frames, session)
            torch.cuda.is_available.return_value = False
            with self.assertRaises(runner.EngineFailure) as error:
                vsr.build_upscaler(request, None, None)
            self.assertEqual(error.exception.code, "UNSUPPORTED")

    def run_with_upscaler(self, engine, output, process, clip=None, before_open=None):
        spec = {
            "source_media": str(self.video), "output_path": str(output), "clip_range": clip,
            "params": {"allow_download": False, "batch_size": 1}, "private_mode": False,
        }
        session = Mock()
        session.cancelled.is_set.return_value = False

        def build(*args):
            if before_open:
                before_open()
            if engine == "tspan":
                return process
            return lambda frames, session: [process(frame, session) for frame in frames]

        if engine == "tspan":
            tspan = load_adapter("upscale-tspan", Mock())
            with patch.object(tspan, "build_spandrel_upscaler", build):
                tspan.run(session, tspan.parse_request(spec))
        else:
            runner.run(session, "upscale-seedvr2-3b", runner.parse_request(spec, {}), Mock(), build)
        return session

    def test_exclusive_open_preserves_concurrent_file(self):
        original = self.video.read_bytes()
        for engine in ("tspan", "seedvr2"):
            with self.subTest(engine=engine):
                output = self.root / f"{engine}.mkv"
                process = Mock()
                with self.assertRaises(runner.EngineFailure) as error:
                    self.run_with_upscaler(engine, output, process, before_open=lambda: output.write_bytes(original))
                self.assertEqual(error.exception.code, "INVALID_INPUT")
                process.assert_not_called()
                self.assertEqual(output.read_bytes(), original)

    def test_owned_partial_removed_on_cancel_and_failure(self):
        for engine in ("tspan", "seedvr2"):
            for cancel in (True, False):
                with self.subTest(engine=engine, cancel=cancel):
                    output = self.root / f"{engine}.mkv"

                    def interrupt(frame, session):
                        self.assertTrue(output.is_file())
                        if cancel:
                            session.cancelled.is_set.return_value = True
                            return None
                        raise RuntimeError("inference failed")

                    if cancel:
                        session = self.run_with_upscaler(engine, output, interrupt)
                        session.emit.assert_called_once_with("cancelled")
                    else:
                        with self.assertRaisesRegex(RuntimeError, "inference failed"):
                            self.run_with_upscaler(engine, output, interrupt)
                    self.assertFalse(output.exists())

    def test_first_frame_check_preserves_full_and_clipped_frame_order(self):
        self.make_video(self.video, "ffv1", 24)

        def values(path):
            with av.open(str(path)) as source:
                return [int(f.to_ndarray(format="rgb24")[0, 0, 0]) for f in source.decode(video=0)]

        def upscale(frame, session):
            return frame.repeat(2, axis=0).repeat(2, axis=1)

        original = values(self.video)
        self.assertEqual(len(set(original)), 24)
        for engine in ("tspan", "seedvr2"):
            for clip, expected in [(None, original), ({"start_ms": 250, "end_ms": 750}, original[6:18])]:
                with self.subTest(engine=engine, clip=clip):
                    output = self.root / f"{engine}-{len(expected)}.mkv"
                    session = self.run_with_upscaler(engine, output, upscale, clip)
                    session.result.assert_called_once_with(output)
                    self.assertEqual(values(output), expected)
