from __future__ import annotations

import asyncio
import io
import logging
from typing import Optional

from fastapi import APIRouter, BackgroundTasks, Form, HTTPException, Request

from .. import db, native_capture, settings, transcription_pipeline, transcription_service
from ..events import broadcast_event
from ..errors import ApiProblem
from ..enrichment_service import enrich_saved_note
from ..schemas import (
    CaptureStatusResponse,
    CaptureStopAndSaveRequest,
    TranscribeResponse,
)
from ..services import auto_export_if_enabled


router = APIRouter()
log = logging.getLogger("voice.sidecar")


async def _stop_and_transcribe(
    *,
    language: Optional[str],
    keep_audio: bool,
    enrich: bool,
    request_id: str,
):
    try:
        wav, _duration = await asyncio.to_thread(native_capture.stop_wav)
    except native_capture.CaptureError as e:
        raise HTTPException(status_code=409, detail=str(e))
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))

    if not wav:
        raise ApiProblem(
            code="AUDIO_EMPTY",
            message="The recording contained no audio samples.",
            status_code=400,
        )

    try:
        result = await transcription_pipeline.run(
            source=io.BytesIO(wav),
            filename="audio.wav",
            language=language,
            keep_audio=keep_audio,
            enrich=enrich,
            request_id=request_id,
            precomputed_result=native_capture.consume_live_result(),
        )
    except transcription_service.AudioInputError as e:
        raise ApiProblem(code=e.code, message=str(e), status_code=400) from e
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))

    return result


@router.get("/capture/status", response_model=CaptureStatusResponse)
def capture_status() -> CaptureStatusResponse:
    return CaptureStatusResponse(recording=native_capture.is_recording())


@router.post("/capture/start", response_model=CaptureStatusResponse)
def capture_start() -> CaptureStatusResponse:
    try:
        native_capture.start()
    except native_capture.CaptureError as e:
        raise HTTPException(status_code=409, detail=str(e))
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))
    return CaptureStatusResponse(recording=True)


@router.post("/capture/cancel", response_model=CaptureStatusResponse)
def capture_cancel() -> CaptureStatusResponse:
    native_capture.cancel()
    return CaptureStatusResponse(recording=False)


@router.post("/capture/stop", response_model=TranscribeResponse)
async def capture_stop(
    request: Request,
    language: Optional[str] = Form(default=None),
    keep_audio: bool = Form(default=True),
    enrich: bool = Form(default=True),
) -> TranscribeResponse:
    result = await _stop_and_transcribe(
        language=language,
        keep_audio=keep_audio,
        enrich=enrich,
        request_id=request.state.request_id,
    )
    return transcription_pipeline.response(result, request_id=request.state.request_id)


@router.post("/capture/stop-and-save")
async def capture_stop_and_save(
    req: CaptureStopAndSaveRequest,
    request: Request,
    background_tasks: BackgroundTasks,
) -> dict:
    pipeline_result = await _stop_and_transcribe(
        language=req.language,
        keep_audio=req.keep_audio,
        enrich=req.enrich,
        request_id=request.state.request_id,
    )
    result = pipeline_result.transcript
    if not pipeline_result.enrichment_status.ok and pipeline_result.enrichment_status.requested:
        log.info(
            "saving note without enrichment request_id=%s reason=%s",
            request.state.request_id,
            pipeline_result.enrichment_status.code,
        )
    if not result.text.strip():
        raise HTTPException(status_code=400, detail="empty transcript")

    s = settings.get()
    note = db.create_note(
        title=result.title,
        transcript=result.text,
        transcript_raw=result.text_raw,
        transcription_meta={
            "request_id": request.state.request_id,
            "profile": s.transcription_profile,
            "segments": [
                {
                    "start": segment.start,
                    "end": segment.end,
                    "avg_logprob": segment.avg_logprob,
                    "no_speech_prob": segment.no_speech_prob,
                    "compression_ratio": segment.compression_ratio,
                }
                for segment in result.segments
            ],
        },
        language=result.language,
        model=result.model,
        mode=req.mode,
        duration_sec=result.duration,
        audio_path=result.audio_path or None,
        tags=pipeline_result.tags,
        todos=pipeline_result.todos,
        smart_metadata=pipeline_result.metadata,
        auto_folder_from_metadata=s.auto_organize_enabled,
        auto_folder_min_confidence=s.auto_organize_min_confidence,
    )
    auto_export_if_enabled()
    payload = note.to_dict()
    if note.folder_id:
        folder = db.get_folder(note.folder_id)
        if folder:
            broadcast_event("folder.updated", folder.to_dict())
    broadcast_event("note.created", payload)
    if not req.enrich:
        background_tasks.add_task(enrich_saved_note, note.id)
    return payload
