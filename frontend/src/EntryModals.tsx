import { TagsInput } from '@mantine/core';
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { httpErrorToHuman } from '@/api/axios.ts';
import Badge from '@/elements/data-display/Badge.tsx';
import Alert from '@/elements/feedback/Alert.tsx';
import Spinner from '@/elements/feedback/Spinner.tsx';
import Checkbox from '@/elements/input/Checkbox.tsx';
import DateTimePicker from '@/elements/input/DateTimePicker.tsx';
import Switch from '@/elements/input/Switch.tsx';
import TextArea from '@/elements/input/TextArea.tsx';
import TextInput from '@/elements/input/TextInput.tsx';
import Divider from '@/elements/layout/Divider.tsx';
import Group from '@/elements/layout/Group.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import ConfirmationModal from '@/elements/modals/ConfirmationModal.tsx';
import { Modal } from '@/elements/modals/Modal.tsx';
import FormattedTimestamp from '@/elements/time/FormattedTimestamp.tsx';
import Code from '@/elements/typography/Code.tsx';
import Text from '@/elements/typography/Text.tsx';
import {
  deleteEntries,
  editEntries,
  type Entry,
  type EntryChanges,
  type Filter,
  getEntryHistory,
  type Json,
  type Log,
  type LogRow,
  pinEntries,
  previewEntries,
  redactEntries,
  type Target,
} from './api.ts';
import { ChangeDiff, changeStatus } from './ChangeDiff.tsx';
import {
  Actor,
  count,
  Field,
  isoToPicker,
  JsonBlock,
  pickerToIso,
  ReasonInput,
  referenceName,
  useFinish,
  usePage,
} from './common.tsx';

/** What an action applies to, before a filter has been turned into a counted target. */
export type Scope = { kind: 'rows'; rows: LogRow[] } | { kind: 'matching'; filter: Filter };

interface ActionProps {
  log: Log;
  scope: Scope;
  onClose: () => void;
}

/** Turns a scope into a target. For a filter this asks the panel how many entries it covers right now. */
function useTarget(log: Log, scope: Scope) {
  const { data, error } = useQuery({
    queryKey: ['dev.hungernet.activitymanager-preview', log, scope],
    queryFn: () => previewEntries(log, scope.kind === 'matching' ? scope.filter : {}),
    enabled: scope.kind === 'matching',
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: 0,
    refetchOnWindowFocus: false,
  });

  if (scope.kind === 'rows') {
    const target: Target = { kind: 'selected', uuids: scope.rows.map((row) => row.entry.uuid) };
    return { target, total: scope.rows.length, pinned: scope.rows.filter((row) => row.pinned).length, error: null };
  }

  const target: Target | null = data ? { kind: 'matching', filter: scope.filter, as_of: data.as_of } : null;
  return { target, total: data?.total ?? 0, pinned: data?.pinned ?? 0, error: error ? httpErrorToHuman(error) : null };
}

function ScopeNotice({
  scope,
  loading,
  total,
  error,
}: {
  scope: Scope;
  loading: boolean;
  total: number;
  error: string | null;
}) {
  if (error) return <Alert color='red'>{error}</Alert>;
  if (loading) return <Spinner.Centered />;
  if (scope.kind === 'rows') return null;

  const unfiltered = Object.values(scope.filter).every((value) => !value);
  return (
    <Alert color={unfiltered ? 'red' : 'yellow'}>
      {unfiltered
        ? `No filter is set. This applies to the whole log: ${count(total)}.`
        : `This applies to ${count(total)}.`}{' '}
      Entries logged from now on are not affected.
    </Alert>
  );
}

export function DeleteModal({ log, scope, onClose }: ActionProps) {
  const finish = useFinish();
  const { target, total, pinned, error } = useTarget(log, scope);
  const [reason, setReason] = useState('');

  const submit = async () => {
    if (!target) return;
    await finish(await deleteEntries(log, target, reason), 'deleted', 'kept because they are pinned');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title='Delete entries'
      confirm={target ? `Delete ${count(Math.max(total - pinned, 0))}` : 'Delete'}
      onConfirmed={submit}
    >
      <Stack>
        <ScopeNotice scope={scope} loading={!target} total={total} error={error} />
        {pinned > 0 && (
          <Text size='sm'>
            {pinned.toLocaleString()} pinned {pinned === 1 ? 'entry' : 'entries'} will be kept. Unpin first to delete.
          </Text>
        )}
        <Text size='sm'>The originals stay in the history, where you can restore or purge them.</Text>
        <ReasonInput value={reason} onChange={setReason} />
      </Stack>
    </ConfirmationModal>
  );
}

export function RedactModal({ log, scope, onClose }: ActionProps) {
  const finish = useFinish();
  const { target, total, error } = useTarget(log, scope);
  const [ip, setIp] = useState(false);
  const [allData, setAllData] = useState(false);
  const [fields, setFields] = useState<string[]>([]);
  const [keepOriginal, setKeepOriginal] = useState(false);
  const [reason, setReason] = useState('');

  const suggestions =
    scope.kind === 'rows'
      ? [...new Set(scope.rows.flatMap(({ entry }) => (isObject(entry.data) ? Object.keys(entry.data) : [])))].sort()
      : [];

  const submit = async () => {
    if (!target) return;
    const redaction = { ip, all_data: allData, fields: allData ? [] : fields, keep_original: keepOriginal };
    await finish(await redactEntries(log, target, redaction, reason), 'redacted');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title='Redact entries'
      confirm={target ? `Redact ${count(total)}` : 'Redact'}
      onConfirmed={submit}
    >
      <Stack>
        <ScopeNotice scope={scope} loading={!target} total={total} error={error} />
        <Checkbox label='Remove IP addresses' checked={ip} onChange={(event) => setIp(event.currentTarget.checked)} />
        <Checkbox
          label='Remove all data'
          checked={allData}
          onChange={(event) => setAllData(event.currentTarget.checked)}
        />
        {!allData && (
          <TagsInput
            label='Data fields to redact'
            description='Values become "[redacted]". Use dots for nested fields: server.name'
            placeholder='Type a field and press Enter'
            data={suggestions}
            value={fields}
            onChange={setFields}
            acceptValueOnBlur
          />
        )}
        <Switch
          label='Keep the originals in the history'
          description='Lets you undo this. Leave off when removing personal data or a leaked secret.'
          checked={keepOriginal}
          onChange={(event) => setKeepOriginal(event.currentTarget.checked)}
        />
        {!keepOriginal && (
          <Alert color='red'>
            This cannot be undone. Every copy of these entries in the history, from this and earlier actions, is erased
            too.
          </Alert>
        )}
        <ReasonInput value={reason} onChange={setReason} />
      </Stack>
    </ConfirmationModal>
  );
}

function isObject(value: Json): value is { [key: string]: Json } {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Edits one entry in full, or the event and address of several. */
export function EditModal({ log, scope, onClose }: ActionProps) {
  const single = scope.kind === 'rows' && scope.rows.length === 1 ? scope.rows[0].entry : null;

  return single ? (
    <EditOneModal log={log} entry={single} onClose={onClose} />
  ) : (
    <EditManyModal log={log} scope={scope} onClose={onClose} />
  );
}

function EditOneModal({ log, entry, onClose }: { log: Log; entry: Entry; onClose: () => void }) {
  const finish = useFinish();
  const originalData = JSON.stringify(entry.data, null, 2);
  const originalCreated = isoToPicker(entry.created);
  const [event, setEvent] = useState(entry.event);
  const [ip, setIp] = useState(entry.ip ?? '');
  const [data, setData] = useState(originalData);
  const [created, setCreated] = useState<string | null>(originalCreated);
  const [reason, setReason] = useState('');

  let parsed: Json | undefined;
  try {
    parsed = JSON.parse(data) as Json;
  } catch {
    parsed = undefined;
  }

  const submit = async () => {
    if (parsed === undefined) throw new Error('The data is not valid JSON.');

    // Only what was touched, so the exact time survives an edit to something else.
    const changes: EntryChanges = {};
    if (event !== entry.event) changes.event = event;
    if (ip.trim() !== (entry.ip ?? '')) changes.ip = ip.trim() || null;
    if (data !== originalData) changes.data = parsed;
    if (created && created !== originalCreated) changes.created = pickerToIso(created);
    if (Object.keys(changes).length === 0) return onClose();

    await finish(await editEntries(log, { kind: 'selected', uuids: [entry.uuid] }, changes, reason), 'edited');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title='Edit entry'
      size='lg'
      confirm='Save'
      confirmColor='blue'
      onConfirmed={submit}
    >
      <Stack>
        <TextInput label='Event' maxLength={255} value={event} onChange={(e) => setEvent(e.currentTarget.value)} />
        <TextInput label='IP address' placeholder='None' value={ip} onChange={(e) => setIp(e.currentTarget.value)} />
        <DateTimePicker label='Time' withSeconds value={created} onChange={setCreated} />
        <TextArea
          label='Data'
          autosize
          minRows={5}
          maxRows={18}
          spellCheck={false}
          styles={{ input: { fontFamily: 'var(--mantine-font-family-monospace)' } }}
          value={data}
          onChange={(e) => setData(e.currentTarget.value)}
          error={parsed === undefined ? 'Not valid JSON' : undefined}
        />
        <ReasonInput value={reason} onChange={setReason} />
      </Stack>
    </ConfirmationModal>
  );
}

function EditManyModal({ log, scope, onClose }: ActionProps) {
  const finish = useFinish();
  const { target, total, error } = useTarget(log, scope);
  const [event, setEvent] = useState('');
  const [changeIp, setChangeIp] = useState(false);
  const [ip, setIp] = useState('');
  const [reason, setReason] = useState('');

  const submit = async () => {
    if (!target) return;
    const changes: EntryChanges = {};
    if (event.trim()) changes.event = event.trim();
    if (changeIp) changes.ip = ip.trim() || null;
    await finish(await editEntries(log, target, changes, reason), 'edited');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title='Edit entries'
      confirm={target ? `Edit ${count(total)}` : 'Edit'}
      confirmColor='blue'
      onConfirmed={submit}
    >
      <Stack>
        <ScopeNotice scope={scope} loading={!target} total={total} error={error} />
        <TextInput
          label='New event'
          placeholder='Leave empty to keep each event'
          maxLength={255}
          value={event}
          onChange={(e) => setEvent(e.currentTarget.value)}
        />
        <Switch
          label='Change the IP address'
          checked={changeIp}
          onChange={(e) => setChangeIp(e.currentTarget.checked)}
        />
        {changeIp && (
          <TextInput
            label='New IP address'
            placeholder='Leave empty to remove it'
            value={ip}
            onChange={(e) => setIp(e.currentTarget.value)}
          />
        )}
        <ReasonInput value={reason} onChange={setReason} />
      </Stack>
    </ConfirmationModal>
  );
}

export function PinModal({ log, rows, onClose }: { log: Log; rows: LogRow[]; onClose: () => void }) {
  const finish = useFinish();
  const [note, setNote] = useState('');

  const submit = async () => {
    const uuids = rows.map((row) => row.entry.uuid);
    await finish(await pinEntries(log, uuids, note), 'pinned');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title='Pin entries'
      confirm={`Pin ${count(rows.length)}`}
      confirmColor='blue'
      onConfirmed={submit}
    >
      <Stack>
        <Text size='sm'>
          Pinned entries cannot be deleted here or by cleanup rules. A copy stays under Pins even after the panel's own
          retention removes them from the log.
        </Text>
        <TextInput
          label='Note'
          placeholder='Optional'
          maxLength={500}
          value={note}
          onChange={(e) => setNote(e.currentTarget.value)}
        />
      </Stack>
    </ConfirmationModal>
  );
}

export function DetailsModal({ log, entry, onClose }: { log: Log; entry: Entry; onClose: () => void }) {
  const { items, tableProps } = usePage(['entry-history', log, entry.uuid], (page, perPage) =>
    getEntryHistory(log, entry.uuid, page, perPage),
  );

  return (
    <Modal opened onClose={onClose} title='Entry details' size='xl'>
      <Stack>
        <Group gap='xl' align='flex-start'>
          <Field label='Event'>
            <Code>{entry.event}</Code>
          </Field>
          <Field label='Actor'>
            <Actor entry={entry} />
          </Field>
          {entry.subject && <Field label={log === 'team' ? 'Team' : 'Server'}>{referenceName(entry.subject)}</Field>}
          <Field label='IP address'>{entry.ip ?? 'None'}</Field>
          <Field label='Time'>
            <FormattedTimestamp timestamp={entry.created} precise />
          </Field>
        </Group>
        <Field label='Entry ID'>{entry.uuid}</Field>
        <JsonBlock value={entry.data} />

        <Divider label='Change history' />
        {tableProps.error && <Alert color='red'>{tableProps.error}</Alert>}
        {items?.length === 0 && (
          <Text size='sm' c='dimmed'>
            This entry has not been changed.
          </Text>
        )}
        {items?.map((change) => (
          <Stack key={change.id} gap='xs'>
            <Group gap='xs'>
              <Badge variant='light'>{change.action}</Badge>
              <Text size='sm'>
                {change.actor_name}, <FormattedTimestamp timestamp={change.created} />
              </Text>
              {changeStatus(change)}
            </Group>
            {change.reason && <Text size='sm'>{change.reason}</Text>}
            <ChangeDiff change={change} />
          </Stack>
        ))}
      </Stack>
    </Modal>
  );
}
