import { SessionClient } from '../core/client';

/** Starts the transfer worker; the app needs exactly one. */
export function startTransferWorker(): SessionClient {
  // Vite bundles the worker only when it sees this exact expression.
  const worker = new Worker(new URL('./transfer.worker.ts', import.meta.url), {
    type: 'module',
    name: 'transfer',
  });
  return new SessionClient(worker);
}
