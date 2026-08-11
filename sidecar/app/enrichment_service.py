"""Background enrichment for already-durable notes.

Core dictation must be saved or pasted before optional tagging, todo extraction,
smart metadata, network calls, or export work begins.
"""

from __future__ import annotations

import logging

from . import db, settings, transcription_service
from .events import broadcast_event
from .services import auto_export_if_enabled


log = logging.getLogger("voice.enrichment")


def enrich_saved_note(note_id: str) -> None:
    note = db.get_note(note_id)
    if not note:
        return
    try:
        tags, todos, metadata = transcription_service.enrich_text(
            note.transcript,
            title=note.title,
            tags=note.tags or None,
            todos=note.todos or None,
        )
        updated = db.update_note(
            note_id,
            tags=tags,
            todos=todos,
            smart_metadata=metadata,
        )
        if not updated:
            return
        current = settings.get()
        if current.auto_organize_enabled:
            updated = db.auto_assign_folder_from_metadata(
                note_id,
                metadata,
                min_confidence=current.auto_organize_min_confidence,
            ) or updated
        auto_export_if_enabled()
        broadcast_event("note.updated", updated.to_dict())
    except Exception:
        log.exception("background enrichment failed note_id=%s", note_id)
