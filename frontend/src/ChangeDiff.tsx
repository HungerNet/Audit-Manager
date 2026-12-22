import { ReactNode } from 'react';
import Badge from '@/elements/data-display/Badge.tsx';
import Stack from '@/elements/layout/Stack.tsx';
import Text from '@/elements/typography/Text.tsx';
import type { Change, Entry } from './api.ts';
import { Field, JsonBlock } from './common.tsx';

const comparedFields = ['event', 'ip', 'created', 'data'] as const;

export function changeStatus(change: Change): ReactNode {
  if (change.undone) return <Badge color='green'>Undone</Badge>;
  if (change.purged) return <Badge color='gray'>Original erased</Badge>;
  return null;
}

function Value({ entry, field }: { entry: Entry; field: (typeof comparedFields)[number] }) {
  if (field === 'data') return <JsonBlock value={entry.data} />;
  if (field === 'created') return new Date(entry.created).toLocaleString();
  return entry[field] ?? 'None';
}

/** Shows what an action changed about an entry, or all of it when the entry was deleted. */
export function ChangeDiff({ change }: { change: Change }) {
  const { before, after } = change;
  if (!before) {
    return (
      <Text size='sm' c='dimmed'>
        The original is no longer stored.
      </Text>
    );
  }

  const fields = comparedFields.filter(
    (field) => !after || JSON.stringify(before[field]) !== JSON.stringify(after[field]),
  );

  return (
    <Stack gap='xs'>
      {fields.map((field) => (
        <div key={field} className={after ? 'grid grid-cols-1 md:grid-cols-2 gap-3' : undefined}>
          <Field label={after ? `${field}, before` : field}>
            <Value entry={before} field={field} />
          </Field>
          {after && (
            <Field label={`${field}, after`}>
              <Value entry={after} field={field} />
            </Field>
          )}
        </div>
      ))}
    </Stack>
  );
}
