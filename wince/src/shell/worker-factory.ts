/** Creates the emulator worker (src/host/worker.ts) and locates wince.wasm. */

export type WorkerFactory = () => Worker;

export function createEmulatorWorker(): Worker {
  return new Worker(new URL('../host/worker.ts', import.meta.url), { type: 'module', name: 'wince' });
}

/**
 * URL of the emulator, served from public/ (built by `npm run wince:wasm`). It is fetched at runtime, so the shell
 * builds and loads without it and reports the missing file instead.
 */
export function wasmUrl(): string {
  return new URL(`${import.meta.env.BASE_URL}wince.wasm`, location.href).href;
}
