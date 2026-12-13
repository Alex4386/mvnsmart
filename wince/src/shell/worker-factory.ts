/**
 * Creates the emulator worker.
 *
 * The real worker is src/worker/worker.ts (written by the integrator). It is picked up through import.meta.glob, which
 * yields an empty object instead of a build error while that file does not exist yet; until then the shell falls back
 * to the development mock (src/worker/mock-worker.ts). Add `?worker=mock` to the page URL to force the mock.
 *
 * TODO(integrator): once src/worker/worker.ts is final, replace the body of createEmulatorWorker with the single line
 *   return new Worker(new URL('../worker/worker.ts', import.meta.url), { type: 'module', name: 'wince' });
 * and delete src/worker/mock-worker.ts.
 */

export type WorkerFactory = () => Worker;
export type WorkerKind = 'real' | 'mock';

const realWorker = import.meta.glob<{ new (options?: { name?: string }): Worker }>('../worker/worker.ts', {
  query: '?worker',
  import: 'default',
  eager: true,
});

export function createMockWorker(): Worker {
  return new Worker(new URL('../worker/mock-worker.ts', import.meta.url), { type: 'module', name: 'wince-mock' });
}

export function availableWorkerKind(): WorkerKind {
  const forceMock = typeof location !== 'undefined' && new URLSearchParams(location.search).get('worker') === 'mock';
  return !forceMock && Object.keys(realWorker).length > 0 ? 'real' : 'mock';
}

export function createEmulatorWorker(): Worker {
  const Ctor = Object.values(realWorker)[0];
  if (Ctor && availableWorkerKind() === 'real') return new Ctor({ name: 'wince' });
  return createMockWorker();
}

/** URL of the CPU core, served from public/. */
export function coreWasmUrl(): string {
  return new URL(`${import.meta.env.BASE_URL}wince_core.wasm`, location.href).href;
}
