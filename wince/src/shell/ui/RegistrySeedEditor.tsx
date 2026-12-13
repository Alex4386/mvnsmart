/**
 * Registry seed editor: one card per value (hive + key path, value name, type, data), with inline validation. Only a
 * fully valid list is saved; a JSON view remains for bulk paste and copy.
 */
import { Braces, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { cn } from '@/lib/utils';
import { REG_TYPES, REGISTRY_HIVES } from '../constants';
import type { ShellController } from '../controller';
import { emptyRow, entriesToText, HIVE_SHORT, rowsFromText, rowToEntry, type RegType, type SeedRow } from '../registry-seed';
import { validateRegistrySeed } from '../settings';

const DATA_PLACEHOLDER: Record<RegType, string> = {
  REG_SZ: 'String',
  REG_DWORD: '4800 or 0x12C0',
  REG_BINARY: 'Hex bytes, e.g. 0A 1B FF',
  REG_MULTI_SZ: 'One string per line',
};

function RowCard({ row, error, onChange, onRemove }: { row: SeedRow; error: string | null; onChange: (patch: Partial<SeedRow>) => void; onRemove: () => void }) {
  const id = `seed-${row.id}`;
  return (
    <li className={cn('flex flex-col gap-1.5 rounded-lg border p-2', error && 'border-destructive/50')}>
      <div className="flex gap-1.5">
        <Select value={row.hive} onValueChange={(hive) => onChange({ hive })}>
          <SelectTrigger size="sm" aria-label="Hive" className="w-20 shrink-0 font-mono text-xs">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {REGISTRY_HIVES.map((h) => (
              <SelectItem key={h} value={h} className="font-mono text-xs">
                {HIVE_SHORT[h]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Input
          aria-label="Key path"
          placeholder="SOFTWARE\Vendor\Product"
          className="h-7 min-w-0 flex-1 font-mono text-xs"
          value={row.path}
          // A pasted full key ("HKEY_LOCAL_MACHINE\...") also sets the hive.
          onChange={(e) => {
            const v = e.target.value;
            const m = /^\\?(HKEY_[A-Z_]+|HKLM|HKCU|HKCR|HKU)\\(.*)$/i.exec(v);
            const hive = m && REGISTRY_HIVES.find((h) => h === m[1].toUpperCase() || HIVE_SHORT[h] === m[1].toUpperCase());
            onChange(hive ? { hive, path: m![2] } : { path: v });
          }}
        />
        <Button variant="ghost" size="icon-sm" aria-label="Remove value" onClick={onRemove}>
          <Trash2 />
        </Button>
      </div>
      <div className="flex gap-1.5">
        <Input
          aria-label="Value name"
          placeholder="(Default)"
          className="h-7 min-w-0 flex-1 font-mono text-xs"
          value={row.value}
          onChange={(e) => onChange({ value: e.target.value })}
        />
        <Select value={row.type} onValueChange={(type) => onChange({ type: type as RegType })}>
          <SelectTrigger size="sm" aria-label="Type" className="w-36 shrink-0 font-mono text-xs">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {REG_TYPES.map((t) => (
              <SelectItem key={t} value={t} className="font-mono text-xs">
                {t}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {row.type === 'REG_MULTI_SZ' ? (
        <Textarea
          aria-label="Data"
          aria-invalid={!!error}
          aria-describedby={error ? `${id}-err` : undefined}
          placeholder={DATA_PLACEHOLDER[row.type]}
          className="min-h-16 font-mono text-xs"
          value={row.data}
          onChange={(e) => onChange({ data: e.target.value })}
        />
      ) : (
        <Input
          aria-label="Data"
          aria-invalid={!!error}
          aria-describedby={error ? `${id}-err` : undefined}
          placeholder={DATA_PLACEHOLDER[row.type]}
          inputMode={row.type === 'REG_DWORD' ? 'numeric' : undefined}
          className="h-7 font-mono text-xs"
          value={row.data}
          onChange={(e) => onChange({ data: e.target.value })}
        />
      )}
      {error && (
        <p id={`${id}-err`} className="text-xs text-destructive">
          {error}
        </p>
      )}
    </li>
  );
}

export function RegistrySeedEditor({ ctrl }: { ctrl: ShellController }) {
  const stored = ctrl.state.settings.registrySeedText;
  const [rows, setRows] = useState<SeedRow[]>(() => rowsFromText(stored) ?? []);
  const [jsonOpen, setJsonOpen] = useState(false);
  const [jsonText, setJsonText] = useState(stored);
  const [jsonError, setJsonError] = useState<string | null>(null);

  const results = rows.map(rowToEntry);
  const invalid = results.filter((r) => 'error' in r).length;

  /** Applies new rows; saves them when every row is valid. */
  const commit = (next: SeedRow[]) => {
    setRows(next);
    const res = next.map(rowToEntry);
    if (res.every((r) => 'entry' in r)) {
      const text = entriesToText(res.map((r) => (r as { entry: never }).entry));
      ctrl.updateSettings({ registrySeedText: text });
      setJsonText(text);
    }
  };

  const applyJson = (text: string) => {
    setJsonText(text);
    const v = validateRegistrySeed(text);
    if (!v.ok) {
      setJsonError(v.errors.join('\n'));
      return;
    }
    setJsonError(null);
    setRows(rowsFromText(text) ?? []);
    ctrl.updateSettings({ registrySeedText: text });
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-xs">
        {invalid ? (
          <Badge variant="destructive-light">
            {invalid} invalid, not saved
          </Badge>
        ) : (
          <Badge variant="success-light">
            {rows.length} value{rows.length === 1 ? '' : 's'} saved
          </Badge>
        )}
        <span className="flex-1" />
        <Button variant={jsonOpen ? 'secondary' : 'ghost'} size="xs" aria-pressed={jsonOpen} onClick={() => setJsonOpen((o) => !o)}>
          <Braces />
          JSON
        </Button>
        <Button variant="outline" size="xs" onClick={() => commit([...rows, emptyRow()])}>
          <Plus />
          Add value
        </Button>
      </div>

      {jsonOpen && (
        <div className="flex flex-col gap-1">
          <Textarea
            aria-label="Registry seed JSON"
            spellCheck={false}
            aria-invalid={jsonError !== null}
            className="h-36 font-mono text-xs"
            value={jsonText}
            onChange={(e) => applyJson(e.target.value)}
          />
          {jsonError && <p className="text-xs whitespace-pre-wrap text-destructive">{jsonError}</p>}
        </div>
      )}

      {rows.length === 0 ? (
        <p className="rounded-lg border border-dashed p-3 text-center text-xs text-muted-foreground">
          No values. Add one to create it in the registry before a program starts.
        </p>
      ) : (
        <ul className="flex flex-col gap-2">
          {rows.map((row, i) => {
            const r = results[i];
            return (
              <RowCard
                key={row.id}
                row={row}
                error={'error' in r ? r.error : null}
                onChange={(patch) => commit(rows.map((x) => (x.id === row.id ? { ...x, ...patch } : x)))}
                onRemove={() => commit(rows.filter((x) => x.id !== row.id))}
              />
            );
          })}
        </ul>
      )}
    </div>
  );
}
