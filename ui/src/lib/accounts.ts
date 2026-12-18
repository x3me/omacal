import { invoke } from '@tauri-apps/api/core';

/** One connected account, as `accounts::list_accounts` shapes it. */
export type Account = {
  id: number;
  email: string;
  provider: string; // 'google' | 'caldav' | 'webcal'
  /** A CalDAV account's server and login name, for the Reconnect form to fill
   *  in; null for Google and feeds. Optional: older stubs leave them out. */
  serverUrl?: string | null;
  username?: string | null;
  /** The server stopped accepting this account's password. */
  needsReconnect?: boolean;
};

/** iCloud's CalDAV address (`omacal_caldav::ICLOUD_BASE`): an account there
 *  reconnects with the iCloud-worded form. */
export const ICLOUD_BASE = 'https://caldav.icloud.com/';

/** The host of the server a connection to `serverUrl` under `email` would
 *  replace, or `null` when it replaces none.
 *
 *  A CalDAV account is keyed by its email, so connecting the same one to
 *  another server moves the account there, and the calendars of the first
 *  leave OmaCal (`record_collections`). Another *server* by the backend's own
 *  rule (`same_site`): another host, unless the two share their last two
 *  labels, as iCloud's partitions do. An address still being typed is no
 *  server yet. */
export function replacedServer(rows: Account[], email: string, serverUrl: string): string | null {
  const host = (url: string | null | undefined) => {
    try {
      return new URL((url ?? '').trim()).hostname || null;
    } catch {
      return null;
    }
  };
  const site = (h: string) => h.split('.').slice(-2).join('.');
  const row = rows.find((a) => a.provider === 'caldav' && a.email === email.trim());
  const was = host(row?.serverUrl);
  const now = host(serverUrl);
  return was !== null && now !== null && site(was) !== site(now) ? was : null;
}

/** Subscribes to a public read-only WebCal feed (`webcal://` or `https://`).
 *  Resolves to the calendar id the feed syncs into. */
export const subscribeWebcal = (url: string, name?: string) =>
  invoke<number>('subscribe_webcal', { url, name: name ?? null });

export const listAccounts = () => invoke<Account[]>('list_accounts');

/** Signs an account out: revokes the Google grant (best-effort), clears the
 *  keyring entry, and deletes the account's local data — calendars, events,
 *  tasks. Resolves to the accounts that remain. */
export const signOut = (accountId: number) => invoke<Account[]>('sign_out', { accountId });
