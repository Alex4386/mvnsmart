/// <reference lib="webworker" />
/**
 * The emulator worker: runs wince.wasm and speaks shared/protocol.ts with the shell.
 * Messages are handled strictly in order (init and mount are asynchronous and must finish before what follows).
 */
import type { FromWorker, ToWorker } from '../shared/protocol';
import { EmulatorHost } from './emulator-host';

const scope = self as unknown as DedicatedWorkerGlobalScope;

const post = (msg: FromWorker, transfer: Transferable[] = []): void => scope.postMessage(msg, transfer);
const host = new EmulatorHost(post);

async function handle(msg: ToWorker): Promise<void> {
  // After a wasm trap the instance is unusable: replace it before anything else talks to it.
  if (msg.type !== 'init') await host.recover();
  switch (msg.type) {
    case 'init':
      return host.init(msg.config, msg.canvas, msg.wasmUrl, msg.cancel);
    case 'mount':
      return host.mount(msg.spec);
    case 'unmount':
      return host.unmount(msg.cePath);
    case 'list':
      return host.list(msg.reqId, msg.cePath);
    case 'run':
      return host.run(msg.exePath, msg.cmdLine);
    case 'stop':
      return host.stop();
    case 'input':
      return host.input(msg.event);
    case 'gpsFix':
      return host.gpsFix(msg.fix, msg.time);
    case 'setConfig':
      return host.setConfig(msg.config);
  }
}

let chain: Promise<void> = Promise.resolve();

scope.onmessage = (ev: MessageEvent<ToWorker>) => {
  const msg = ev.data;
  // Order matters (a 'run' queued behind a 'mount' must see the mount), so everything goes through one chain.
  chain = chain
    .then(() => handle(msg))
    .catch((e: unknown) => host.log(3, 'host', `Error handling '${msg.type}': ${(e as Error)?.stack ?? e}`));
};
