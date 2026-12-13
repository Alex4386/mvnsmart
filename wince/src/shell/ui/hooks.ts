/** React bindings for the shell controller. */
import { useEffect, useState, useSyncExternalStore } from 'react';
import type { GpsStatus } from '../../gps/controller';
import type { ShellController, ShellState } from '../controller';

/** The controller state; re-renders on every change. */
export function useShell(ctrl: ShellController): ShellState {
  return useSyncExternalStore(
    (fn) => ctrl.subscribe(fn),
    () => ctrl.state,
  );
}

export function useGpsStatus(ctrl: ShellController): GpsStatus {
  const [st, setSt] = useState<GpsStatus>(() => ctrl.gps.status());
  useEffect(() => ctrl.gps.subscribe(setSt), [ctrl]);
  return st;
}

/** Re-renders every `ms` milliseconds (clocks, uptime). */
export function useTicker(ms: number): void {
  const [, setNow] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(id);
  }, [ms]);
}
