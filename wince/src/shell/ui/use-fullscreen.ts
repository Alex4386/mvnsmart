/**
 * Full screen for the device screen. The whole document goes full screen (dialogs and toasts are portalled to the
 * body and must stay visible) and the shell switches to an immersive layout. Where the Fullscreen API is missing
 * (iPhone Safari) the immersive layout alone fills the viewport.
 */
import { useCallback, useEffect, useState } from 'react';

interface WebkitDocument {
  webkitFullscreenEnabled?: boolean;
  webkitFullscreenElement?: Element | null;
  webkitExitFullscreen?: () => Promise<void> | void;
}
interface WebkitElement {
  webkitRequestFullscreen?: () => Promise<void> | void;
}
interface LockableOrientation {
  lock?: (o: 'landscape' | 'portrait') => Promise<void>;
  unlock?: () => void;
}

const doc = () => document as Document & WebkitDocument;
const nativeElement = () => doc().fullscreenElement ?? doc().webkitFullscreenElement ?? null;

export function fullscreenSupported(): boolean {
  return !!(doc().fullscreenEnabled || doc().webkitFullscreenEnabled);
}

export interface Fullscreen {
  /** The immersive layout is on (native full screen or the fallback). */
  active: boolean;
  /** True when the browser's full screen is in use (Esc leaves it). */
  native: boolean;
  enter: (screen?: { width: number; height: number }) => void;
  exit: () => void;
  toggle: (screen?: { width: number; height: number }) => void;
}

export function useFullscreen(): Fullscreen {
  const [native, setNative] = useState(false);
  const [pseudo, setPseudo] = useState(false);

  useEffect(() => {
    const sync = () => setNative(nativeElement() !== null);
    document.addEventListener('fullscreenchange', sync);
    document.addEventListener('webkitfullscreenchange', sync);
    return () => {
      document.removeEventListener('fullscreenchange', sync);
      document.removeEventListener('webkitfullscreenchange', sync);
    };
  }, []);

  const enter = useCallback((screenSize?: { width: number; height: number }) => {
    const el = document.documentElement as HTMLElement & WebkitElement;
    const req = el.requestFullscreen?.bind(el) ?? el.webkitRequestFullscreen?.bind(el);
    if (!fullscreenSupported() || !req) {
      setPseudo(true);
      return;
    }
    Promise.resolve(req())
      .then(() => {
        // Phones: turn to the screen's orientation where the browser allows it (it may refuse; that is fine).
        if (!screenSize) return;
        const o = screen.orientation as ScreenOrientation & LockableOrientation;
        o?.lock?.(screenSize.width >= screenSize.height ? 'landscape' : 'portrait').catch(() => {});
      })
      .catch(() => setPseudo(true));
  }, []);

  const exit = useCallback(() => {
    setPseudo(false);
    if (nativeElement()) {
      (screen.orientation as ScreenOrientation & LockableOrientation)?.unlock?.();
      const d = doc();
      void Promise.resolve((d.exitFullscreen?.bind(d) ?? d.webkitExitFullscreen?.bind(d))?.()).catch(() => {});
    }
  }, []);

  const active = native || pseudo;
  const toggle = useCallback((s?: { width: number; height: number }) => (active ? exit() : enter(s)), [active, enter, exit]);
  return { active, native, enter, exit, toggle };
}
