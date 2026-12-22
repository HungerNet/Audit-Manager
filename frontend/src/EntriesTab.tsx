import {
  faDownload,
  faEllipsisVertical,
  faEraser,
  faEye,
  faFilterCircleXmark,
  faLayerGroup,
  faPen,
  faThumbtack,
  faTrash,
} from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { MenuItem } from '@mantine/core';
import { useDebouncedValue } from '@mantine/hooks';
import { ReactNode, useMemo, useState } from 'react';
import ActionBar from '@/elements/ActionBar.tsx';
import ActionIcon from '@/elements/buttons/ActionIcon.tsx';
import Button from '@/elements/buttons/Button.tsx';
import Badge from '@/elements/data-display/Badge.tsx';
import Table, {
  TableData,
  TableRow,
  TableSelectionCell,
  tableSelectionHeader,
} from '@/elements/data-display/Table.tsx';
import DateTimePicker from '@/elements/input/DateTimePicker.tsx';
import TextInput from '@/elements/input/TextInput.tsx';
import Group from '@/elements/layout/Group.tsx';
import SegmentedControl from '@/elements/layout/SegmentedControl.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import Menu from '@/elements/overlays/Menu.tsx';
import Tooltip from '@/elements/overlays/Tooltip.tsx';
import FormattedTimestamp from '@/elements/time/FormattedTimestamp.tsx';
import Code from '@/elements/typography/Code.tsx';
import RedactedText from '@/elements/typography/RedactedText.tsx';
import Text from '@/elements/typography/Text.tsx';
import { useTableSelection } from '@/plugins/selection/useTableSelection.ts';
import { exportUrl, type Filter, getEntries, type Log, logLabels, type LogRow, logs, unpinEntries } from './api.ts';
import { Actor, pickerToIso, referenceName, useFinish, usePage } from './common.tsx';
import { DeleteModal, DetailsModal, EditModal, PinModal, RedactModal, type Scope } from './EntryModals.tsx';

type Dialog =
  | { kind: 'edit' | 'redact' | 'delete'; scope: Scope }
  | { kind: 'pin'; rows: LogRow[] }
  | { kind: 'details'; row: LogRow };

const emptyFilters = {
  search: '',
  event: '',
  actor: '',
  subject: '',
  ip: '',
  from: null as string | null,
  to: null as string | null,
};

const rowKey = (row: LogRow) => row.entry.uuid;

export default function EntriesTab() {
  const finish = useFinish();
  const [log, setLog] = useState<Log>('admin');
  const [filters, setFilters] = useState(emptyFilters);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const hasSubject = log === 'server' || log === 'team';

  // A subject typed for another log is hidden here, so it must not filter unseen.
  const filter = useMemo<Filter>(() => {
    const text = (value: string) => value.trim() || undefined;
    return {
      search: text(filters.search),
      event: text(filters.event),
      actor: text(filters.actor),
      subject: hasSubject ? text(filters.subject) : undefined,
      ip: text(filters.ip),
      from: pickerToIso(filters.from),
      to: pickerToIso(filters.to),
    };
  }, [filters, hasSubject]);
  const [shownFilter] = useDebouncedValue(filter, 300);
  const settled = JSON.stringify(filter) === JSON.stringify(shownFilter);

  const { items, total, tableProps } = usePage(['entries', log, shownFilter], (page, perPage) =>
    getEntries(log, shownFilter, page, perPage),
  );
  const selection = useTableSelection<LogRow>({ items, identify: rowKey });
  const selected = [...selection.selected.values()];

  const close = () => setDialog(null);
  const setText =
    (key: 'search' | 'event' | 'actor' | 'subject' | 'ip') => (event: { currentTarget: { value: string } }) => {
      const { value } = event.currentTarget;
      setFilters((current) => ({ ...current, [key]: value }));
    };
  const switchLog = (next: string) => {
    selection.clear();
    setLog(next as Log);
  };
  const unpin = async (rows: LogRow[]) => finish(await unpinEntries(log, rows.map(rowKey)), 'unpinned');

  return (
    <Stack>
      <Group justify='space-between'>
        <SegmentedControl
          value={log}
          onChange={switchLog}
          data={logs.map((value) => ({ value, label: logLabels[value] }))}
        />
        <Group gap='xs'>
          <Menu position='bottom-end'>
            <Menu.Target>
              <Button variant='default' disabled={!settled} leftSection={<FontAwesomeIcon icon={faDownload} />}>
                Export
              </Button>
            </Menu.Target>
            <Menu.Dropdown>
              <MenuItem component='a' href={exportUrl(log, shownFilter, 'csv')} download>
                CSV
              </MenuItem>
              <MenuItem component='a' href={exportUrl(log, shownFilter, 'json')} download>
                JSON
              </MenuItem>
            </Menu.Dropdown>
          </Menu>
          <Menu position='bottom-end'>
            <Menu.Target>
              <Button
                variant='default'
                disabled={!settled || total === 0}
                leftSection={<FontAwesomeIcon icon={faLayerGroup} />}
              >
                All matching ({total.toLocaleString()})
              </Button>
            </Menu.Target>
            <Menu.Dropdown>
              <ScopeItems onSelect={(kind) => setDialog({ kind, scope: { kind: 'matching', filter: shownFilter } })} />
            </Menu.Dropdown>
          </Menu>
        </Group>
      </Group>

      <div className='grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-3'>
        <TextInput
          label='Search event and data'
          placeholder='Any text'
          value={filters.search}
          onChange={setText('search')}
        />
        <TextInput label='Event' placeholder='server:file.*' value={filters.event} onChange={setText('event')} />
        <TextInput label='Actor' placeholder='Username or ID' value={filters.actor} onChange={setText('actor')} />
        {hasSubject && (
          <TextInput
            label={log === 'team' ? 'Team' : 'Server'}
            placeholder='Name or ID'
            value={filters.subject}
            onChange={setText('subject')}
          />
        )}
        <TextInput
          label='IP address'
          placeholder='203.0.113.7 or 10.0.0.0/8'
          value={filters.ip}
          onChange={setText('ip')}
        />
        <DateTimePicker
          label='From'
          placeholder='Any time'
          clearable
          value={filters.from}
          onChange={(from) => setFilters((current) => ({ ...current, from }))}
        />
        <DateTimePicker
          label='To'
          placeholder='Any time'
          clearable
          value={filters.to}
          onChange={(to) => setFilters((current) => ({ ...current, to }))}
        />
      </div>
      <Group justify='space-between'>
        <Text size='xs' c='dimmed'>
          {hasSubject ? `Event, actor, and ${log}` : 'Event and actor'} must match in full. Use * as a wildcard.
        </Text>
        {Object.values(filter).some(Boolean) && (
          <Button
            variant='subtle'
            size='xs'
            leftSection={<FontAwesomeIcon icon={faFilterCircleXmark} />}
            onClick={() => setFilters(emptyFilters)}
          >
            Clear filters
          </Button>
        )}
      </Group>

      <Table
        columns={[
          tableSelectionHeader({
            checked: selection.allSelected,
            indeterminate: selected.length > 0 && !selection.allSelected,
            onChange: (checked) => (checked ? selection.selectAll() : selection.clear()),
          }),
          'Actor',
          'Event',
          ...(hasSubject ? [log === 'team' ? 'Team' : 'Server'] : []),
          'IP',
          'When',
          '',
        ]}
        {...tableProps}
      >
        {items?.map((row) => (
          <TableRow key={rowKey(row)}>
            <TableSelectionCell
              id={rowKey(row)}
              checked={selection.selected.has(rowKey(row))}
              onChange={(checked, range) => selection.toggle(row, checked, range)}
            />
            <TableData>
              <Actor entry={row.entry} />
            </TableData>
            <TableData>
              <Group gap={6} wrap='nowrap'>
                <Code>{row.entry.event}</Code>
                {row.changes > 0 && (
                  <Badge size='sm' color='yellow' variant='light'>
                    Edited
                  </Badge>
                )}
                {row.pinned && (
                  <Tooltip label='Pinned'>
                    <FontAwesomeIcon icon={faThumbtack} />
                  </Tooltip>
                )}
              </Group>
            </TableData>
            {hasSubject && <TableData>{referenceName(row.entry.subject)}</TableData>}
            <TableData>
              <Code>{row.entry.ip ? <RedactedText value={row.entry.ip} /> : 'N/A'}</Code>
            </TableData>
            <TableData>
              <FormattedTimestamp timestamp={row.entry.created} />
            </TableData>
            <TableData>
              <Group gap={4} justify='right' wrap='nowrap'>
                <ActionIcon
                  variant='subtle'
                  aria-label='View details'
                  onClick={() => setDialog({ kind: 'details', row })}
                >
                  <FontAwesomeIcon icon={faEye} />
                </ActionIcon>
                <Menu position='bottom-end'>
                  <Menu.Target>
                    <ActionIcon variant='subtle' color='gray' aria-label='More actions'>
                      <FontAwesomeIcon icon={faEllipsisVertical} />
                    </ActionIcon>
                  </Menu.Target>
                  <Menu.Dropdown>
                    <ScopeItems onSelect={(kind) => setDialog({ kind, scope: { kind: 'rows', rows: [row] } })}>
                      <Menu.Item
                        leftSection={<FontAwesomeIcon icon={faThumbtack} />}
                        onClick={() => (row.pinned ? unpin([row]) : setDialog({ kind: 'pin', rows: [row] }))}
                      >
                        {row.pinned ? 'Unpin' : 'Pin'}
                      </Menu.Item>
                    </ScopeItems>
                  </Menu.Dropdown>
                </Menu>
              </Group>
            </TableData>
          </TableRow>
        ))}
      </Table>

      <ActionBar opened={selected.length > 0 && !dialog}>
        <Button onClick={() => setDialog({ kind: 'edit', scope: { kind: 'rows', rows: selected } })}>
          Edit ({selected.length})
        </Button>
        <Button variant='default' onClick={() => setDialog({ kind: 'pin', rows: selected })}>
          Pin
        </Button>
        <Button color='orange' onClick={() => setDialog({ kind: 'redact', scope: { kind: 'rows', rows: selected } })}>
          Redact
        </Button>
        <Button color='red' onClick={() => setDialog({ kind: 'delete', scope: { kind: 'rows', rows: selected } })}>
          Delete
        </Button>
      </ActionBar>

      {dialog?.kind === 'edit' && <EditModal log={log} scope={dialog.scope} onClose={close} />}
      {dialog?.kind === 'redact' && <RedactModal log={log} scope={dialog.scope} onClose={close} />}
      {dialog?.kind === 'delete' && <DeleteModal log={log} scope={dialog.scope} onClose={close} />}
      {dialog?.kind === 'pin' && <PinModal log={log} rows={dialog.rows} onClose={close} />}
      {dialog?.kind === 'details' && <DetailsModal log={log} entry={dialog.row.entry} onClose={close} />}
    </Stack>
  );
}

function ScopeItems({
  onSelect,
  children,
}: {
  onSelect: (kind: 'edit' | 'redact' | 'delete') => void;
  children?: ReactNode;
}) {
  return (
    <>
      <Menu.Item leftSection={<FontAwesomeIcon icon={faPen} />} onClick={() => onSelect('edit')}>
        Edit
      </Menu.Item>
      <Menu.Item leftSection={<FontAwesomeIcon icon={faEraser} />} onClick={() => onSelect('redact')}>
        Redact
      </Menu.Item>
      {children}
      <Menu.Item color='red' leftSection={<FontAwesomeIcon icon={faTrash} />} onClick={() => onSelect('delete')}>
        Delete
      </Menu.Item>
    </>
  );
}
