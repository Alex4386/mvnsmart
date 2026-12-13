/**
 * The device: a dark bezel around a crisp screen. The emulator canvas (handed to the worker) is shown while a
 * program runs; otherwise the host-drawn desktop covers it.
 */
import { useEffect, useRef } from 'preact/hooks';
import type { ShellController } from '../controller';
import { mapKey } from '../keymap';
import { mapPointer } from '../screen';
import { useShell } from './ce';
import { Desktop } from './Desktop';

interface Props {
  ctrl: ShellController;
  scale: number;
  onMountFolder: () => void;
  onOpenPanel: (panel: 'settings' | 'gps' | 'log') => void;
}

export function Device({ ctrl, scale, onMountFolder, onOpenPanel }: Props) {
  const state = useShell(ctrl);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const pressed = useRef(false);
  const { width, height } = state.screen;
  const running = state.phase === 'running';

  // Hand the canvas to the worker once; it is never recreated.
  useEffect(() => {
    ctrl.start(canvasRef.current);
  }, [ctrl]);

  // Without OffscreenCanvas transfer the worker posts frames; draw them here.
  useEffect(() => {
    if (!state.frameFallback) return;
    ctrl.onFrame((f) => {
      const c = canvasRef.current;
      const ctx = c?.getContext('2d');
      if (!c || !ctx) return;
      if (c.width !== f.width || c.height !== f.height) {
        c.width = f.width;
        c.height = f.height;
      }
      ctx.putImageData(new ImageData(new Uint8ClampedArray(f.rgba), f.width, f.height), 0, 0);
    });
    return () => ctrl.onFrame(null);
  }, [ctrl, state.frameFallback]);

  useEffect(() => {
    if (running) screenRef.current?.focus();
  }, [running]);

  const pointer = (action: 'down' | 'move' | 'up', e: PointerEvent) => {
    if (!running) return;
    const p = mapPointer(e.clientX, e.clientY, (e.currentTarget as HTMLElement).getBoundingClientRect(), width, height);
    ctrl.input({ kind: 'pointer', action, x: p.x, y: p.y });
  };

  const key = (action: 'down' | 'up', e: KeyboardEvent) => {
    if (!running) return;
    const k = mapKey(e);
    if (!k) return;
    e.preventDefault();
    ctrl.input({ kind: 'key', action, vk: k.vk, char: action === 'down' ? k.char : undefined });
  };

  return (
    <div class="inline-flex flex-col items-center gap-2 rounded-[18px] border border-black bg-gradient-to-b from-[#2b2b2e] to-[#141416] p-4 shadow-[0_10px_30px_rgba(0,0,0,0.6),inset_0_1px_0_rgba(255,255,255,0.08)]">
      <div class="rounded-[4px] bg-black p-[3px] shadow-[inset_0_0_6px_rgba(0,0,0,0.9)]">
        <div
          ref={screenRef}
          role="application"
          aria-label={running ? `Windows CE screen running ${state.running}` : 'Windows CE desktop'}
          tabIndex={running ? 0 : -1}
          class="relative overflow-hidden outline-none focus-visible:ring-2 focus-visible:ring-blue-400"
          style={{ width: width * scale, height: height * scale, touchAction: 'none', cursor: running ? 'default' : undefined }}
          onPointerDown={(e) => {
            if (!running) return;
            (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
            (e.currentTarget as HTMLElement).focus();
            pressed.current = true;
            ctrl.audio.unlock();
            pointer('down', e);
          }}
          onPointerMove={(e) => {
            if (pressed.current) pointer('move', e);
          }}
          onPointerUp={(e) => {
            if (!pressed.current) return;
            pressed.current = false;
            pointer('up', e);
          }}
          onPointerCancel={(e) => {
            if (!pressed.current) return;
            pressed.current = false;
            pointer('up', e);
          }}
          onKeyDown={(e) => key('down', e)}
          onKeyUp={(e) => key('up', e)}
          onContextMenu={(e) => running && e.preventDefault()}
        >
          <canvas
            ref={canvasRef}
            // No width/height props: after transferControlToOffscreen only the worker may size the buffer.
            class="pixelated absolute left-0 top-0 block"
            style={{ width: width * scale, height: height * scale, visibility: running ? 'visible' : 'hidden', background: '#000' }}
          />
          {!running && (
            <div class="absolute left-0 top-0 origin-top-left" style={{ width, height, transform: `scale(${scale})` }}>
              <Desktop ctrl={ctrl} width={width} height={height} onMountFolder={onMountFolder} onOpenPanel={onOpenPanel} />
            </div>
          )}
        </div>
      </div>
      <div class="flex w-full items-center justify-between text-[11px] text-neutral-400">
        <span aria-hidden="true" class="tracking-[0.3em]">
          WINDOWS CE
        </span>
        <span>
          {width}×{height} @ {Number.isInteger(scale) ? `${scale}x` : `${scale.toFixed(2)}x`}
        </span>
        <button
          type="button"
          class="panel-btn border-red-900 bg-red-950 text-red-100 hover:bg-red-900"
          disabled={!running}
          onClick={() => ctrl.stop()}
          aria-label="Stop the running program"
        >
          ■ Stop
        </button>
      </div>
    </div>
  );
}
