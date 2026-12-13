/** The CE taskbar: Start button and menu, window buttons, GPS tray indicator and clock. */
import { useEffect, useState } from 'preact/hooks';
import type { GpsStatus } from '../../gps/controller';
import { TASKBAR_HEIGHT } from '../constants';
import { clockText } from '../screen';
import { CeButton, Icon } from './ce';

export interface StartItem {
  label: string;
  action: () => void;
  disabled?: boolean;
}

interface Props {
  items: StartItem[];
  windows: Array<{ id: number; title: string; active: boolean }>;
  onWindow: (id: number) => void;
  gps: GpsStatus;
}

export function gpsTray(s: GpsStatus): { color: string; text: string } {
  if (s.mode === 'off') return { color: '#808080', text: 'GPS off' };
  if (s.error && !s.fix) return { color: '#c00000', text: `GPS: ${s.error}` };
  if (!s.fix) return { color: '#e0c000', text: `GPS ${s.mode === 'sim' ? 'simulator' : 'browser'}: searching` };
  return { color: '#00a000', text: `GPS ${s.mode === 'sim' ? 'simulator' : 'browser'}: ${s.fix.lat.toFixed(5)}, ${s.fix.lon.toFixed(5)}` };
}

export function Taskbar({ items, windows, onWindow, gps }: Props) {
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    window.addEventListener('pointerdown', close);
    return () => window.removeEventListener('pointerdown', close);
  }, [open]);
  const tray = gpsTray(gps);

  return (
    <div class="ce ce-raised absolute inset-x-0 bottom-0 z-[80] flex items-center gap-1 px-[2px]" style={{ height: TASKBAR_HEIGHT }}>
      <div class="relative" onPointerDown={(e) => e.stopPropagation()}>
        <CeButton
          aria-haspopup="menu"
          aria-expanded={open}
          aria-pressed={open}
          class="flex items-center gap-1 px-1 font-bold"
          onClick={() => setOpen((o) => !o)}
        >
          <Icon kind="start" size={16} />
          Start
        </CeButton>
        {open && (
          <ul role="menu" aria-label="Start" class="ce-raised absolute bottom-[24px] left-0 flex min-w-[150px] p-[3px]">
            <li aria-hidden="true" class="ce-title mr-[2px] flex w-[18px] items-end justify-center pb-1 [writing-mode:vertical-rl] rotate-180">
              Windows CE
            </li>
            <li class="flex flex-1 flex-col">
              {items.map((it) => (
                <button
                  type="button"
                  role="menuitem"
                  disabled={it.disabled}
                  class="ce-focus px-2 py-[3px] text-left hover:bg-ce-highlight hover:text-white focus-visible:bg-ce-highlight focus-visible:text-white disabled:text-ce-shadow disabled:hover:bg-transparent"
                  onClick={() => {
                    setOpen(false);
                    it.action();
                  }}
                >
                  {it.label}
                </button>
              ))}
            </li>
          </ul>
        )}
      </div>
      <div class="flex min-w-0 flex-1 gap-[2px]">
        {windows.map((w) => (
          <CeButton key={w.id} aria-pressed={w.active} class="max-w-[110px] min-w-0 truncate text-left" onClick={() => onWindow(w.id)}>
            {w.title}
          </CeButton>
        ))}
      </div>
      <div class="ce-thin-sunken flex h-[20px] items-center gap-1 px-1" role="status">
        <span title={tray.text} aria-label={tray.text} style={{ color: tray.color }} class="flex">
          <Icon kind="gps" size={14} />
        </span>
        <time dateTime={now.toISOString()} aria-label={`Time ${clockText(now)}`}>
          {clockText(now)}
        </time>
      </div>
    </div>
  );
}
