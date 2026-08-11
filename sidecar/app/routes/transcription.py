from __future__ import annotations

from typing import Optional

from fastapi import APIRouter, File, Form, HTTPException, Request, UploadFile

from .. import live_transcription, transcription_pipeline, transcription_service
from ..errors import ApiProblem
from ..schemas import TranscribeResponse


router = APIRouter()
@router.post("/transcribe", response_model=TranscribeResponse)
async def transcribe(
    request: Request,
    audio: UploadFile = File(...),
    language: Optional[str] = Form(default=None),
    keep_audio: bool = Form(default=True),
    enrich: bool = Form(default=True),
    stream_token: Optional[str] = Form(default=None),
) -> TranscribeResponse:
    request_id = request.state.request_id
    try:
        result = await transcription_pipeline.run(
            source=audio.file,
            filename=audio.filename or "audio.wav",
            language=language,
            keep_audio=keep_audio,
            enrich=enrich,
            request_id=request_id,
            precomputed_result=live_transcription.consume_result(stream_token),
        )
    except transcription_service.AudioInputError as e:
        raise ApiProblem(code=e.code, message=str(e), status_code=400) from e
    except Exception as e:
        raise HTTPException(status_code=500, detail=str(e))

    return transcription_pipeline.response(result, request_id=request_id)
