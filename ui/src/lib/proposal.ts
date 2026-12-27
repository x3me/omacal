import { invoke } from '@tauri-apps/api/core';

/** A guest's proposed new time beside the meeting it is for, as
 *  `proposal::Proposal` serialises. */
export type Proposal = {
  event_id: number;
  calendar_id: number;
  title: string | null;
  /** When the meeting is now, off the calendar rather than the file. */
  start_ms: number;
  end_ms: number;
  proposed_start_ms: number;
  proposed_end_ms: number;
  /** One date of a series: only that date moves. */
  repeats: boolean;
  from_name: string | null;
  from_email: string | null;
  from_is_guest: boolean;
  /** Whether the move emails the guests. */
  mails_guests: boolean;
};

/** The proposal in a calendar file, or `null` when the file is anything else.
 *  Rejects, in words for the user, for a proposal that cannot be shown beside
 *  its meeting: one not on their calendars, one that is not theirs to move. */
export const readIcsProposal = (path: string) =>
  invoke<Proposal | null>('read_ics_proposal', { path });
