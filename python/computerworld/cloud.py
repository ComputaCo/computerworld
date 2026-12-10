"""Hosted ComputerWorld API client re-exported under ``computerworld.cloud``."""
from __future__ import annotations

import pathlib
import sys

# Support both editable source checkouts (python/src/computerworld_cloud) and installed wheel.
_SRC = pathlib.Path(__file__).resolve().parents[1] / "src"
if _SRC.is_dir() and str(_SRC) not in sys.path:
    sys.path.insert(0, str(_SRC))

from computerworld_cloud import (  # noqa: E402, F401
    DEFAULT_BASE_URL,
    ActionFailed,
    Agent,
    ApiError,
    AuthenticationError,
    Browser,
    BrowserSession,
    Client,
    ComputerWorldError,
    ConflictError,
    ConnectionFailed,
    ElementNotFound,
    Environment,
    Frame,
    NotFoundError,
    PermissionDeniedError,
    RateLimitError,
    Screenshot,
    ServerError,
    center,
    find_element,
    find_elements,
)
