/**
 * Host DLLs editor: the list (name, kind, remove), "Add DLL file" (a .dll image or a .wasm plugin) and the JSON, plus
 * the applied profile script, whose host DLLs are code in the script (applied with the profile, removable here).
 */
import { Braces, FileCode, FileUp, Trash2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { toast } from 'sonner';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import type { ShellController } from '../controller';
import { hostDllFromFile, hostDllKind, hostDllsToText, validateHostDlls } from '../host-dlls';

const KIND_LABEL = { image: 'DLL file', js: 'JS plugin', wasm: 'wasm plugin' } as const;

export function HostDllsEditor({ ctrl }: { ctrl: ShellController }) {
  const stored = ctrl.state.settings.hostDllsText;
  const script = ctrl.state.settings.profileScript;
  const parsed = validateHostDlls(stored);
  const dlls = parsed.ok ? parsed.dlls : [];
  const [jsonOpen, setJsonOpen] = useState(false);
  const [jsonText, setJsonText] = useState(stored);
  const [jsonError, setJsonError] = useState<string | null>(parsed.ok ? null : parsed.errors.join('\n'));
  const fileInput = useRef<HTMLInputElement>(null);

  const save = (text: string) => {
    ctrl.updateSettings({ hostDllsText: text });
    setJsonText(text);
    setJsonError(null);
  };

  const applyJson = (text: string) => {
    setJsonText(text);
    const v = validateHostDlls(text);
    if (!v.ok) return setJsonError(v.errors.join('\n'));
    setJsonError(null);
    ctrl.updateSettings({ hostDllsText: text });
  };

  const onFiles = async (files: FileList | null) => {
    let next = [...dlls];
    for (const f of Array.from(files ?? [])) {
      const d = hostDllFromFile(f.name, new Uint8Array(await f.arrayBuffer()));
      if (typeof d === 'string') {
        toast.error(d);
        continue;
      }
      next = [...next.filter((x) => x.name !== d.name), d];
    }
    save(hostDllsToText(next));
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-xs">
        {parsed.ok ? (
          <Badge variant="success-light">
            {dlls.length} DLL{dlls.length === 1 ? '' : 's'}
          </Badge>
        ) : (
          <Badge variant="destructive-light">invalid, not used</Badge>
        )}
        <span className="flex-1" />
        <Button variant={jsonOpen ? 'secondary' : 'ghost'} size="xs" aria-pressed={jsonOpen} onClick={() => setJsonOpen((o) => !o)}>
          <Braces />
          JSON
        </Button>
        <Button variant="outline" size="xs" onClick={() => fileInput.current?.click()}>
          <FileUp />
          Add DLL file
        </Button>
        <input
          ref={fileInput}
          type="file"
          multiple
          accept=".dll,.wasm"
          className="hidden"
          onChange={(e) => {
            void onFiles(e.target.files);
            e.target.value = '';
          }}
        />
      </div>

      {script.trim() !== '' && (
        <div className="flex items-center gap-2 text-xs">
          <FileCode className="size-3.5" />
          <span>Profile script ({script.split('\n').length} lines): its host DLLs load when the emulator starts</span>
          <span className="flex-1" />
          <Button variant="ghost" size="icon-xs" aria-label="Remove the profile script" onClick={() => ctrl.updateSettings({ profileScript: '' })}>
            <Trash2 />
          </Button>
        </div>
      )}

      {dlls.length > 0 && (
        <ul className="flex flex-col gap-1">
          {dlls.map((d) => (
            <li key={d.name} className="flex items-center gap-2 text-xs">
              <span className="font-mono">{d.name}</span>
              <Badge variant="outline">{KIND_LABEL[hostDllKind(d)]}</Badge>
              {'exports' in d && <span className="text-muted-foreground">{Object.keys(d.exports).length} exports</span>}
              <span className="flex-1" />
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label={`Remove ${d.name}`}
                onClick={() => save(hostDllsToText(dlls.filter((x) => x !== d)))}
              >
                <Trash2 />
              </Button>
            </li>
          ))}
        </ul>
      )}

      {jsonOpen && (
        <div className="flex flex-col gap-1">
          <Textarea
            aria-label="Host DLLs JSON"
            spellCheck={false}
            aria-invalid={jsonError !== null}
            className="h-48 font-mono text-xs"
            value={jsonText}
            onChange={(e) => applyJson(e.target.value)}
          />
          {jsonError && <p className="whitespace-pre-line text-xs text-destructive">{jsonError}</p>}
          <p className="text-xs text-muted-foreground">
            {'[{ "name": "oem.dll", "data": {…}, "exports": { "Fn": "(ctx, a0, a1) => 0" } }] — ctx.data, ctx.mem '}
            {'(readU32, writeU32, readWString, writeWString, read, write, …), ctx.setLastError. Or "image" / "wasm": base64.'}
          </p>
        </div>
      )}
    </div>
  );
}
