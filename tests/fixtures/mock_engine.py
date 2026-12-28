"""Run with --serve for IPC; without arguments run the FD/NDJSON smoke test."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


MODES = ("success", "noise_and_flood", "oom_once", "crash", "hang_cancel", "stale_attempt", "bad_artifact", "slow_stage")
FLOOD_BYTES = 3 * 1024 * 1024
RAW_NOISE = b"native fd 1 noise\n"


def serve(mode_override=None):
    sdk = Path(__file__).resolve().parents[2] / "engines" / "sdk"
    sys.path.insert(0, str(sdk))
    from hinomo_ipc import EngineSession

    session = EngineSession()
    spec = session.receive_run()
    params = spec["params"]
    mode = mode_override or params.get("mode", "success")
    output = Path(spec["output_path"])
    session.emit("ready")

    if mode not in MODES:
        session.error("UNSUPPORTED", "unknown fixture mode")
        return 2
    if params.get("partial_output"):
        with output.open("xb") as artifact:
            artifact.write(b"partial")
            artifact.flush()
            print(spec["source_media"], file=sys.stderr, flush=True)
            session.progress(1, 2, message=str(spec["source_media"]))
            if mode == "crash":
                os._exit(17)
            session.cancelled.wait(10)
            session.emit("cancelled")
            return 0
    if mode == "crash":
        if params.get("truncated_ndjson"):
            from hinomo_ipc import _event_stream
            _event_stream.write('{"type":"result"')
            _event_stream.flush()
        os._exit(17)
    if params.get("fail_once_marker"):
        marker = Path(params["fail_once_marker"])
        try:
            marker.touch(exist_ok=False)
        except FileExistsError:
            pass
        else:
            session.error("ENGINE_CRASH", "synthetic first invocation failure")
            return 17
    if mode == "noise_and_flood":
        os.write(1, RAW_NOISE)
        print("Python stdout noise", flush=True)
        sys.stderr.buffer.write(b"x" * FLOOD_BYTES)
        sys.stderr.buffer.flush()
    if mode == "oom_once":
        if spec["attempt"] == 1 or params.get("always_oom"):
            session.error("OOM", "synthetic out of memory")
            return 1
        if spec["attempt"] != 2 or not valid_backoff(params):
            session.error("INVALID_INPUT", "second attempt requires backoff parameters")
            return 2
        if any(params.get(key) != value for key, value in params.get("expected_backoff", {}).items()):
            session.error("INVALID_INPUT", "backoff parameters did not match")
            return 2
    if mode == "hang_cancel":
        child_code = ('import subprocess, sys, time; '
                      'p = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(3600)"], stdin=subprocess.DEVNULL); '
                      'print(p.pid, flush=True); time.sleep(3600)')
        child = subprocess.Popen([sys.executable, "-c", child_code], stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, text=True)
        grandchild_pid = int(child.stdout.readline())
        session.emit("warning", message=f"child_pid={child.pid};grandchild_pid={grandchild_pid}")
        while True:
            session.emit("heartbeat")
            time.sleep(0.2)
    if mode == "stale_attempt":
        session.emit("result", attempt_id="retired-attempt", artifact_path="stale-artifact.mkv")
    if mode == "bad_artifact":
        if params.get("escaped_artifact"):
            session.result(spec["source_media"])
            return 0
        if params.get("empty_artifact"):
            output.parent.mkdir(parents=True, exist_ok=True)
            output.touch(exist_ok=False)
        session.result(output)
        return 0
    if mode == "slow_stage":
        duration_ms = int(params.get("duration_ms", 1000))
        if duration_ms < 0:
            session.error("INVALID_INPUT", "duration must be nonnegative")
            return 2
        total = max(1, duration_ms)
        started = time.monotonic()
        while True:
            elapsed_ms = min(total, int((time.monotonic() - started) * 1000))
            session.progress(elapsed_ms, total)
            if elapsed_ms >= duration_ms:
                break
            if session.cancelled.wait(min(0.05, (duration_ms - elapsed_ms) / 1000)):
                session.emit("cancelled")
                return 0
    if params.get("emit_source_diagnostic"):
        session.emit("warning", message=f"source={spec['source_media']}")
        print(f"source={spec['source_media']}", file=sys.stderr, flush=True)
    if session.cancelled.is_set():
        session.emit("cancelled")
        return 0

    session.progress(1, 1)
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("xb") as artifact:
        artifact.write(Path(spec["source_media"]).read_bytes() if params.get("copy_source") else b"hinomo mock artifact\n")
    session.result(output)
    if params.get("duplicate_result"):
        session.result(output)
    if params.get("late_stale_result"):
        session.emit("result", attempt_id="retired-attempt", artifact_path="stale-artifact.mkv")
    return 17 if params.get("exit_after_result") else 0


def valid_backoff(params):
    delta = params.get("backoff")
    if not isinstance(delta, dict):
        return False
    before, after = delta.get("before"), delta.get("after")
    if not isinstance(before, dict) or not isinstance(after, dict):
        return False
    reduced = False
    for key in ("tile_size", "vae_encode_tile_size", "vae_decode_tile_size", "batch_size", "chunk_frames", "max_img_size"):
        old, new = before.get(key), after.get(key)
        if old is None and new is None:
            continue
        if type(old) is not int or type(new) is not int or not 0 <= new <= old or type(params.get(key)) is not int or params.get(key) != new:
            return False
        if new < old:
            if new == 0:
                return False
            reduced = True
    old_swap, new_swap = before.get("blocks_to_swap"), after.get("blocks_to_swap")
    if old_swap is not None or new_swap is not None:
        if type(old_swap) is not int or type(new_swap) is not int or new_swap < old_swap or type(params.get("blocks_to_swap")) is not int or params.get("blocks_to_swap") != new_swap:
            return False
        if new_swap > old_swap:
            reduced = True
    old_mode, new_mode = before.get("staged_mode"), after.get("staged_mode")
    if old_mode is not None or new_mode is not None:
        if type(old_mode) is not str or type(new_mode) is not str or params.get("staged_mode") != new_mode:
            return False
        if old_mode in ("single", "auto") and new_mode == "staged":
            reduced = True
        elif old_mode != new_mode:
            return False
    return reduced


def run_command(output, mode, attempt=1, **params):
    return {
        "protocol_version": "1", "job_id": "job-1", "stage_id": "stage-1",
        "attempt_id": f"attempt-{attempt}", "sequence": 1, "type": "run",
        "spec": {"engine_id": "mock", "attempt": attempt, "source_media": "source.mp4",
                 "output_path": str(output), "clip_range": None, "private_mode": False,
                 "params": {"mode": mode, **params}},
    }


def smoke():
    with tempfile.TemporaryDirectory(prefix="hinomo-mock-") as directory:
        base = Path(directory)
        for mode in ("success", "noise_and_flood", "oom_once", "crash", "stale_attempt", "bad_artifact", "slow_stage"):
            output = base / f"{mode}.mkv"
            command = run_command(output, mode, duration_ms=30)
            proc = subprocess.run([sys.executable, str(Path(__file__).resolve()), "--serve"],
                                  input=(json.dumps(command) + "\n").encode("utf-8"), capture_output=True, timeout=15)
            events = [json.loads(line) for line in proc.stdout.splitlines()]
            assert events and events[0]["type"] == "ready", (mode, proc.stderr[:500])
            assert [event["sequence"] for event in events] == list(range(1, len(events) + 1))
            assert all(event["protocol_version"] == "1" and event["job_id"] == "job-1" and event["stage_id"] == "stage-1" for event in events)
            if mode == "oom_once":
                assert proc.returncode != 0 and events[-1]["code"] == "OOM" and not output.exists()
                retry = run_command(output, mode, attempt=2, tile_size=256, batch_size=1,
                                    backoff={"before":{"tile_size":512,"batch_size":5},"after":{"tile_size":256,"batch_size":1}})
                second = subprocess.run([sys.executable, str(Path(__file__).resolve()), "--serve"],
                                        input=(json.dumps(retry) + "\n").encode("utf-8"), capture_output=True, timeout=15)
                assert second.returncode == 0 and output.stat().st_size > 0
                assert json.loads(second.stdout.splitlines()[-1])["attempt_id"] == "attempt-2"
            elif mode == "crash":
                assert proc.returncode == 17 and events[-1]["type"] == "ready" and not output.exists()
            elif mode == "bad_artifact":
                assert proc.returncode == 0 and events[-1]["type"] == "result" and not output.exists()
            else:
                assert proc.returncode == 0 and events[-1]["type"] == "result", (mode, proc.stderr[:500])
                assert output.read_bytes() == b"hinomo mock artifact\n"
            if mode == "noise_and_flood":
                assert RAW_NOISE in proc.stderr and b"Python stdout noise" in proc.stderr
                assert len(proc.stderr) >= FLOOD_BYTES and RAW_NOISE not in proc.stdout
            if mode == "stale_attempt":
                assert any(event["attempt_id"] == "retired-attempt" for event in events)
                assert events[-1]["attempt_id"] == "attempt-1"
            print(f"PASS {mode}")

        output = base / "cancelled.mkv"
        command = run_command(output, "slow_stage", duration_ms=5000)
        cancel = {key: command[key] for key in ("protocol_version", "job_id", "stage_id", "attempt_id")}
        cancel.update(type="cancel", sequence=2)
        with subprocess.Popen([sys.executable, str(Path(__file__).resolve()), "--serve"],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
            try:
                proc.stdin.write((json.dumps(command) + "\n" + json.dumps(cancel) + "\n").encode("utf-8"))
                proc.stdin.flush()
                proc.wait(timeout=15)
                events = [json.loads(line) for line in proc.stdout.read().splitlines()]
                assert proc.returncode == 0 and events[-1]["type"] == "cancelled"
                assert not output.exists()
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
        print("PASS cooperative cancel with stdin open")
    print("IPC smoke passed: NDJSON, monotonic sequence, native FD isolation, 3 MiB stderr flood")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--serve", action="store_true")
    parser.add_argument("--mode", choices=MODES)
    options = parser.parse_args()
    if options.serve or options.mode:
        raise SystemExit(serve(options.mode))
    smoke()
