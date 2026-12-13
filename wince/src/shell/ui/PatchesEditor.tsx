/** Binary patches editor: the list (name, place, size, remove) and the JSON, which profiles also fill. */
import { Braces, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import type { ShellController } from '../controller';
import { patchesToText, patchPlace, validatePatches } from '../patches';

export function PatchesEditor({ ctrl }: { ctrl: ShellController }) {
  const stored = ctrl.state.settings.patchesText;
  const parsed = validatePatches(stored);
  const patches = parsed.ok ? parsed.patches : [];
  const [jsonOpen, setJsonOpen] = useState(false);
  const [jsonText, setJsonText] = useState(stored);
  const [jsonError, setJsonError] = useState<string | null>(parsed.ok ? null : parsed.errors.join('\n'));

  const applyJson = (text: string) => {
    setJsonText(text);
    const v = validatePatches(text);
    if (!v.ok) return setJsonError(v.errors.join('\n'));
    setJsonError(null);
    ctrl.updateSettings({ patchesText: text });
  };

  const remove = (i: number) => {
    const text = patchesToText(patches.filter((_, k) => k !== i));
    ctrl.updateSettings({ patchesText: text });
    setJsonText(text);
    setJsonError(null);
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-xs">
        {parsed.ok ? (
          <Badge variant="success-light">
            {patches.length} patch{patches.length === 1 ? '' : 'es'}
          </Badge>
        ) : (
          <Badge variant="destructive-light">invalid, not used</Badge>
        )}
        <span className="flex-1" />
        <Button variant={jsonOpen ? 'secondary' : 'ghost'} size="xs" aria-pressed={jsonOpen} onClick={() => setJsonOpen((o) => !o)}>
          <Braces />
          JSON
        </Button>
      </div>

      {patches.length > 0 && (
        <ul className="flex flex-col gap-1">
          {patches.map((p, i) => (
            <li key={i} className="flex min-w-0 items-center gap-2 text-xs">
              <span className="min-w-0 truncate">{p.name ?? `Patch ${i + 1}`}</span>
              <span className="shrink-0 font-mono text-muted-foreground">{patchPlace(p)}</span>
              <Badge variant="outline">{p.bytes.length / 2} B</Badge>
              {p.expect && <Badge variant="outline">checked</Badge>}
              <span className="flex-1" />
              <Button variant="ghost" size="icon-xs" aria-label={`Remove ${p.name ?? `patch ${i + 1}`}`} onClick={() => remove(i)}>
                <Trash2 />
              </Button>
            </li>
          ))}
        </ul>
      )}

      {jsonOpen && (
        <div className="flex flex-col gap-1">
          <Textarea
            aria-label="Binary patches JSON"
            spellCheck={false}
            aria-invalid={jsonError !== null}
            className="h-48 font-mono text-xs"
            value={jsonText}
            onChange={(e) => applyJson(e.target.value)}
          />
          {jsonError && <p className="whitespace-pre-line text-xs text-destructive">{jsonError}</p>}
          <p className="text-xs text-muted-foreground">
            {'[{ "name": "…", "module": "app.dll", "rva": "0x1A2B0", "expect": "04 e0 2d e5", "bytes": "1e ff 2f e1" }]'}
            {' — "rva" is the offset crash reports show (app.dll+0x1A2B0); "addr" instead is an address at the image\'s preferred base. '}
            {'Applied as the module loads; skipped (logged) when "expect" does not match.'}
          </p>
        </div>
      )}
    </div>
  );
}
