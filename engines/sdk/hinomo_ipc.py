"""IPC v1 for single-attempt Engine processes. Import before native libraries."""

import json
import os
import queue
import sys
import threading


sys.stdout.flush()
_command_fd = os.dup(0)
_devnull_fd = os.open(os.devnull, os.O_RDONLY)
try:
    os.dup2(_devnull_fd, 0)
finally:
    os.close(_devnull_fd)

_event_fd = os.dup(1)
os.dup2(2, 1)
sys.stdout = sys.stderr

if os.name == "nt":
    import ctypes
    import msvcrt
    from ctypes import wintypes

    _set_std_handle = ctypes.WinDLL("kernel32", use_last_error=True).SetStdHandle
    _set_std_handle.argtypes = (wintypes.DWORD, wintypes.HANDLE)
    _set_std_handle.restype = wintypes.BOOL
    if not _set_std_handle(0xFFFFFFF6, msvcrt.get_osfhandle(0)):
        raise ctypes.WinError(ctypes.get_last_error())
    if not _set_std_handle(0xFFFFFFF5, msvcrt.get_osfhandle(1)):
        raise ctypes.WinError(ctypes.get_last_error())
    msvcrt.setmode(_command_fd, os.O_BINARY)

_event_stream = os.fdopen(_event_fd, "w", encoding="utf-8", newline="\n", buffering=1)
_EVENT_TYPES = {"ready", "progress", "heartbeat", "warning", "result", "error", "cancelled"}
_ERROR_CODES = {"OOM", "INVALID_INPUT", "MODEL_MISSING", "UNSUPPORTED", "ENGINE_CRASH"}
_IDENTIFIERS = ("job_id", "stage_id", "attempt_id")
_MAX_U64 = (1 << 64) - 1


def _positive_integer(value, maximum=_MAX_U64):
    return type(value) is int and 0 < value <= maximum


def _nonempty_string(value):
    return isinstance(value, str) and bool(value)


def _validate_command(command):
    if not isinstance(command, dict) or command.get("protocol_version") != "1":
        raise ValueError("invalid IPC protocol version")
    if any(not _nonempty_string(command.get(field)) for field in _IDENTIFIERS):
        raise ValueError("invalid IPC identifiers")
    if not _positive_integer(command.get("sequence")):
        raise ValueError("invalid IPC sequence")
    if command.get("type") not in {"run", "cancel"}:
        raise ValueError("invalid IPC command")
    if command["type"] == "run":
        spec = command.get("spec")
        if not isinstance(spec, dict):
            raise ValueError("missing RunSpec")
        if any(not _nonempty_string(spec.get(field)) for field in ("engine_id", "source_media", "output_path")):
            raise ValueError("invalid RunSpec paths or Engine ID")
        if not _positive_integer(spec.get("attempt"), (1 << 32) - 1):
            raise ValueError("invalid RunSpec attempt")
        if type(spec.get("private_mode")) is not bool or not isinstance(spec.get("params"), dict):
            raise ValueError("invalid RunSpec options")
        clip_range = spec.get("clip_range")
        if clip_range is not None:
            if not isinstance(clip_range, dict):
                raise ValueError("invalid Clip Range")
            start, end = clip_range.get("start_ms"), clip_range.get("end_ms")
            if type(start) is not int or type(end) is not int or not 0 <= start < end <= _MAX_U64:
                raise ValueError("invalid Clip Range")


def _stdin_lines():
    pending = bytearray()
    while data := os.read(_command_fd, 65536):
        pending.extend(data)
        while (end := pending.find(b"\n")) >= 0:
            yield bytes(pending[:end])
            del pending[:end + 1]
    if pending:
        yield bytes(pending)


class EngineSession:
    def __init__(self):
        self.cancelled = threading.Event()
        self._run = queue.Queue(maxsize=1)
        self._identity = None
        self._command_sequence = 0
        self._event_sequence = 0
        self._event_lock = threading.Lock()
        self._reader = threading.Thread(target=self._read_commands, daemon=True)
        self._reader.start()

    def _read_commands(self):
        try:
            for raw in _stdin_lines():
                try:
                    command = json.loads(raw.decode("utf-8"))
                    _validate_command(command)
                except (UnicodeError, ValueError):
                    if self._identity is None:
                        self._run.put(ValueError("invalid initial IPC command"))
                        return
                    continue
                identity = {field: command[field] for field in _IDENTIFIERS}
                if self._identity is None:
                    if command["type"] != "run":
                        continue
                    self._identity = identity
                    self._command_sequence = command["sequence"]
                    self._run.put(command["spec"])
                elif identity == self._identity and command["sequence"] > self._command_sequence:
                    self._command_sequence = command["sequence"]
                    if command["type"] == "cancel":
                        self.cancelled.set()
        except OSError:
            pass
        finally:
            if self._identity is None and self._run.empty():
                self._run.put(EOFError("stdin closed before run"))

    def receive_run(self):
        spec = self._run.get()
        if isinstance(spec, Exception):
            raise spec
        return spec

    def emit(self, event_type, *, attempt_id=None, **payload):
        if event_type not in _EVENT_TYPES or self._identity is None:
            raise ValueError("invalid event or run not received")
        reserved = {"protocol_version", "job_id", "stage_id", "attempt_id", "sequence", "type"}
        if reserved.intersection(payload):
            raise ValueError("payload cannot overwrite IPC envelope")
        if attempt_id is not None and not _nonempty_string(attempt_id):
            raise ValueError("invalid attempt ID")
        with self._event_lock:
            self._event_sequence += 1
            event = {"protocol_version": "1", **self._identity, "sequence": self._event_sequence, "type": event_type, **payload}
            if attempt_id is not None:
                event["attempt_id"] = attempt_id
            _event_stream.write(json.dumps(event, ensure_ascii=False, allow_nan=False, separators=(",", ":")) + "\n")
            _event_stream.flush()

    def progress(self, completed, total, message=None):
        if not _positive_integer(total) or type(completed) is not int or not 0 <= completed <= total:
            raise ValueError("invalid progress")
        self.emit("progress", report={"completed": completed, "total": total, "message": message})

    def error(self, code, message):
        if code not in _ERROR_CODES:
            raise ValueError("invalid Engine error code")
        self.emit("error", code=code, message=message)

    def result(self, artifact_path):
        self.emit("result", artifact_path=os.fspath(artifact_path))
