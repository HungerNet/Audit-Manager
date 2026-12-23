import { faKey } from '@fortawesome/free-solid-svg-icons';
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome';
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query';
import { ReactNode, useState } from 'react';
import { httpErrorToHuman } from '@/api/axios.ts';
import Badge from '@/elements/data-display/Badge.tsx';
import HljsCode from '@/elements/editors/HljsCode.tsx';
import NumberInput from '@/elements/input/NumberInput.tsx';
import TextInput from '@/elements/input/TextInput.tsx';
import Group from '@/elements/layout/Group.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import Text from '@/elements/typography/Text.tsx';
import { useTablePerPage } from '@/plugins/resource/useTablePerPage.ts';
import { useToast } from '@/providers/ToastProvider.tsx';
import { type Entry, getLogs, type Json, type Log, logLabels, type Outcome, type Reference } from './api.ts';

const queryRoot = 'dev.hungernet.activitymanager';

/** One page of a list, in the shape the panel's `Table` takes. */
export function usePage<T>(key: unknown[], fetcher: (page: number, perPage: number) => Promise<Pagination<T>>) {
  const [perPage, setPerPage] = useTablePerPage();
  const [page, setPage] = useState(1);

  const scope = JSON.stringify(key);
  const [lastScope, setLastScope] = useState(scope);
  if (scope !== lastScope) {
    setLastScope(scope);
    setPage(1);
  }

  const { data, error, isFetching } = useQuery({
    queryKey: [queryRoot, ...key, page, perPage],
    queryFn: () => fetcher(page, perPage),
    placeholderData: keepPreviousData,
  });

  // Deleting the last entries of the last page would otherwise leave an empty one.
  const lastPage = data ? Math.max(1, Math.ceil(data.total / data.perPage)) : page;
  if (data && data.page === page && page > lastPage) setPage(lastPage);

  return {
    items: data?.data,
    total: data?.total ?? 0,
    tableProps: {
      loading: isFetching,
      error: error ? httpErrorToHuman(error) : null,
      pagination: data,
      onPageSelect: setPage,
      onPerPageSelect: (next: number) => {
        setPage(1);
        setPerPage(next);
      },
    },
  };
}

const commonLogs: Log[] = ['admin', 'server', 'user'];

/** The logs this panel has, as options for an input. */
export function useLogOptions() {
  const { data: logs = commonLogs } = useQuery({
    queryKey: [queryRoot, 'logs'],
    queryFn: getLogs,
    staleTime: Infinity,
  });

  return logs.map((value) => ({ value, label: logLabels[value] }));
}

export function useRules<T>(fetcher: () => Promise<T>) {
  return useQuery({ queryKey: [queryRoot, 'rules'], queryFn: fetcher });
}

/** Reports what an action did and reloads every list, since most actions show up in several. */
export function useFinish() {
  const { addToast } = useToast();
  const queryClient = useQueryClient();

  return async (outcome: Outcome | null, verb: string, skippedBecause = 'skipped') => {
    if (outcome) {
      const skipped = outcome.skipped ? ` ${count(outcome.skipped)} ${skippedBecause}.` : '';
      addToast(
        outcome.affected ? `${count(outcome.affected)} ${verb}.${skipped}` : `Nothing was ${verb}.${skipped}`,
        outcome.affected ? 'success' : 'warning',
      );
    } else {
      addToast(verb, 'success');
    }
    await queryClient.invalidateQueries({ queryKey: [queryRoot] });
  };
}

export function count(entries: number): string {
  return `${entries.toLocaleString()} ${entries === 1 ? 'entry' : 'entries'}`;
}

export function referenceName(reference: Reference | null | undefined): string | null {
  return reference ? (reference.name ?? `${reference.uuid.slice(0, 8)} (deleted)`) : null;
}

export function Actor({ entry }: { entry: Entry }) {
  const key = entry.api_key ?? entry.admin_api_key;
  const name =
    referenceName(entry.user) ??
    referenceName(entry.admin_api_key) ??
    (entry.schedule ? `Schedule: ${referenceName(entry.schedule)}` : 'System');

  return (
    <Group gap={4} wrap='nowrap'>
      {name}
      {key && (
        <Badge size='sm' variant='light' tt='none' leftSection={<FontAwesomeIcon icon={faKey} />}>
          {referenceName(key)}
        </Badge>
      )}
      {entry.impersonator && (
        <Text size='xs' c='dimmed'>
          (impersonated by {referenceName(entry.impersonator)})
        </Text>
      )}
    </Group>
  );
}

const loadJsonLanguage = () => import('highlight.js/lib/languages/json').then((mod) => mod.default);

export function JsonBlock({ value }: { value: Json }) {
  return (
    <HljsCode languageName='json' language={loadJsonLanguage} block mah={320} style={{ overflow: 'auto' }}>
      {JSON.stringify(value, null, 2)}
    </HljsCode>
  );
}

export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Stack gap={2}>
      <Text size='xs' c='dimmed'>
        {label}
      </Text>
      <div className='text-sm break-all'>{children}</div>
    </Stack>
  );
}

export function ReasonInput({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  return (
    <TextInput
      label='Reason'
      description='Optional. Kept in the history.'
      placeholder='Why is this needed?'
      maxLength={500}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
    />
  );
}

interface DaysInputProps {
  label: string;
  description?: string;
  min: number;
  value: number | '';
  onChange: (value: number | '') => void;
}

/** An empty field stays empty. Reading it as a number would delete more than anyone asked for. */
export function DaysInput({ value, onChange, ...props }: DaysInputProps) {
  return (
    <NumberInput
      {...props}
      required
      max={36500}
      allowDecimal={false}
      value={value}
      error={value === '' && 'Enter a number of days.'}
      onChange={(next) => onChange(next === '' || Number.isNaN(Number(next)) ? '' : Number(next))}
    />
  );
}

/** Mantine's date pickers use local `YYYY-MM-DD HH:mm:ss` strings, the API uses ISO 8601. */
export function pickerToIso(value: string | null): string | undefined {
  return value ? new Date(value.replace(' ', 'T')).toISOString() : undefined;
}

export function isoToPicker(value: string): string {
  const date = new Date(value);
  const pad = (part: number) => String(part).padStart(2, '0');

  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  );
}
