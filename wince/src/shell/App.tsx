/** The shell: toolbar, the device with its screen, side panels, folder mounting and drag & drop. */
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { LOG_SOURCE_SHELL, ZOOM_OPTIONS, type ZoomOption } from './constants';
import { ShellController } from './controller';
import { collectFromDrop, collectFromFileList, hasDirectoryPicker, pickFolderWithPicker, type CollectedFolder } from './mount';
import { zoomScale } from './screen';
import { useShell } from './ui/ce';
import { Device } from './ui/Device';
import { GpsPanel } from './ui/GpsPanel';
import { LogPanel } from './ui/LogPanel';
import { SettingsPanel } from './ui/SettingsPanel';
import { StatsPanel } from './ui/StatsPanel';

type Panel = 'log' | 'gps' | 'settings' | 'stats';
const PANELS: Array<{ id: Panel; label: string }> = [
  { id: 'log', label: 'Log' },
  { id: 'gps', label: 'GPS' },
  { id: 'settings', label: 'Settings' },
  { id: 'stats', label: 'Stats' },
];
/** Bezel padding and footer around the screen, in CSS pixels (for 'fit'). */
const BEZEL_W = 40;
const BEZEL_H = 76;

export function App() {
  const ctrl = useMemo(() => new ShellController(), []);
  useEffect(() => () => ctrl.dispose(), [ctrl]);
  const state = useShell(ctrl);
  const [panel, setPanel] = useState<Panel>('log');
  const [progress, setProgress] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const [avail, setAvail] = useState({ w: 800, h: 600 });

  useEffect(() => {
    const el = area.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setAvail({ w: el.clientWidth - BEZEL_W, h: el.clientHeight - BEZEL_H }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const scale = zoomScale(state.settings.zoom, state.screen.width, state.screen.height, avail.w, avail.h);

  const mountCollected = (f: CollectedFolder | null) => {
    setProgress(null);
    if (!f) return;
    if (f.files.length === 0 && f.dirs.length === 0) {
      ctrl.log('warn', LOG_SOURCE_SHELL, `"${f.name}" is empty; nothing mounted`);
      return;
    }
    ctrl.mountFolder(f);
  };
  const onProgress = (n: number, current: string) => setProgress(`Reading folder... ${n} files${current ? ` (${current})` : ''}`);
  const fail = (e: unknown) => {
    setProgress(null);
    ctrl.log('error', LOG_SOURCE_SHELL, `Cannot read the folder: ${(e as Error).message ?? e}`);
  };

  const mountFolder = () => {
    if (hasDirectoryPicker()) {
      setProgress('Choose a folder...');
      pickFolderWithPicker(onProgress).then(mountCollected, fail);
    } else {
      fileInput.current?.click();
    }
  };

  // Drag & drop of folders anywhere on the page.
  useEffect(() => {
    let depth = 0;
    const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files');
    const enter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth++;
      setDragging(true);
    };
    const leave = () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) setDragging(false);
    };
    const over = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      e.dataTransfer!.dropEffect = 'copy';
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth = 0;
      setDragging(false);
      setProgress('Reading dropped folder...');
      collectFromDrop(e.dataTransfer!, onProgress).then(({ folders, ignored }) => {
        setProgress(null);
        if (ignored.length) ctrl.log('warn', LOG_SOURCE_SHELL, `Only folders can be mounted; ignored ${ignored.join(', ')}`);
        for (const f of folders) mountCollected(f);
      }, fail);
    };
    window.addEventListener('dragenter', enter);
    window.addEventListener('dragleave', leave);
    window.addEventListener('dragover', over);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragenter', enter);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('dragover', over);
      window.removeEventListener('drop', drop);
    };
  }, [ctrl]);

  return (
    <div class="flex h-full flex-col">
      <header class="flex flex-wrap items-center gap-2 border-b border-neutral-800 bg-[#16191d] px-3 py-2 text-sm">
        <h1 class="mr-2 font-bold tracking-wide">wince</h1>
        <button type="button" class="panel-btn" onClick={mountFolder} disabled={progress !== null}>
          Mount folder...
        </button>
        <input
          ref={fileInput}
          type="file"
          class="hidden"
          aria-hidden="true"
          tabIndex={-1}
          // Preact sets this as the boolean DOM property, so "" would turn it off.
          // @ts-expect-error webkitdirectory is not in the JSX types
          webkitdirectory={true}
          multiple
          onChange={(e) => {
            const input = e.target as HTMLInputElement;
            if (input.files) mountCollected(collectFromFileList(input.files));
            input.value = '';
          }}
        />
        <label class="flex items-center gap-1">
          Zoom
          <select
            class="panel-input"
            value={state.settings.zoom}
            onChange={(e) => ctrl.updateSettings({ zoom: (e.target as HTMLSelectElement).value as ZoomOption })}
          >
            {ZOOM_OPTIONS.map((z) => (
              <option key={z} value={z}>
                {z === 'fit' ? 'Fit' : `${z}x`}
              </option>
            ))}
          </select>
        </label>
        {progress && (
          <span role="status" class="truncate text-xs text-neutral-400">
            {progress}
          </span>
        )}
        <span class="flex-1" />
        {state.phase === 'error' && (
          <span role="alert" class="text-xs text-red-400">
            {state.initError}
          </span>
        )}
      </header>

      <main class="flex min-h-0 flex-1 flex-col lg:flex-row">
        <div ref={area} class="flex min-h-[320px] min-w-0 flex-1 overflow-auto p-4">
          <div class="m-auto">
            <Device ctrl={ctrl} scale={scale} onMountFolder={mountFolder} onOpenPanel={(p) => setPanel(p)} />
          </div>
        </div>
        <aside class="flex min-h-[260px] flex-col border-neutral-800 bg-[#16191d] lg:w-[440px] lg:border-l" aria-label="Panels">
          <div role="tablist" aria-label="Panels" class="flex border-b border-neutral-800">
            {PANELS.map((p) => (
              <button
                key={p.id}
                type="button"
                role="tab"
                id={`tab-${p.id}`}
                aria-selected={panel === p.id}
                aria-controls={`panel-${p.id}`}
                class={`px-4 py-2 text-sm focus-visible:outline-2 focus-visible:outline-blue-500 ${panel === p.id ? 'border-b-2 border-blue-500 text-white' : 'text-neutral-400 hover:text-neutral-200'}`}
                onClick={() => setPanel(p.id)}
              >
                {p.label}
              </button>
            ))}
          </div>
          <div role="tabpanel" id={`panel-${panel}`} aria-labelledby={`tab-${panel}`} class="min-h-0 flex-1 overflow-auto p-3">
            {panel === 'log' && <LogPanel store={ctrl.logs} />}
            {panel === 'gps' && <GpsPanel ctrl={ctrl} />}
            {panel === 'settings' && <SettingsPanel ctrl={ctrl} />}
            {panel === 'stats' && <StatsPanel ctrl={ctrl} />}
          </div>
        </aside>
      </main>

      {dragging && (
        <div class="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-blue-950/60 text-lg text-white" aria-hidden="true">
          Drop a folder to mount it at the next storage card
        </div>
      )}
    </div>
  );
}
