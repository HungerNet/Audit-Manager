import { faEye, faThumbtackSlash } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { useState } from 'react';
import ActionIcon from '@/elements/buttons/ActionIcon.tsx';
import Badge from '@/elements/data-display/Badge.tsx';
import Table, { TableData, TableRow } from '@/elements/data-display/Table.tsx';
import Group from '@/elements/layout/Group.tsx';
import ConfirmationModal from '@/elements/modals/ConfirmationModal.tsx';
import FormattedTimestamp from '@/elements/time/FormattedTimestamp.tsx';
import Code from '@/elements/typography/Code.tsx';
import Text from '@/elements/typography/Text.tsx';
import { getPins, logLabels, type Pin, unpinEntries } from './api.ts';
import { Actor, useFinish, usePage } from './common.tsx';
import { DetailsModal } from './EntryModals.tsx';

export default function PinsTab() {
  const finish = useFinish();
  const { items, tableProps } = usePage(['pins'], getPins);
  const [viewed, setViewed] = useState<Pin | null>(null);
  const [removed, setRemoved] = useState<Pin | null>(null);

  const unpin = async (pin: Pin) => {
    await finish(await unpinEntries(pin.log, [pin.entry.uuid]), 'unpinned');
    setRemoved(null);
  };

  return (
    <>
      <Table columns={['Log', 'Actor', 'Event', 'When', 'Note', 'Pinned by', '']} {...tableProps}>
        {items?.map((pin) => (
          <TableRow key={pin.entry.uuid}>
            <TableData>
              <Group gap={6} wrap='nowrap'>
                {logLabels[pin.log]}
                {!pin.in_log && (
                  <Badge size='sm' color='gray' variant='light'>
                    No longer in log
                  </Badge>
                )}
              </Group>
            </TableData>
            <TableData>
              <Actor entry={pin.entry} />
            </TableData>
            <TableData>
              <Code>{pin.entry.event}</Code>
            </TableData>
            <TableData>
              <FormattedTimestamp timestamp={pin.entry.created} />
            </TableData>
            <TableData className='max-w-80 truncate'>{pin.note}</TableData>
            <TableData>{pin.actor_name}</TableData>
            <TableData>
              <Group gap={4} justify='right' wrap='nowrap'>
                <ActionIcon variant='subtle' aria-label='View details' onClick={() => setViewed(pin)}>
                  <FontAwesomeIcon icon={faEye} />
                </ActionIcon>
                <ActionIcon variant='subtle' color='red' aria-label='Unpin' onClick={() => setRemoved(pin)}>
                  <FontAwesomeIcon icon={faThumbtackSlash} />
                </ActionIcon>
              </Group>
            </TableData>
          </TableRow>
        ))}
      </Table>

      {viewed && <DetailsModal log={viewed.log} entry={viewed.entry} onClose={() => setViewed(null)} />}
      {removed && (
        <ConfirmationModal
          opened
          onClose={() => setRemoved(null)}
          title='Unpin entry'
          confirm='Unpin'
          onConfirmed={() => unpin(removed)}
        >
          <Text size='sm'>
            {removed.in_log
              ? 'The entry stays in its log and can be deleted again.'
              : 'The log no longer has this entry, so unpinning erases the last copy.'}
          </Text>
        </ConfirmationModal>
      )}
    </>
  );
}
