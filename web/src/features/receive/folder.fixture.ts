import type { SessionClient } from '../../core/client';
import { ok } from '../../lib/result';
import type { Folder } from './save-folder';

const notFound = () => new DOMException('', 'NotFoundError');

/** A folder on disk, in memory. */
export class MemoryFolder {
  readonly kind = 'directory';
  readonly name = 'QuicQuicSend';
  readonly files = new Map<string, string>();
  permission: PermissionState = 'granted';
  gone = false;
  /** Names the disk refuses halfway through writing. */
  readonly broken = new Set<string>();

  asFolder(): Folder {
    return this as unknown as Folder;
  }

  queryPermission = () => Promise.resolve(this.permission);
  requestPermission = () => Promise.resolve(this.permission);

  getFileHandle(name: string, options?: { create?: boolean }) {
    if (this.gone || (!this.files.has(name) && options?.create !== true)) {
      return Promise.reject(notFound());
    }
    this.files.set(name, this.files.get(name) ?? '');
    return Promise.resolve({ createWritable: () => Promise.resolve(this.writable(name)) });
  }

  removeEntry(name: string) {
    return this.files.delete(name) ? Promise.resolve() : Promise.reject(notFound());
  }

  keys() {
    return { next: () => (this.gone ? Promise.reject(notFound()) : Promise.resolve({})) };
  }

  private writable(name: string): WritableStream<Uint8Array> {
    const decoder = new TextDecoder();
    return new WritableStream({
      write: (chunk) => {
        if (this.broken.has(name)) {
          throw new DOMException('', 'QuotaExceededError');
        }
        this.files.set(name, (this.files.get(name) ?? '') + decoder.decode(chunk));
      },
    });
  }
}

/** Remembers the chosen folder as the worker does. */
export function folderClient(stored: Folder | null = null) {
  const state = { stored };
  const call = (name: string, args: { folder: Folder | null } | null) => {
    if (name === 'set_save_folder') {
      state.stored = args?.folder ?? null;
      return Promise.resolve(ok(null));
    }
    return Promise.resolve(ok(state.stored));
  };
  return { state, client: { call } as unknown as Pick<SessionClient, 'call'> };
}
