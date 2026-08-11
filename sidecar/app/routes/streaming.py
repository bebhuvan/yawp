"""Local WebSocket ingress for daemon-fed streaming transcription."""

from __future__ import annotations

import asyncio
import json
import logging

import numpy as np
from fastapi import APIRouter, WebSocket, WebSocketDisconnect

from .. import live_transcription
from ..events import broadcast_event
from ..runtime import default_backend


router = APIRouter()
log = logging.getLogger("voice.streaming")
_MAX_CHUNK_BYTES = 1024 * 1024


@router.websocket("/capture/stream")
async def capture_stream(websocket: WebSocket, sample_rate: int = 16_000) -> None:
    await websocket.accept()
    if not 8_000 <= sample_rate <= 192_000:
        await websocket.send_json({"type": "error", "code": "INVALID_SAMPLE_RATE"})
        await websocket.close(code=1008)
        return

    session_id = "pending"

    def on_partial(text: str) -> None:
        broadcast_event(
            "capture.partial",
            {"session_id": session_id, "text": text},
        )

    controller = live_transcription.LiveController.create(
        default_backend,
        on_partial=on_partial,
    )
    if controller is None:
        await websocket.send_json({"type": "unavailable"})
        await websocket.close(code=1000)
        return
    session_id = controller.id
    await websocket.send_json({"type": "ready", "session_id": session_id})
    broadcast_event("capture.streaming.started", {"session_id": session_id})

    completed = False
    try:
        while True:
            message = await websocket.receive()
            if message.get("type") == "websocket.disconnect":
                raise WebSocketDisconnect(message.get("code", 1000))
            chunk = message.get("bytes")
            if chunk is not None:
                if len(chunk) > _MAX_CHUNK_BYTES or len(chunk) % 4:
                    await websocket.send_json(
                        {"type": "error", "code": "INVALID_AUDIO_CHUNK"}
                    )
                    break
                controller.push(np.frombuffer(chunk, dtype="<f4"), sample_rate)
                continue
            raw = message.get("text") or "{}"
            try:
                command = json.loads(raw).get("type")
            except (json.JSONDecodeError, AttributeError):
                command = None
            if command == "cancel":
                controller.cancel()
                completed = True
                broadcast_event("capture.streaming.cancelled", {"session_id": session_id})
                await websocket.send_json({"type": "cancelled"})
                break
            if command == "stop":
                result = await asyncio.to_thread(controller.finish)
                completed = True
                if result is None or not result.text.strip():
                    await websocket.send_json({"type": "fallback"})
                else:
                    token = live_transcription.retain_result(result)
                    await websocket.send_json(
                        {
                            "type": "final",
                            "stream_token": token,
                            "text": result.text,
                            "model": result.model,
                        }
                    )
                broadcast_event("capture.streaming.finished", {"session_id": session_id})
                break
            await websocket.send_json({"type": "error", "code": "INVALID_COMMAND"})
    except WebSocketDisconnect:
        log.info("stream disconnected session_id=%s; batch fallback remains available", session_id)
    finally:
        if not completed:
            controller.cancel()
            broadcast_event("capture.streaming.cancelled", {"session_id": session_id})
        try:
            await websocket.close()
        except RuntimeError:
            pass
