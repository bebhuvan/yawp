from __future__ import annotations

import threading
from types import SimpleNamespace

import numpy as np
from fastapi.testclient import TestClient

from app.asr import BackendCapabilities, Segment, TranscriptResult
from app.live_transcription import LiveController, consume_result


class FakeSession:
    def __init__(self, on_partial, gate: threading.Event | None = None):
        self.on_partial = on_partial
        self.gate = gate
        self.chunks: list[np.ndarray] = []
        self.cancelled = False

    def add_audio(self, audio: np.ndarray, sample_rate: int) -> None:
        assert sample_rate == 16_000
        if self.gate is not None:
            self.gate.wait(2)
        self.chunks.append(audio)
        self.on_partial("working transcript")

    def finish(self) -> TranscriptResult:
        duration = sum(len(chunk) for chunk in self.chunks) / 16_000
        return TranscriptResult(
            text="final transcript",
            language="en",
            duration=duration,
            model="fake:streaming",
            segments=[Segment(0, duration, "final transcript")],
        )

    def cancel(self) -> None:
        self.cancelled = True


class FakeBackend:
    name = "fake:streaming"
    model_name = "streaming"
    loaded = True
    capabilities = BackendCapabilities(streaming=True, timestamps=True)

    def __init__(self, gate: threading.Event | None = None):
        self.gate = gate
        self.session: FakeSession | None = None

    def preload(self) -> None:
        pass

    def start_stream(self, on_partial):
        self.session = FakeSession(on_partial, self.gate)
        return self.session

    def transcribe(self, *args, **kwargs):
        raise AssertionError("batch ASR should not run")


def test_live_controller_finishes_and_publishes_partials():
    partials: list[str] = []
    backend = FakeBackend()
    controller = LiveController(backend, on_partial=partials.append)

    assert controller.push(np.ones(1600, dtype=np.float32), 16_000)
    result = controller.finish()

    assert result is not None
    assert result.text == "final transcript"
    assert result.duration == 0.1
    assert partials == ["working transcript"]


def test_queue_overflow_discards_stream_result_for_batch_fallback():
    gate = threading.Event()
    controller = LiveController(FakeBackend(gate), max_chunks=1)
    assert controller.push(np.ones(100, dtype=np.float32), 16_000)
    # Wait until the worker owns the first chunk, then fill and overflow its queue.
    while controller._queue.qsize() != 0:  # noqa: SLF001
        pass
    assert controller.push(np.ones(100, dtype=np.float32), 16_000)
    assert not controller.push(np.ones(100, dtype=np.float32), 16_000)
    gate.set()

    assert controller.finish() is None
    assert controller.dropped_chunks == 1


def test_stream_websocket_returns_one_use_final_token(monkeypatch):
    from app.main import app
    from app.routes import streaming

    monkeypatch.setattr(streaming, "default_backend", FakeBackend())
    client = TestClient(app)

    with client.websocket_connect("/capture/stream?sample_rate=16000") as websocket:
        ready = websocket.receive_json()
        assert ready["type"] == "ready"
        websocket.send_bytes(np.ones(1600, dtype="<f4").tobytes())
        websocket.send_json({"type": "stop"})
        final = websocket.receive_json()

    assert final["type"] == "final"
    result = consume_result(final["stream_token"])
    assert result is not None
    assert result.text == "final transcript"
    assert consume_result(final["stream_token"]) is None


def test_nonstreaming_backend_reports_unavailable(monkeypatch):
    from app.main import app
    from app.routes import streaming

    backend = SimpleNamespace(
        capabilities=BackendCapabilities(streaming=False),
    )
    monkeypatch.setattr(streaming, "default_backend", backend)

    with TestClient(app).websocket_connect("/capture/stream") as websocket:
        assert websocket.receive_json() == {"type": "unavailable"}
