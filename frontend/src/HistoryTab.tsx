import { faEye, faFireFlameCurved, faRotateLeft } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { useState } from 'react';
import ActionIcon from '@/elements/buttons/ActionIcon.tsx';
import Button from '@/elements/buttons/Button.tsx';
import Badge from '@/elements/data-display/Badge.tsx';
import Table, { Pagination, TableData, TableRow } from '@/elements/data-display/Table.tsx';
import Alert from '@/elements/feedback/Alert.tsx';
import Spinner from '@/elements/feedback/Spinner.tsx';
import NumberInput from '@/elements/input/NumberInput.tsx';
import Divider from '@/elements/layout/Divider.tsx';
import Group from '@/elements/layout/Group.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import ConfirmationModal from '@/elements/modals/ConfirmationModal.tsx';
import { Modal } from '@/elements/modals/Modal.tsx';
import Tooltip from '@/elements/overlays/Tooltip.tsx';
import FormattedTimestamp from '@/elements/time/FormattedTimestamp.tsx';
import Code from '@/elements/typography/Code.tsx';
import Text from '@/elements/typography/Text.tsx';
import {
  type Batch,
  getBatchChanges,
  getHistory,
  logLabels,
  type Outcome,
  purgeBatch,
  purgeHistory,
  undoBatch,
} from './api.ts';
import { ChangeDiff, changeStatus } from './ChangeDiff.tsx';
import { count, ReasonInput, useFinish, usePage } from './common.tsx';

const actions: Record<Batch['action'], { label: string; color: string }> = {
  edit: { label: 'Edit', color: 'blue' },
  redact: { label: 'Redact', color: 'orange' },
  delete: { label: 'Delete', color: 'red' },
  undo: { label: 'Undo', color: 'green' },
  purge: { label: 'Purge', color: 'gray' },
  rule: { label: 'Cleanup rule', color: 'violet' },
};

type Dialog = { kind: 'view' | 'undo' | 'purge'; batch: Batch } | { kind: 'purge-old' };

export default function HistoryTab() {
  const finish = useFinish();
  const { items, tableProps } = usePage(['history'], getHistory);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [reason, setReason] = useState('');
  const [days, setDays] = useState<number>(90);

  const open = (next: Dialog) => {
    setReason('');
    setDialog(next);
  };
  const run = async (action: Promise<Outcome>, verb: string, skipped?: string) => {
    await finish(await action, verb, skipped);
    setDialog(null);
  };

  return (
    <Stack>
      <Group justify='space-between'>
        <Text size='sm' c='dimmed'>
          Every action taken here. This list itself cannot be edited or cleared.
        </Text>
        <Button
          variant='default'
          leftSection={<FontAwesomeIcon icon={faFireFlameCurved} />}
          onClick={() => open({ kind: 'purge-old' })}
        >
          Purge old originals
        </Button>
      </Group>

      <Table columns={['Action', 'Log', 'Entries', 'By', 'Reason', 'When', '']} {...tableProps}>
        {items?.map((batch) => (
          <TableRow key={batch.uuid}>
            <TableData>
              <Group gap={6} wrap='nowrap'>
                <Badge color={actions[batch.action].color} variant='light'>
                  {actions[batch.action].label}
                </Badge>
                {batch.undone > 0 && (
                  <Text size='xs' c='dimmed'>
                    {batch.undone === batch.entry_count ? 'Undone' : `${batch.undone.toLocaleString()} undone`}
                  </Text>
                )}
                {batch.purged > 0 && (
                  <Text size='xs' c='dimmed'>
                    Originals erased
                  </Text>
                )}
              </Group>
            </TableData>
            <TableData>{batch.log ? logLabels[batch.log] : 'All'}</TableData>
            <TableData>{batch.entry_count.toLocaleString()}</TableData>
            <TableData>{batch.actor_name}</TableData>
            <TableData className='max-w-80 truncate'>
              {batch.action === 'rule' ? String(batch.details.name) : batch.reason}
            </TableData>
            <TableData>
              <FormattedTimestamp timestamp={batch.created} />
            </TableData>
            <TableData>
              <Group gap={4} justify='right' wrap='nowrap'>
                {batch.undoable > 0 && (
                  <>
                    <Tooltip label='Undo'>
                      <ActionIcon
                        variant='subtle'
                        color='green'
                        aria-label='Undo'
                        onClick={() => open({ kind: 'undo', batch })}
                      >
                        <FontAwesomeIcon icon={faRotateLeft} />
                      </ActionIcon>
                    </Tooltip>
                    <Tooltip label='Purge originals'>
                      <ActionIcon
                        variant='subtle'
                        color='red'
                        aria-label='Purge originals'
                        onClick={() => open({ kind: 'purge', batch })}
                      >
                        <FontAwesomeIcon icon={faFireFlameCurved} />
                      </ActionIcon>
                    </Tooltip>
                  </>
                )}
                <ActionIcon variant='subtle' aria-label='View changes' onClick={() => open({ kind: 'view', batch })}>
                  <FontAwesomeIcon icon={faEye} />
                </ActionIcon>
              </Group>
            </TableData>
          </TableRow>
        ))}
      </Table>

      {dialog?.kind === 'view' && <BatchModal batch={dialog.batch} onClose={() => setDialog(null)} />}
      {dialog?.kind === 'undo' && (
        <ConfirmationModal
          opened
          onClose={() => setDialog(null)}
          title='Undo action'
          confirm={`Undo ${count(dialog.batch.undoable)}`}
          confirmColor='green'
          onConfirmed={() =>
            run(
              undoBatch(dialog.batch.uuid, reason),
              'restored',
              'could not be restored (changed since, or its owner is gone)',
            )
          }
        >
          <Stack>
            <Text size='sm'>
              This puts the originals back in the log. Entries that were changed again later, or whose server, team or
              user no longer exists, are skipped.
            </Text>
            {dialog.batch.action === 'rule' && (
              <Alert color='yellow'>
                Turn the cleanup rule off first, or it will delete them again within the hour.
              </Alert>
            )}
            <ReasonInput value={reason} onChange={setReason} />
          </Stack>
        </ConfirmationModal>
      )}
      {dialog?.kind === 'purge' && (
        <ConfirmationModal
          opened
          onClose={() => setDialog(null)}
          title='Purge originals'
          confirm='Purge for good'
          onConfirmed={() => run(purgeBatch(dialog.batch.uuid, reason), 'purged')}
        >
          <Stack>
            <Alert color='red'>
              This erases the stored originals of {count(dialog.batch.undoable)}, including copies from earlier actions
              on them. They can never be restored. The record that this action happened stays.
            </Alert>
            <ReasonInput value={reason} onChange={setReason} />
          </Stack>
        </ConfirmationModal>
      )}
      {dialog?.kind === 'purge-old' && (
        <ConfirmationModal
          opened
          onClose={() => setDialog(null)}
          title='Purge old originals'
          confirm='Purge for good'
          onConfirmed={() => run(purgeHistory(days, reason), 'purged')}
        >
          <Stack>
            <NumberInput
              label='Older than (days)'
              description='0 purges everything.'
              min={0}
              max={36500}
              allowDecimal={false}
              value={days}
              onChange={(value) => setDays(Number(value) || 0)}
            />
            <Alert color='red'>
              This erases every original stored by actions {days > 0 ? `older than ${days} days` : 'up to now'}. They
              can never be restored. The records that the actions happened stay.
            </Alert>
            <ReasonInput value={reason} onChange={setReason} />
          </Stack>
        </ConfirmationModal>
      )}
    </Stack>
  );
}

function BatchModal({ batch, onClose }: { batch: Batch; onClose: () => void }) {
  const { items, tableProps } = usePage(['changes', batch.uuid], (page, perPage) =>
    getBatchChanges(batch.uuid, page, perPage),
  );

  return (
    <Modal opened onClose={onClose} title={`${actions[batch.action].label}: ${count(batch.entry_count)}`} size='xl'>
      <Stack>
        {batch.reason && <Text size='sm'>{batch.reason}</Text>}
        {tableProps.error && <Alert color='red'>{tableProps.error}</Alert>}
        {!items && !tableProps.error && <Spinner.Centered />}
        {items?.length === 0 && (
          <Text size='sm' c='dimmed'>
            {batch.action === 'rule'
              ? 'This rule does not keep what it deletes.'
              : 'This action has no originals of its own.'}
          </Text>
        )}
        {items?.map((change) => (
          <Stack key={change.id} gap='xs'>
            <Divider />
            <Group gap='xs'>
              <Code>{change.before?.event ?? change.entry_uuid}</Code>
              {changeStatus(change)}
            </Group>
            <ChangeDiff change={change} />
          </Stack>
        ))}
        {tableProps.pagination && (
          <Pagination
            data={tableProps.pagination}
            onPageSelect={tableProps.onPageSelect}
            onPerPageSelect={tableProps.onPerPageSelect}
            withShortcuts={false}
          />
        )}
      </Stack>
    </Modal>
  );
}
