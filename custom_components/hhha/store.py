"""The stored layout and its revisions (spec §3.4)."""

from __future__ import annotations

from collections.abc import Callable
from copy import deepcopy
from typing import Any, TypedDict

from homeassistant.core import CALLBACK_TYPE, HomeAssistant, callback
from homeassistant.helpers.storage import Store
from homeassistant.util import dt as dt_util

from .const import MAX_REVISIONS, STORAGE_KEY, STORAGE_VERSION


class Revision(TypedDict):
    """One saved layout."""

    revision: int
    saved_at: str
    layout: dict[str, Any]


class StoreData(TypedDict):
    """Content of the storage file; revisions are in ascending order."""

    revisions: list[Revision]


class LayoutStore:
    """The layout revisions, kept in Home Assistant's own storage.

    Layouts are saved as given: callers validate first (BR-05).
    """

    def __init__(self, hass: HomeAssistant) -> None:
        """Create the store; `async_load` must run before anything else."""
        self._store: Store[StoreData] = Store(hass, STORAGE_VERSION, STORAGE_KEY)
        self._revisions: list[Revision] = []
        self._listeners: list[Callable[[], None]] = []

    async def async_load(self) -> None:
        """Read the revisions from storage."""
        data = await self._store.async_load()
        self._revisions = list(data["revisions"]) if data else []

    def current(self) -> Revision | None:
        """Return the highest revision, or None when nothing was saved."""
        return self._revisions[-1] if self._revisions else None

    @callback
    def add_listener(self, listener: Callable[[], None]) -> CALLBACK_TYPE:
        """Call `listener` after every save; returns a callback that removes it."""
        self._listeners.append(listener)

        @callback
        def remove() -> None:
            self._listeners.remove(listener)

        return remove

    def get(self, revision: int) -> Revision | None:
        """Return the given revision, or None when it is not kept."""
        for entry in self._revisions:
            if entry["revision"] == revision:
                return entry
        return None

    async def save(self, layout: dict[str, Any]) -> int:
        """Save the layout as the next revision and return its number.

        Only the newest `MAX_REVISIONS` revisions are kept. The listeners are
        called once the revisions are written.
        """
        current = self.current()
        number = current["revision"] + 1 if current else 1
        entry = Revision(
            revision=number,
            saved_at=dt_util.utcnow().isoformat(),
            layout=deepcopy(layout),
        )
        self._revisions = [*self._revisions, entry][-MAX_REVISIONS:]
        await self._store.async_save({"revisions": self._revisions})
        for listener in list(self._listeners):
            listener()
        return number
