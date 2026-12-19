// Writes received files straight into a folder the user chose once. Chrome and
// Edge only: other browsers have no `showDirectoryPicker` (Brave turns it off).

import type { SessionClient } from '../../core/client';
import { numberedName, portableName } from '../../lib/file-name';

interface Access {
  mode: 'readwrite';
}

/** The parts of the File System Access API that the DOM lib does not have. */
export interface Folder extends FileSystemDirectoryHandle {
  queryPermission(access: Access): Promise<PermissionState>;
  requestPermission(access: Access): Promise<PermissionState>;
}

export type FolderPicker = (
  options: Access & { id: string; startIn: 'downloads' },
) => Promise<Folder>;

const ACCESS: Access = { mode: 'readwrite' };

/** `undefined` where the browser cannot do this. */
export function browserFolderPicker(): FolderPicker | undefined {
  const { showDirectoryPicker } = window as { showDirectoryPicker?: FolderPicker };
  return showDirectoryPicker?.bind(window);
}

export class SaveFolder {
  private folder: Folder | null = null;
  private readonly listeners = new Set<() => void>();

  constructor(
    private readonly client: Pick<SessionClient, 'call'>,
    private readonly picker: FolderPicker | undefined,
  ) {}

  get supported(): boolean {
    return this.picker !== undefined;
  }

  readonly get = (): Folder | null => this.folder;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  /** Takes up the folder of an earlier visit. */
  async load(): Promise<void> {
    if (this.supported) {
      const reply = await this.client.call('save_folder', null);
      this.set(reply.ok ? (reply.value as Folder | null) : null);
    }
  }

  /** Needs a tap. `false` if the user closed the dialog or the browser refused. */
  async pick(): Promise<boolean> {
    try {
      const folder = await this.picker?.({ ...ACCESS, id: 'received', startIn: 'downloads' });
      if (folder === undefined) {
        return false;
      }
      this.set(folder);
      await this.client.call('set_save_folder', { folder });
      return true;
    } catch {
      return false;
    }
  }

  /** May be written to without asking. */
  async isOpen(): Promise<boolean> {
    return (await this.folder?.queryPermission(ACCESS)) === 'granted';
  }

  /** Needs a tap: the browser may ask the user again. */
  async open(): Promise<boolean> {
    return (await this.folder?.requestPermission(ACCESS)) === 'granted';
  }

  /** `false` if it could not be written; never replaces a file that is there. */
  async write(file: File): Promise<boolean> {
    if (this.folder === null) {
      return false;
    }
    let name: string | null = null;
    try {
      name = await freeName(this.folder, portableName(file.name));
      const handle = await this.folder.getFileHandle(name, { create: true });
      await file.stream().pipeTo(await handle.createWritable());
      return true;
    } catch {
      if (name !== null) {
        await this.folder.removeEntry(name).catch(() => undefined);
      }
      return false;
    }
  }

  /** For a folder that was deleted or moved. */
  async forgetIfGone(): Promise<void> {
    try {
      await this.folder?.keys().next();
    } catch (error) {
      if (error instanceof DOMException && error.name === 'NotFoundError') {
        this.set(null);
        await this.client.call('set_save_folder', { folder: null });
      }
    }
  }

  private set(folder: Folder | null): void {
    this.folder = folder;
    for (const listener of this.listeners) {
      listener();
    }
  }
}

async function freeName(folder: Folder, name: string): Promise<string> {
  let candidate = name;
  for (let n = 1; await exists(folder, candidate); n += 1) {
    candidate = numberedName(name, n);
  }
  return candidate;
}

async function exists(folder: Folder, name: string): Promise<boolean> {
  try {
    await folder.getFileHandle(name);
    return true;
  } catch (error) {
    if (error instanceof DOMException && error.name === 'NotFoundError') {
      return false;
    }
    // A folder of that name is in the way.
    if (error instanceof DOMException && error.name === 'TypeMismatchError') {
      return true;
    }
    throw error;
  }
}
