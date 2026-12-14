/** Settings: screen resolution, GPS outputs, registry seed (validated JSON) and API tracing. Persisted. */
import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Separator } from '@/components/ui/separator';
import { Switch } from '@/components/ui/switch';
import { MAX_SCREEN_DIM, MIN_SCREEN_DIM, RESOLUTION_CUSTOM, RESOLUTION_PRESETS } from '../constants';
import type { ShellController } from '../controller';
import { clampDim } from '../settings';
import { GpsOutputsEditor } from './GpsOutputsEditor';
import { HostDllsEditor } from './HostDllsEditor';
import { PatchesEditor } from './PatchesEditor';
import { useShell } from './hooks';
import { RegistrySeedEditor } from './RegistrySeedEditor';

function Section({ title, description, children }: { title: string; description?: ReactNode; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <div>
        <h3 className="text-sm font-medium">{title}</h3>
        {description && <p className="text-xs text-muted-foreground">{description}</p>}
      </div>
      {children}
    </section>
  );
}

export function SettingsPanel({ ctrl }: { ctrl: ShellController }) {
  const state = useShell(ctrl);
  const s = state.settings;

  return (
    <div className="flex flex-col gap-4 text-sm">
      {state.running !== null && (
        <Alert>
          <TriangleAlert />
          <AlertDescription>Changes apply when the next program starts.</AlertDescription>
        </Alert>
      )}

      <Section title="Screen">
        <Select value={s.resolution} onValueChange={(v) => ctrl.updateSettings({ resolution: v })}>
          <SelectTrigger aria-label="Resolution" className="w-56">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {RESOLUTION_PRESETS.map((r) => (
              <SelectItem key={r.id} value={r.id}>
                {r.label}
              </SelectItem>
            ))}
            <SelectItem value={RESOLUTION_CUSTOM}>Custom</SelectItem>
          </SelectContent>
        </Select>
        {s.resolution === RESOLUTION_CUSTOM && (
          <div className="flex items-center gap-3">
            {(['customWidth', 'customHeight'] as const).map((k) => (
              <div key={k} className="flex items-center gap-2">
                <Label htmlFor={k}>{k === 'customWidth' ? 'Width' : 'Height'}</Label>
                <Input
                  id={k}
                  type="number"
                  className="w-24"
                  min={MIN_SCREEN_DIM}
                  max={MAX_SCREEN_DIM}
                  defaultValue={s[k]}
                  onBlur={(e) => ctrl.updateSettings({ [k]: clampDim(Number(e.target.value)) })}
                />
              </div>
            ))}
          </div>
        )}
      </Section>

      <Separator />

      <Section title="Device model" description="The OEM info string programs read with SystemParametersInfo(SPI_GETOEMINFO). Empty = default.">
        <Input
          aria-label="OEM info"
          className="w-72"
          placeholder="Windows CE Device"
          defaultValue={s.oemInfo}
          key={s.oemInfo}
          onBlur={(e) => ctrl.updateSettings({ oemInfo: e.target.value })}
        />
      </Section>

      <Separator />

      <Section title="GPS outputs" description="Serial devices that carry the position, each in its own protocol.">
        <GpsOutputsEditor ctrl={ctrl} />
      </Section>

      <Separator />

      <Section title="Registry seed" description="Values created in the registry before a program starts.">
        <RegistrySeedEditor ctrl={ctrl} />
      </Section>

      <Separator />

      <Section
        title="Host DLLs"
        description="DLLs the device has that are not part of Windows CE: the DLL file itself, or a JavaScript/WebAssembly plugin implementing its exports (stream drivers load through RegisterDevice)."
      >
        <HostDllsEditor ctrl={ctrl} />
      </Section>

      <Separator />

      <Section
        title="Binary patches"
        description="Bytes written into an EXE or DLL as it loads (the files themselves are not changed). A profile can carry them."
      >
        <PatchesEditor ctrl={ctrl} />
      </Section>

      <Separator />

      <Section title="Archives">
        <div className="flex items-start gap-2">
          <Switch id="stream-archives" checked={s.streamArchives} onCheckedChange={(v) => ctrl.updateSettings({ streamArchives: v })} />
          <Label htmlFor="stream-archives" className="block font-normal leading-snug">
            Stream archives from URLs
            <span className="block text-xs text-muted-foreground">
              Mounts a zip/7z URL at once and fetches data with Range requests as files are read (7z: the solid block
              holding the file). Off: downloads the whole archive first, then mounts it from memory.
            </span>
          </Label>
        </div>
      </Section>

      <Separator />

      <Section title="Debugging">
        <div className="flex items-center gap-2">
          <Switch id="trace-api" checked={s.traceApi} onCheckedChange={(v) => ctrl.updateSettings({ traceApi: v })} />
          <Label htmlFor="trace-api" className="font-normal">
            Trace every API call (very slow; enable the debug level in the log)
          </Label>
        </div>
      </Section>
    </div>
  );
}
