import { axiosInstance } from '@/api/axios.ts';

export const baseUrl = '/api/admin/extensions/dev.hungernet.activitymanager';

export type Log = 'admin' | 'server' | 'team' | 'user';

export const logLabels: Record<Log, string> = { admin: 'Admin', server: 'Servers', team: 'Teams', user: 'Users' };

export type Json = string | number | boolean | null | Json[] | { [key: string]: Json };

export interface Reference {
  uuid: string;
  name: string | null;
}

export interface Entry {
  uuid: string;
  event: string;
  ip: string | null;
  data: Json;
  created: string;
  user: Reference | null;
  impersonator: Reference | null;
  api_key: Reference | null;
  admin_api_key?: Reference | null;
  schedule?: Reference | null;
  subject?: Reference | null;
}

export interface LogRow {
  entry: Entry;
  pinned: boolean;
  changes: number;
}

export interface Change {
  id: number;
  log: Log;
  entry_uuid: string;
  before: Entry | null;
  after: Entry | null;
  undone: string | null;
  purged: string | null;
  batch_uuid: string;
  action: string;
  actor_name: string;
  reason: string | null;
  created: string;
}

export interface Batch {
  uuid: string;
  action: 'edit' | 'redact' | 'delete' | 'undo' | 'purge' | 'rule';
  log: Log | null;
  actor_name: string;
  reason: string | null;
  details: { [key: string]: Json };
  entry_count: number;
  undoable: number;
  undone: number;
  purged: number;
  created: string;
}

export interface Pin {
  log: Log;
  entry: Entry;
  note: string | null;
  actor_name: string;
  in_log: boolean;
  created: string;
}

export interface RuleOptions {
  name: string;
  enabled: boolean;
  log: Log;
  event_pattern: string;
  older_than_days: number;
  keep_restorable: boolean;
}

export interface Rule extends RuleOptions {
  uuid: string;
  last_run: string | null;
  last_deleted: number;
}

export interface Filter {
  search?: string;
  event?: string;
  actor?: string;
  subject?: string;
  ip?: string;
  from?: string;
  to?: string;
}

export type Target = { kind: 'selected'; uuids: string[] } | { kind: 'matching'; filter: Filter; as_of: string };

export interface EntryChanges {
  event?: string;
  ip?: string | null;
  data?: Json;
  created?: string;
}

export interface Redaction {
  ip: boolean;
  fields: string[];
  all_data: boolean;
  keep_original: boolean;
}

export interface Outcome {
  affected: number;
  skipped: number;
}

interface RawPagination<T> {
  total: number;
  per_page: number;
  page: number;
  data: T[];
}

/** Panels before 1.3.0 have no team log. */
export const getLogs = async () => (await axiosInstance.get<{ logs: Log[] }>(`${baseUrl}/logs`)).data.logs;

async function getPage<T>(path: string, key: string, params: object): Promise<Pagination<T>> {
  const { data } = await axiosInstance.get<Record<string, RawPagination<T>>>(`${baseUrl}${path}`, { params });
  const { total, per_page: perPage, page, data: items } = data[key];

  return { total, perPage, page, data: items };
}

async function send<T>(path: string, body: object, method: 'post' | 'put' | 'delete' = 'post'): Promise<T> {
  const { data } = await axiosInstance.request<T>({ url: `${baseUrl}${path}`, method, data: body });
  return data;
}

export const getEntries = (log: Log, filter: Filter, page: number, perPage: number) =>
  getPage<LogRow>(`/entries/${log}`, 'entries', { ...filter, page, per_page: perPage });

export const previewEntries = (log: Log, filter: Filter) =>
  send<{ as_of: string; total: number; pinned: number }>(`/entries/${log}/preview`, filter);

export const editEntries = (log: Log, target: Target, changes: EntryChanges, reason: string) =>
  send<Outcome>(`/entries/${log}/edit`, { target, changes, reason });

export const redactEntries = (log: Log, target: Target, redaction: Redaction, reason: string) =>
  send<Outcome>(`/entries/${log}/redact`, { target, redaction, reason });

export const deleteEntries = (log: Log, target: Target, reason: string) =>
  send<Outcome>(`/entries/${log}/delete`, { target, reason });

export const pinEntries = (log: Log, uuids: string[], note: string) =>
  send<Outcome>(`/entries/${log}/pin`, { uuids, note });

export const unpinEntries = (log: Log, uuids: string[]) => send<Outcome>(`/entries/${log}/unpin`, { uuids });

export const getEntryHistory = (log: Log, entry: string, page: number, perPage: number) =>
  getPage<Change>(`/entries/${log}/${entry}/history`, 'changes', { page, per_page: perPage });

export const getPins = (page: number, perPage: number) => getPage<Pin>('/pins', 'pins', { page, per_page: perPage });

export const getHistory = (page: number, perPage: number) =>
  getPage<Batch>('/history', 'batches', { page, per_page: perPage });

export const getBatchChanges = (batch: string, page: number, perPage: number) =>
  getPage<Change>(`/history/${batch}/changes`, 'changes', { page, per_page: perPage });

export const undoBatch = (batch: string, reason: string) => send<Outcome>(`/history/${batch}/undo`, { reason });

export const purgeBatch = (batch: string, reason: string) => send<Outcome>(`/history/${batch}/purge`, { reason });

export const purgeHistory = (olderThanDays: number, reason: string) =>
  send<Outcome>('/history/purge', { older_than_days: olderThanDays, reason });

export const getRules = async () => (await axiosInstance.get<{ rules: Rule[] }>(`${baseUrl}/rules`)).data.rules;

export const previewRule = (rule: RuleOptions) => send<{ total: number }>('/rules/preview', rule);

export const saveRule = (uuid: string | null, rule: RuleOptions) =>
  uuid ? send(`/rules/${uuid}`, rule, 'put') : send('/rules', rule);

export const deleteRule = (uuid: string) => send(`/rules/${uuid}`, {}, 'delete');

export const runRule = (uuid: string) => send<Outcome>(`/rules/${uuid}/run`, {});

/** A plain link, so the browser streams the file to disk instead of holding it in memory. */
export function exportUrl(log: Log, filter: Filter, format: 'csv' | 'json'): string {
  const params = new URLSearchParams({ format });
  for (const [key, value] of Object.entries(filter)) {
    if (value) params.set(key, value);
  }

  return `${baseUrl}/entries/${log}/export?${params}`;
}
