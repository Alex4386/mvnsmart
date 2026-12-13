/** Editor for the GPS outputs (device + protocol + NMEA sentences) and the gpsapi.dll switch. */
import { Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Switch } from '@/components/ui/switch';
import { Toggle } from '@/components/ui/toggle';
import type { GpsOutput, GpsProtocol, NmeaSentence } from '../../shared/protocol';
import { GPS_DEVICE_SUGGESTIONS, GPS_PROTOCOL_LABELS, GPS_PROTOCOLS, NMEA_SENTENCES } from '../constants';
import type { ShellController } from '../controller';
import { normalizeGpsDevice } from '../settings';
import { useShell } from './hooks';

const DEVICE_LIST_ID = 'gps-device-suggestions';

function DeviceInput({ value, taken, onChange }: { value: string; taken: string[]; onChange: (device: string) => void }) {
  const [draft, setDraft] = useState(value);
  const norm = normalizeGpsDevice(draft);
  const error = !norm ? 'Use a stream-driver name like COM2: or GPD0:' : norm !== value && taken.includes(norm) ? 'Already used' : null;
  return (
    <div className="flex flex-col gap-0.5">
      <Input
        value={draft}
        list={DEVICE_LIST_ID}
        aria-label="Device"
        aria-invalid={error !== null}
        className="h-8 w-24 font-mono text-xs"
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (norm && !error) {
            setDraft(norm);
            if (norm !== value) onChange(norm);
          } else {
            setDraft(value);
          }
        }}
      />
      {error && <span className="text-[10px] text-destructive">{error}</span>}
    </div>
  );
}

function OutputRow({ out, taken, onChange, onRemove }: { out: GpsOutput; taken: string[]; onChange: (o: GpsOutput) => void; onRemove: () => void }) {
  const sentences = out.sentences?.length ? out.sentences : [...NMEA_SENTENCES];
  const toggle = (s: NmeaSentence, on: boolean) => {
    const next = NMEA_SENTENCES.filter((x) => (x === s ? on : sentences.includes(x)));
    if (!next.length) return; // An NMEA output sends at least one sentence.
    onChange({ ...out, sentences: next.length === NMEA_SENTENCES.length ? undefined : next });
  };
  return (
    <div className="flex flex-col gap-2 rounded-lg border p-2">
      <div className="flex items-start gap-2">
        <DeviceInput value={out.device} taken={taken} onChange={(device) => onChange({ ...out, device })} />
        <Select
          value={out.protocol}
          onValueChange={(v) => onChange(v === 'nmea' ? { device: out.device, protocol: 'nmea' } : { device: out.device, protocol: v as GpsProtocol })}
        >
          <SelectTrigger size="sm" className="w-36" aria-label="Protocol">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {GPS_PROTOCOLS.map((p) => (
              <SelectItem key={p} value={p}>
                {GPS_PROTOCOL_LABELS[p]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button variant="ghost" size="icon-sm" className="ml-auto" aria-label={`Remove ${out.device}`} onClick={onRemove}>
          <Trash2 />
        </Button>
      </div>
      {out.protocol === 'nmea' && (
        <div className="flex flex-wrap gap-1">
          {NMEA_SENTENCES.map((s) => (
            <Toggle key={s} size="sm" variant="outline" className="h-6 px-2 font-mono text-[11px] text-muted-foreground opacity-60 data-[state=on]:border-primary data-[state=on]:bg-primary/20 data-[state=on]:text-foreground data-[state=on]:opacity-100" pressed={sentences.includes(s)} onPressedChange={(on) => toggle(s, on)}>
              {s}
            </Toggle>
          ))}
        </div>
      )}
    </div>
  );
}

export function GpsOutputsEditor({ ctrl }: { ctrl: ShellController }) {
  const s = useShell(ctrl).settings;
  const outputs = s.gpsOutputs;
  const set = (gpsOutputs: GpsOutput[]) => ctrl.updateSettings({ gpsOutputs });
  const free = GPS_DEVICE_SUGGESTIONS.find((d) => !outputs.some((o) => o.device === d));

  return (
    <div className="flex flex-col gap-2">
      <datalist id={DEVICE_LIST_ID}>
        {GPS_DEVICE_SUGGESTIONS.map((d) => (
          <option key={d} value={d} />
        ))}
      </datalist>
      {outputs.length === 0 && <p className="text-xs text-muted-foreground">No outputs: every COMn: port carries NMEA.</p>}
      {outputs.map((o, i) => (
        <OutputRow
          key={`${i}-${o.device}`}
          out={o}
          taken={outputs.map((x) => x.device)}
          onChange={(n) => set(outputs.map((x, j) => (j === i ? n : x)))}
          onRemove={() => set(outputs.filter((_, j) => j !== i))}
        />
      ))}
      <Button
        variant="outline"
        size="sm"
        className="self-start"
        disabled={!free}
        onClick={() => free && set([...outputs, { device: free, protocol: 'nmea' }])}
      >
        <Plus /> Add output
      </Button>
      <div className="flex items-center gap-2 pt-1">
        <Switch id="gps-api" checked={s.gpsApi} onCheckedChange={(v) => ctrl.updateSettings({ gpsApi: v })} />
        <Label htmlFor="gps-api" className="font-normal">
          Provide gpsapi.dll (GPS Intermediate Driver)
        </Label>
      </div>
    </div>
  );
}
