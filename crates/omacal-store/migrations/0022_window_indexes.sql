-- Indexes for the reads every view and the tray make. Additions only: no row
-- changes, and SQLite builds them in one pass over `events`.
--
-- `events_in_window` reads three disjoint shapes: every series master, every
-- event overlapping the window, and every exception whose original slot does.
-- With the three folded into one `OR`, SQLite walked every event in every
-- selected calendar and looked each one up in the table to test
-- `recurrence`. Each branch now has an index of its own.

-- Series masters, whatever their dates.
CREATE INDEX idx_events_masters ON events (calendar_id)
  WHERE recurrence IS NOT NULL;

-- Exceptions, by the slot they replace.
CREATE INDEX idx_events_exc_orig ON events (calendar_id, original_start_utc)
  WHERE recurring_event_id IS NOT NULL;

-- Unanswered invitations, for the tray and the announcement pass.
CREATE INDEX idx_events_needs_action ON events (calendar_id, end_utc)
  WHERE self_response = 'needsAction';
