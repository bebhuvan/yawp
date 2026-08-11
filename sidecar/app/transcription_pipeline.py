"""One orchestration path for uploaded and sidecar-captured audio."""

from __future__ import annotations

import asyncio
import logging
from dataclasses import dataclass
from typing import BinaryIO, Optional

from . import transcription_service
from .asr import TranscriptResult
from .runtime import default_backend, run_in_asr
from .schemas import EnrichmentStatus, TranscribeResponse


log = logging.getLogger("voice.transcription")


@dataclass
class PipelineResult:
    transcript: transcription_service.TranscriptionOutput
    tags: list[str]
    todos: list[dict]
    metadata: dict
    enrichment_status: EnrichmentStatus


async def run(
    *,
    source: BinaryIO,
    filename: str,
    language: Optional[str],
    keep_audio: bool,
    enrich: bool,
    request_id: str,
    precomputed_result: TranscriptResult | None = None,
) -> PipelineResult:
    transcript = await run_in_asr(
        transcription_service.transcribe_file,
        backend=default_backend,
        source=source,
        filename=filename,
        language=language,
        keep_audio=keep_audio,
        enrich=False,
        precomputed_result=precomputed_result,
    )

    tags: list[str] = []
    todos: list[dict] = []
    metadata: dict = {}
    enrichment_status = EnrichmentStatus(requested=enrich, ok=not enrich)
    if enrich:
        loop = asyncio.get_running_loop()
        try:
            tags, todos, metadata = await loop.run_in_executor(
                None,
                lambda: transcription_service.enrich_text(
                    transcript.text,
                    title=transcript.title,
                ),
            )
            enrichment_status = EnrichmentStatus(requested=True, ok=True)
        except Exception as error:
            log.warning(
                "enrichment failed request_id=%s error=%s",
                request_id,
                type(error).__name__,
                exc_info=True,
            )
            enrichment_status = EnrichmentStatus(
                requested=True,
                ok=False,
                code=type(error).__name__,
                message=str(error)[:200] or "enrichment failed",
            )
    return PipelineResult(transcript, tags, todos, metadata, enrichment_status)


def response(result: PipelineResult, *, request_id: str) -> TranscribeResponse:
    transcript = result.transcript
    return TranscribeResponse(
        request_id=request_id,
        text=transcript.text,
        text_raw=transcript.text_raw,
        title=transcript.title,
        language=transcript.language,
        duration=transcript.duration,
        model=transcript.model,
        segments=[
            {
                "start": segment.start,
                "end": segment.end,
                "text": segment.text,
                "avg_logprob": segment.avg_logprob,
                "no_speech_prob": segment.no_speech_prob,
                "compression_ratio": segment.compression_ratio,
            }
            for segment in transcript.segments
        ],
        audio_path=transcript.audio_path,
        tags=result.tags,
        todos=result.todos,
        smart_metadata=result.metadata,
        enrichment_status=result.enrichment_status,
    )
