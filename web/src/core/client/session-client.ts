// The UI's end of the transfer worker.

import { err } from '../../lib/result';
import type { RoomEvent } from '../session';
import type { Args, CommandName, Reply, WorkerMessage } from './commands';

/** The parts of `Worker` used here. */
export interface WorkerPort {
  postMessage(message: unknown): void;
  onmessage: ((event: MessageEvent<WorkerMessage>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

const CRASHED = err({ code: 'INTERNAL' as const, message: 'the transfer worker stopped' });

export class SessionClient {
  private readonly pending = new Map<number, (reply: Reply<CommandName>) => void>();
  private readonly listeners = new Set<(event: RoomEvent) => void>();
  private nextId = 1;
  private crashed = false;

  constructor(private readonly port: WorkerPort) {
    port.onmessage = ({ data }) => {
      if (data.kind === 'event') {
        for (const listener of this.listeners) {
          listener(data.event);
        }
      } else {
        this.pending.get(data.id)?.(data.reply);
        this.pending.delete(data.id);
      }
    };
    // The worker's script failed to load or threw outside a command.
    port.onerror = () => {
      this.crashed = true;
      for (const resolve of this.pending.values()) {
        resolve(CRASHED);
      }
      this.pending.clear();
    };
  }

  /** Never rejects: failures are values. */
  call<K extends CommandName>(name: K, args: Args<K>): Promise<Reply<K>> {
    if (this.crashed) {
      return Promise.resolve(CRASHED);
    }
    const id = this.nextId;
    this.nextId += 1;
    return new Promise((resolve) => {
      // The worker answers command K with a Reply<K>.
      this.pending.set(id, resolve);
      this.port.postMessage({ id, name, args });
    });
  }

  /** Returns the function that stops listening. */
  subscribe(listener: (event: RoomEvent) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
}
