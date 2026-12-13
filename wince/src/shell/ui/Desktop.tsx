/** The host-drawn CE 5.0 desktop shown while no program runs: icons, Explorer windows, taskbar and dialogs. */
import { useEffect, useState } from 'preact/hooks';
import type { GpsStatus } from '../../gps/controller';
import type { ShellController } from '../controller';
import { CE_ROOT, TASKBAR_HEIGHT } from '../constants';
import { ceBaseName, splitCommandLine } from '../mount-paths';
import { useShell, Icon } from './ce';
import { ExitDialog, InitErrorDialog, RunDialog } from './Dialogs';
import { Explorer } from './Explorer';
import { Taskbar } from './Taskbar';

interface Props {
  ctrl: ShellController;
  width: number;
  height: number;
  onMountFolder: () => void;
  onOpenPanel: (panel: 'settings' | 'gps' | 'log') => void;
}

interface Win {
  id: number;
  path: string;
}

type Prompt = { kind: 'run' } | { kind: 'args'; exe: string } | null;

let nextWinId = 1;

export function Desktop({ ctrl, width, height, onMountFolder, onOpenPanel }: Props) {
  const state = useShell(ctrl);
  const [wins, setWins] = useState<Win[]>([]);
  const [prompt, setPrompt] = useState<Prompt>(null);
  const [selIcon, setSelIcon] = useState<string | null>(null);
  const [gps, setGps] = useState<GpsStatus>(() => ctrl.gps.status());
  useEffect(() => ctrl.gps.subscribe(setGps), [ctrl]);

  const openExplorer = (path: string) => {
    setWins((w) => [...w, { id: nextWinId++, path }]);
  };
  const toFront = (id: number) => setWins((w) => [...w.filter((x) => x.id !== id), ...w.filter((x) => x.id === id)]);
  const icons = [
    { key: CE_ROOT, label: 'My Device', kind: 'device' as const },
    ...state.mounts.map((m) => ({ key: m.cePath, label: ceBaseName(m.cePath), kind: 'storage' as const, note: m })),
  ];
  const workH = height - TASKBAR_HEIGHT;
  const winW = Math.min(width - 16, 420);
  const winH = Math.min(workH - 16, 230);

  return (
    <div class="ce absolute inset-0 select-none overflow-hidden bg-ce-desktop" onPointerDown={() => ctrl.audio.unlock()}>
      <ul class="absolute left-1 top-1 flex flex-col flex-wrap gap-1" style={{ maxHeight: workH - 8 }} aria-label="Desktop">
        {icons.map((ic) => (
          <li key={ic.key}>
            <button
              type="button"
              class="ce-focus flex w-[72px] flex-col items-center gap-[2px] p-[2px] text-white"
              onClick={() => setSelIcon(ic.key)}
              onDblClick={() => openExplorer(ic.key)}
              onKeyDown={(e) => e.key === 'Enter' && openExplorer(ic.key)}
              title={'note' in ic && ic.note ? `${ic.note.name}: ${ic.note.files} files, ${ic.note.status}${ic.note.persistent ? ', saved in OPFS' : ', writes in memory'}` : ic.label}
            >
              <Icon kind={ic.kind} />
              <span class={`px-[2px] text-center leading-tight ${selIcon === ic.key ? 'ce-selected outline-1 outline-dotted outline-white' : ''}`}>{ic.label}</span>
            </button>
          </li>
        ))}
      </ul>

      {state.mounts.length === 0 && wins.length === 0 && (
        <p class="absolute bottom-[34px] right-2 max-w-[60%] text-right text-white/90">
          Mount a folder with the app (Start, Mount folder... or drag it here), then open it and double-click the .exe.
        </p>
      )}

      {wins.map((w, i) => (
        <div key={w.id} onPointerDown={() => toFront(w.id)}>
          <Explorer
            ctrl={ctrl}
            path={w.path}
            onPath={(p) => setWins((all) => all.map((x) => (x.id === w.id ? { ...x, path: p } : x)))}
            onClose={() => setWins((all) => all.filter((x) => x.id !== w.id))}
            onRunWithArgs={(exe) => setPrompt({ kind: 'args', exe })}
            style={{ left: 8 + ((w.id * 16) % 64), top: 4 + ((w.id * 12) % 48), width: winW, height: winH, zIndex: 10 + i }}
          />
        </div>
      ))}

      {prompt?.kind === 'run' && (
        <RunDialog
          title="Run"
          label="Type the name of a program (with arguments):"
          initial=""
          screenW={width}
          screenH={workH}
          onCancel={() => setPrompt(null)}
          onOk={(t) => {
            setPrompt(null);
            const { exe, args } = splitCommandLine(t);
            if (exe) ctrl.run(exe, args);
          }}
        />
      )}
      {prompt?.kind === 'args' && (
        <RunDialog
          title={`Run ${ceBaseName(prompt.exe)}`}
          label="Arguments:"
          initial=""
          screenW={width}
          screenH={workH}
          onCancel={() => setPrompt(null)}
          onOk={(t) => {
            setPrompt(null);
            ctrl.run(prompt.exe, t.trim());
          }}
        />
      )}
      {state.lastExit && <ExitDialog report={state.lastExit} screenW={width} screenH={workH} onClose={() => ctrl.dismissExit()} />}
      {state.phase === 'error' && state.initError && <InitErrorDialog message={state.initError} screenW={width} screenH={workH} />}
      {state.phase === 'starting' && <p class="absolute bottom-[34px] left-2 text-white">Starting the emulator...</p>}

      <Taskbar
        gps={gps}
        windows={wins.map((w, i) => ({ id: w.id, title: w.path === CE_ROOT ? 'My Device' : ceBaseName(w.path), active: i === wins.length - 1 }))}
        onWindow={toFront}
        items={[
          { label: 'Explorer', action: () => openExplorer(CE_ROOT) },
          { label: 'Run...', action: () => setPrompt({ kind: 'run' }), disabled: state.phase !== 'ready' },
          { label: 'Mount folder...', action: onMountFolder },
          { label: 'GPS...', action: () => onOpenPanel('gps') },
          { label: 'Settings...', action: () => onOpenPanel('settings') },
          { label: 'Log', action: () => onOpenPanel('log') },
        ]}
      />
    </div>
  );
}
