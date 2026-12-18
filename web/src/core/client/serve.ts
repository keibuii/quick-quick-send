// Connects a SessionService to the worker's message port.

import { err } from '../../lib/result';
import type { CommandName, Reply, Request, WorkerMessage } from './commands';
import type { SessionService } from './service';

/** The worker's global scope, as used here. */
export interface ClientPort {
  postMessage(message: WorkerMessage): void;
  onmessage: ((event: MessageEvent<Request>) => void) | null;
}

/**
 * Answers commands from now on; those that arrive while the service is still
 * starting wait for it.
 */
export function serve(port: ClientPort, starting: Promise<SessionService>): void {
  // Storage or WASM is missing: every command says so.
  const ready = starting.catch(() => null);
  port.onmessage = ({ data }) => {
    void answer(ready, data).then((reply) => {
      port.postMessage({ kind: 'reply', id: data.id, reply });
    });
  };
}

async function answer(
  ready: Promise<SessionService | null>,
  { name, args }: Request,
): Promise<Reply<CommandName>> {
  const service = await ready;
  return service === null
    ? err({ code: 'UNSUPPORTED', message: 'storage or WebAssembly is not available' })
    : service.handle(name, args);
}
