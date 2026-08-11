"""Stable API errors shared by routes, the daemon, and the desktop client."""

from __future__ import annotations

from dataclasses import dataclass


@dataclass
class ApiProblem(Exception):
    code: str
    message: str
    status_code: int = 400
    retryable: bool = False

    def __str__(self) -> str:
        return self.message


def problem_body(problem: ApiProblem, request_id: str) -> dict:
    return {
        # Keep detail for compatibility with existing FastAPI clients.
        "detail": problem.message,
        "error": {
            "code": problem.code,
            "message": problem.message,
            "request_id": request_id,
            "retryable": problem.retryable,
        },
    }
