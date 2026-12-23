import { faPen, faPlay, faPlus, faTrash } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { useState } from 'react';
import { httpErrorToHuman } from '@/api/axios.ts';
import ActionIcon from '@/elements/buttons/ActionIcon.tsx';
import Button from '@/elements/buttons/Button.tsx';
import Badge from '@/elements/data-display/Badge.tsx';
import Table, { NoItems, TableData, TableRow } from '@/elements/data-display/Table.tsx';
import Select from '@/elements/input/Select.tsx';
import Switch from '@/elements/input/Switch.tsx';
import TextInput from '@/elements/input/TextInput.tsx';
import Group from '@/elements/layout/Group.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import ConfirmationModal from '@/elements/modals/ConfirmationModal.tsx';
import FormattedTimestamp from '@/elements/time/FormattedTimestamp.tsx';
import Code from '@/elements/typography/Code.tsx';
import Text from '@/elements/typography/Text.tsx';
import {
  deleteRule,
  getRules,
  type Log,
  logLabels,
  previewRule,
  type Rule,
  type RuleOptions,
  runRule,
  saveRule,
} from './api.ts';
import { count, DaysInput, useFinish, useLogOptions, useRules } from './common.tsx';

const newRule: RuleOptions = {
  name: '',
  enabled: true,
  log: 'server',
  event_pattern: '',
  older_than_days: 14,
  keep_restorable: false,
};

type Dialog = { kind: 'edit'; rule: Rule | null } | { kind: 'run' | 'delete'; rule: Rule };

export default function RulesTab() {
  const finish = useFinish();
  const { data: rules, error, isFetching } = useRules(getRules);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const close = () => setDialog(null);

  return (
    <Stack>
      <Group justify='space-between'>
        <Text size='sm' c='dimmed'>
          Rules run every hour and skip pinned entries. The panel's own retention still applies.
        </Text>
        <Button leftSection={<FontAwesomeIcon icon={faPlus} />} onClick={() => setDialog({ kind: 'edit', rule: null })}>
          New rule
        </Button>
      </Group>

      <Table
        columns={['Name', 'Log', 'Event', 'Older than', 'Last run', '']}
        loading={isFetching}
        error={error ? httpErrorToHuman(error) : null}
      >
        {rules?.map((rule) => (
          <TableRow key={rule.uuid}>
            <TableData>
              <Group gap={6} wrap='nowrap'>
                {rule.name}
                {!rule.enabled && (
                  <Badge size='sm' color='gray'>
                    Off
                  </Badge>
                )}
                {rule.keep_restorable && (
                  <Badge size='sm' variant='light'>
                    Restorable
                  </Badge>
                )}
              </Group>
            </TableData>
            <TableData>{logLabels[rule.log]}</TableData>
            <TableData>
              <Code>{rule.event_pattern}</Code>
            </TableData>
            <TableData>{rule.older_than_days === 1 ? '1 day' : `${rule.older_than_days} days`}</TableData>
            <TableData>
              {rule.last_run ? (
                <>
                  <FormattedTimestamp timestamp={rule.last_run} /> ({count(rule.last_deleted)} deleted)
                </>
              ) : (
                'Never'
              )}
            </TableData>
            <TableData>
              <Group gap={4} justify='right' wrap='nowrap'>
                <ActionIcon variant='subtle' aria-label='Run now' onClick={() => setDialog({ kind: 'run', rule })}>
                  <FontAwesomeIcon icon={faPlay} />
                </ActionIcon>
                <ActionIcon variant='subtle' aria-label='Edit rule' onClick={() => setDialog({ kind: 'edit', rule })}>
                  <FontAwesomeIcon icon={faPen} />
                </ActionIcon>
                <ActionIcon
                  variant='subtle'
                  color='red'
                  aria-label='Delete rule'
                  onClick={() => setDialog({ kind: 'delete', rule })}
                >
                  <FontAwesomeIcon icon={faTrash} />
                </ActionIcon>
              </Group>
            </TableData>
          </TableRow>
        ))}
      </Table>
      {rules?.length === 0 && <NoItems />}

      {dialog?.kind === 'edit' && <RuleModal rule={dialog.rule} onClose={close} />}
      {dialog?.kind === 'run' && (
        <ConfirmationModal
          opened
          onClose={close}
          title={`Run "${dialog.rule.name}" now`}
          confirm='Run now'
          onConfirmed={async () => {
            await finish(await runRule(dialog.rule.uuid), 'deleted');
            close();
          }}
        >
          <Text size='sm'>
            {dialog.rule.keep_restorable
              ? 'What it deletes can be restored from the history.'
              : 'What it deletes cannot be restored.'}
          </Text>
        </ConfirmationModal>
      )}
      {dialog?.kind === 'delete' && (
        <ConfirmationModal
          opened
          onClose={close}
          title={`Delete "${dialog.rule.name}"`}
          confirm='Delete rule'
          onConfirmed={async () => {
            await deleteRule(dialog.rule.uuid);
            await finish(null, 'Rule deleted.');
            close();
          }}
        >
          <Text size='sm'>The rule stops running. Entries it already deleted are not affected.</Text>
        </ConfirmationModal>
      )}
    </Stack>
  );
}

function RuleModal({ rule, onClose }: { rule: Rule | null; onClose: () => void }) {
  const finish = useFinish();
  const logOptions = useLogOptions();
  const [options, setOptions] = useState<RuleOptions>(rule ?? newRule);
  const [days, setDays] = useState<number | ''>(options.older_than_days);
  // The count belongs to the exact options it was made for, so any change asks for a new one.
  const [preview, setPreview] = useState<number | null>(null);

  const set = (change: Partial<RuleOptions>) => {
    setPreview(null);
    setOptions((current) => ({ ...current, ...change }));
  };
  const submit = async () => {
    if (days === '') return;
    const complete = { ...options, older_than_days: days };
    if (preview === null) {
      setPreview((await previewRule(complete)).total);
      return;
    }
    await saveRule(rule?.uuid ?? null, complete);
    await finish(null, 'Rule saved.');
    onClose();
  };

  return (
    <ConfirmationModal
      opened
      onClose={onClose}
      title={rule ? 'Edit rule' : 'New rule'}
      confirm={preview === null ? 'Check rule' : 'Save rule'}
      confirmColor='blue'
      onConfirmed={submit}
    >
      <Stack>
        <TextInput
          label='Name'
          placeholder='Old file activity'
          maxLength={100}
          value={options.name}
          onChange={(event) => set({ name: event.currentTarget.value })}
        />
        <Select
          label='Log'
          data={logOptions}
          value={options.log}
          onChange={(value) => value && set({ log: value as Log })}
        />
        <TextInput
          label='Event'
          description='Must match in full. Use * as a wildcard.'
          placeholder='server:file.*'
          maxLength={255}
          value={options.event_pattern}
          onChange={(event) => set({ event_pattern: event.currentTarget.value })}
        />
        <DaysInput
          label='Delete when older than (days)'
          min={1}
          value={days}
          onChange={(value) => {
            setPreview(null);
            setDays(value);
          }}
        />
        <Switch
          label='Keep deleted entries restorable'
          description='Stores every original in the history, which saves no space.'
          checked={options.keep_restorable}
          onChange={(event) => set({ keep_restorable: event.currentTarget.checked })}
        />
        <Switch
          label='Enabled'
          checked={options.enabled}
          onChange={(event) => set({ enabled: event.currentTarget.checked })}
        />
        {preview !== null && (
          <Text size='sm' fw={600}>
            {preview === 0 ? 'Nothing matches right now.' : `${count(preview)} would be deleted right now.`}
          </Text>
        )}
      </Stack>
    </ConfirmationModal>
  );
}
