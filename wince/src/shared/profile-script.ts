/**
 * Profile scripts: a device profile written as an ES module (wince-profile.js). Its default export is the profile
 * object, or a (possibly async) function returning it. Unlike a JSON profile it can hold code: each export of a
 * `hostDlls` plugin entry is a real function `(ctx, a0, a1, ...) => number | { ret, lastError }`, with module scope
 * for state. The shell evaluates it for the plain fields (resolution, registry, mounts, ...); the emulator worker
 * evaluates it again for the host DLL functions (functions cannot be posted between threads).
 */

/** Imports module source text. A data: URL works in pages, workers and Node alike. */
async function importSource(source: string): Promise<Record<string, unknown>> {
  const bytes = new TextEncoder().encode(source);
  let bin = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) bin += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  return (await import(/* @vite-ignore */ `data:text/javascript;base64,${btoa(bin)}`)) as Record<string, unknown>;
}

/** Runs the script and returns its profile object. Throws with a readable message when it does not give one. */
export async function evaluateProfileScript(source: string): Promise<Record<string, unknown>> {
  const mod = await importSource(source);
  let p = mod.default;
  if (typeof p === 'function') p = await (p as () => unknown)();
  if (typeof p !== 'object' || p === null || Array.isArray(p)) {
    throw new Error('A profile script must `export default` a profile object (or a function returning one)');
  }
  return p as Record<string, unknown>;
}

/** Whether a file name is a profile script rather than JSON. */
export function isProfileScriptName(name: string): boolean {
  return /\.m?js$/i.test(name);
}
