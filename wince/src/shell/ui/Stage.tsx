/**
 * The device screen. The canvas is handed to the worker once and never recreated; while nothing runs an empty state
 * covers it. Pointer and keyboard input are mapped to guest coordinates and virtual keys.
 */
import { FolderOpen, Minimize, MonitorSmartphone } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { cn } from '@/lib/utils';
import type { ShellController } from '../controller';
import { mapKey } from '../keymap';
import { Button } from '@/components/ui/button';
import { Spinner } from '@/components/ui/spinner';
import { fillScale, mapPointer, zoomScale } from '../screen';
import { useShell } from './hooks';

/** Padding around the screen inside the stage, in CSS pixels (for 'fit'). */
const STAGE_PAD = 32;

interface Props {
  ctrl: ShellController;
  /** Shown in the empty state (mount actions). */
  emptyActions: ReactNode;
  /** Full screen: the screen fills the viewport, scaled to fit, without the frame. */
  immersive?: boolean;
  onExitImmersive?: () => void;
  /** Take all the room (the side panel is hidden). */
  expand?: boolean;
}

export function Stage({ ctrl, emptyActions, immersive = false, onExitImmersive, expand = false }: Props) {
  const state = useShell(ctrl);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const areaRef = useRef<HTMLDivElement>(null);
  const pressed = useRef(false);
  const [avail, setAvail] = useState({ w: 640, h: 480 });
  const { width, height } = state.screen;
  const running = state.phase === 'running';
  const pad = immersive ? 0 : STAGE_PAD;
  const scale = immersive
    ? fillScale(width, height, avail.w, avail.h)
    : zoomScale(state.settings.zoom, width, height, avail.w - pad, avail.h - pad);

  useEffect(() => {
    const el = areaRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setAvail({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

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
  }, [running, immersive]);

  const pointer = (action: 'down' | 'move' | 'up', e: PointerEvent<HTMLDivElement>) => {
    if (!running) return;
    const p = mapPointer(e.clientX, e.clientY, e.currentTarget.getBoundingClientRect(), width, height);
    ctrl.input({ kind: 'pointer', action, x: p.x, y: p.y });
  };
  const release = (e: PointerEvent<HTMLDivElement>) => {
    if (!pressed.current) return;
    pressed.current = false;
    pointer('up', e);
  };
  const key = (action: 'down' | 'up', e: KeyboardEvent<HTMLDivElement>) => {
    if (!running) return;
    const k = mapKey(e.nativeEvent);
    if (!k) return;
    e.preventDefault();
    ctrl.input({ kind: 'key', action, vk: k.vk, char: action === 'down' ? k.char : undefined });
  };

  const waitingFor = state.profile?.pending[0];
  const w = width * scale;
  const h = height * scale;

  return (
    <div
      ref={areaRef}
      className={cn(
        'relative flex min-w-0',
        immersive
          ? 'fixed inset-0 z-40 overflow-hidden bg-black'
          : cn('min-h-[260px] overflow-auto bg-muted/30 p-4 lg:h-auto lg:flex-1', expand ? 'flex-1' : 'h-[55dvh] flex-none'),
      )}
    >
      {immersive && onExitImmersive && (
        <Button
          variant="secondary"
          size="icon-sm"
          aria-label="Exit full screen"
          className="absolute top-2 right-2 z-10 opacity-40 transition-opacity hover:opacity-100 focus-visible:opacity-100"
          onClick={onExitImmersive}
        >
          <Minimize />
        </Button>
      )}
      <div className="m-auto flex flex-col items-center gap-2">
        <div className={cn(!immersive && 'rounded-xl border bg-card p-2 shadow-lg')}>
          <div
            ref={screenRef}
            role="application"
            aria-label={running ? `Windows CE screen running ${state.running}` : 'Windows CE screen'}
            tabIndex={running ? 0 : -1}
            className={cn('relative overflow-hidden bg-black outline-none', !immersive && 'rounded-sm focus-visible:ring-3 focus-visible:ring-ring/50')}
            style={{ width: w, height: h, touchAction: 'none' }}
            onPointerDown={(e) => {
              if (!running) return;
              e.currentTarget.setPointerCapture(e.pointerId);
              e.currentTarget.focus();
              pressed.current = true;
              ctrl.audio.unlock();
              pointer('down', e);
            }}
            onPointerMove={(e) => pressed.current && pointer('move', e)}
            onPointerUp={release}
            onPointerCancel={release}
            onKeyDown={(e) => key('down', e)}
            onKeyUp={(e) => key('up', e)}
            onContextMenu={(e) => running && e.preventDefault()}
          >
            <canvas
              ref={canvasRef}
              // No width/height props: after transferControlToOffscreen only the worker may size the buffer.
              className={cn('pixelated absolute top-0 left-0 block', !running && 'invisible')}
              style={{ width: w, height: h }}
            />
            {!running && (
              <Empty className="absolute inset-0 gap-3 overflow-auto border-0 p-3 text-white">
                <EmptyHeader className="gap-1">
                  <EmptyMedia variant="icon" className="bg-white/10 text-white">
                    {state.mounts.length ? <FolderOpen /> : <MonitorSmartphone />}
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">
                    {waitingFor ? `Mount storage for ${waitingFor}` : state.mounts.length ? 'Pick a program' : 'No storage mounted'}
                  </EmptyTitle>
                  <EmptyDescription className="text-xs text-white/60">
                    {waitingFor
                      ? `Profile "${state.profile?.name}" needs a folder or zip/7z archive there${state.profile?.autorun ? '; then its program starts' : ''}.`
                      : state.mounts.length
                        ? 'Double-click an .exe in Files to run it.'
                        : 'Mount a folder, a zip/7z archive or an archive URL as a storage card.'}
                  </EmptyDescription>
                </EmptyHeader>
                {(!state.mounts.length || waitingFor) && <EmptyContent>{emptyActions}</EmptyContent>}
              </Empty>
            )}
            {/* Pointer events stay out of the screen: it captures the pointer, which would swallow the button's click. */}
            {state.busy && (
              <div
                role="status"
                onPointerDown={(e) => e.stopPropagation()}
                className="absolute inset-x-2 bottom-2 flex items-center gap-2 rounded-md bg-black/75 px-2 py-1.5 text-xs text-white"
              >
                <Spinner className="size-3.5 shrink-0" />
                <span className="min-w-0 flex-1 truncate">{state.busy}</span>
                {state.running && (
                  <button type="button" className="shrink-0 rounded border border-white/40 px-1.5 py-0.5 hover:bg-white/15" onClick={() => ctrl.stop()}>
                    Stop
                  </button>
                )}
              </div>
            )}
          </div>
        </div>
        <p className={cn('text-xs text-muted-foreground tabular-nums', immersive && 'hidden')}>
          {width}×{height} @ {Number.isInteger(scale) ? `${scale}x` : `${scale.toFixed(2)}x`}
          {state.frameFallback ? ' · frames by message' : ''}
        </p>
      </div>
    </div>
  );
}
