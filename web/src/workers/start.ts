import { SessionClient } from '../core/client';

/** Starts the transfer worker; the app needs exactly one. */
export function startTransferWorker(): SessionClient {
  const url = new URL('./transfer.worker.ts', import.meta.url);
  return new SessionClient(new Worker(url, { type: 'module', name: 'transfer' }));
}
