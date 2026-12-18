// An in-memory stand-in for the OPFS directory API.

import type { OpfsDirectory, OpfsFileHandle, SyncAccessHandle } from './opfs';

class MemoryFile implements OpfsFileHandle {
  bytes = new Uint8Array(0);
  locked = false;

  createSyncAccessHandle(): Promise<SyncAccessHandle> {
    if (this.locked) {
      return Promise.reject(new Error('NoModificationAllowedError'));
    }
    this.locked = true;
    const handle: SyncAccessHandle = {
      read: (buffer, { at }) => {
        const part = this.bytes.subarray(at, at + buffer.length);
        buffer.set(part);
        return part.length;
      },
      write: (buffer, { at }) => {
        if (at + buffer.length > this.bytes.length) {
          handle.truncate(at + buffer.length);
        }
        this.bytes.set(buffer, at);
        return buffer.length;
      },
      truncate: (size) => {
        const next = new Uint8Array(size);
        next.set(this.bytes.subarray(0, size));
        this.bytes = next;
      },
      getSize: () => this.bytes.length,
      flush: () => undefined,
      close: () => {
        this.locked = false;
      },
    };
    return Promise.resolve(handle);
  }

  getFile(): Promise<File> {
    return Promise.resolve(new File([this.bytes.slice()], 'part'));
  }
}

export class MemoryDirectory implements OpfsDirectory {
  readonly entries = new Map<string, MemoryDirectory | MemoryFile>();

  getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<OpfsDirectory> {
    return Promise.resolve(this.entry(name, options?.create, () => new MemoryDirectory()));
  }

  getFileHandle(name: string, options?: { create?: boolean }): Promise<OpfsFileHandle> {
    return Promise.resolve(this.entry(name, options?.create, () => new MemoryFile()));
  }

  removeEntry(name: string): Promise<void> {
    return this.entries.delete(name)
      ? Promise.resolve()
      : Promise.reject(new Error('NotFoundError'));
  }

  private entry<T extends MemoryDirectory | MemoryFile>(
    name: string,
    create: boolean | undefined,
    make: () => T,
  ): T {
    const existing = this.entries.get(name) as T | undefined;
    if (existing !== undefined) {
      return existing;
    }
    if (create !== true) {
      throw new Error('NotFoundError');
    }
    const created = make();
    this.entries.set(name, created);
    return created;
  }
}
