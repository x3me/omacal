-- Invitations hidden from the tray without sending a reply (#238).
--
-- Keyed by `events.id` with `ON DELETE CASCADE` (`foreign_keys` is ON on
-- every connection in `omacal_store`): an in-place sync `UPDATE` keeps the
-- rowid and therefore the dismissal, while deleting the event, its series,
-- its calendar or its account drops the dismissal automatically so a later
-- event reusing that SQLite rowid is never silenced.
CREATE TABLE dismissed_invites (
  event_id        INTEGER NOT NULL PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE,
  dismissed_at_ms INTEGER NOT NULL
);
