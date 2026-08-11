from __future__ import annotations

import io
import logging
import threading
from dataclasses import dataclass, field

import numpy as np
import sounddevice as sd
import soundfile as sf

from . import settings
from .events import broadcast_event
from .live_transcription import LiveController
from .runtime import default_backend
from .asr import TranscriptResult


log = logging.getLogger("voice.audio")


SAMPLE_RATE = 16_000
CHANNELS = 1


@dataclass
class CaptureState:
    stream: sd.InputStream | None = None
    frames: list[np.ndarray] = field(default_factory=list)
    lock: threading.Lock = field(default_factory=threading.Lock)
    live: LiveController | None = None
    live_result: TranscriptResult | None = None


_state = CaptureState()


class CaptureError(RuntimeError):
    pass


def is_recording() -> bool:
    with _state.lock:
        return _state.stream is not None


def start() -> None:
    with _state.lock:
        if _state.stream is not None:
            raise CaptureError("already recording")
        _state.frames = []
        _state.live_result = None
        live = LiveController.create(default_backend, on_partial=_publish_partial)
        s = settings.get()
        try:
            stream = sd.InputStream(
                samplerate=SAMPLE_RATE,
                channels=CHANNELS,
                dtype="float32",
                device=s.input_device,
                callback=_audio_callback,
                blocksize=0,
            )
            stream.start()
            _state.stream = stream
            _state.live = live
        except Exception:
            if live is not None:
                live.cancel()
            raise


def stop_wav() -> tuple[bytes, float]:
    with _state.lock:
        stream = _state.stream
        frames = _state.frames
        live = _state.live
        _state.stream = None
        _state.frames = []
        _state.live = None

    if stream is None:
        raise CaptureError("not recording")

    try:
        stream.stop()
        stream.close()
    finally:
        pass

    if live is not None:
        _state.live_result = live.finish()
        broadcast_event("capture.streaming.finished", {"session_id": live.id})

    if not frames:
        return b"", 0.0

    audio = np.concatenate(frames).flatten().astype(np.float32)
    duration = len(audio) / SAMPLE_RATE if len(audio) else 0.0
    buf = io.BytesIO()
    sf.write(buf, audio, SAMPLE_RATE, format="WAV", subtype="PCM_16")
    return buf.getvalue(), duration


def consume_live_result() -> TranscriptResult | None:
    with _state.lock:
        result = _state.live_result
        _state.live_result = None
    return result


def cancel() -> None:
    with _state.lock:
        stream = _state.stream
        _state.stream = None
        _state.frames = []
        live = _state.live
        _state.live = None
        _state.live_result = None

    if stream is not None:
        stream.stop()
        stream.close()
    if live is not None:
        live.cancel()
        broadcast_event("capture.streaming.cancelled", {"session_id": live.id})


def _audio_callback(indata, frames, time_info, status):  # noqa: ARG001
    if status:
        log.warning("native capture stream status=%s", status)
    with _state.lock:
        if _state.stream is None:
            return
        _state.frames.append(indata.copy())
        live = _state.live
    if live is not None:
        live.push(indata[:, 0], SAMPLE_RATE)


def _publish_partial(text: str) -> None:
    live = _state.live
    broadcast_event(
        "capture.partial",
        {"session_id": live.id if live else "native", "text": text},
    )
