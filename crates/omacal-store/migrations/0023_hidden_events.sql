-- Events hidden from OmaCal without answering them (2026-12-22): an
-- invitation the user never asked for, which removing would decline. On
-- Google a guest's delete tells the organizer they declined, which for spam
-- confirms the address is read; nothing in the Calendar API hides one
-- quietly. This is OmaCal's own record, and nothing leaves the machine.
--
-- Keyed by the calendar and the event's Google id (the series' id for a
-- repeating one), not by `events.id` as `dismissed_invites` is: a hidden
-- invitation the organizer cancels is deleted by sync, and a rowid key would
-- go with it, bringing the meeting back as a "Cancelled" notice in the tray.
-- A Google id is never reused for another event in the same calendar, so a
-- row outliving its event hides nothing else. The calendar going takes the
-- row with it.
CREATE TABLE hidden_events (
  calendar_id   INTEGER NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
  gid           TEXT NOT NULL,
  hidden_at_ms  INTEGER NOT NULL,
  PRIMARY KEY (calendar_id, gid)
);
