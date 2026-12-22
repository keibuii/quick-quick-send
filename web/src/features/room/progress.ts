// Turns chunk counts per file into what the screens show: files and bytes.

import type { FileInfo, TargetProgress } from '../../core/session';
import type { IncomingFile, OutgoingFile, RoomState } from './state';

export interface Progress {
  files: number;
  filesDone: number;
  bytes: number;
  bytesDone: number;
}

interface Part {
  info: FileInfo;
  chunks: number;
  done: boolean;
}

function sum(parts: readonly Part[]): Progress {
  const total: Progress = { files: 0, filesDone: 0, bytes: 0, bytesDone: 0 };
  for (const { info, chunks, done } of parts) {
    total.files += 1;
    total.filesDone += done ? 1 : 0;
    total.bytes += info.size;
    total.bytesDone += done ? info.size : partialSize(info, chunks);
  }
  return total;
}

function partialSize({ size, totalChunks }: FileInfo, chunks: number): number {
  return totalChunks === 0 ? 0 : Math.round((size * Math.min(chunks, totalChunks)) / totalChunks);
}

/** Rounded down: 100% means finished. */
export function percent({ files, filesDone, bytes, bytesDone }: Progress): number {
  if (files > 0 && files === filesDone) {
    return 100;
  }
  return bytes === 0 ? 0 : Math.min(99, Math.floor((bytesDone / bytes) * 100));
}

const GAVE_UP: readonly TargetProgress['state'][] = ['rejected', 'gone', 'failed'];

function wanted(target: TargetProgress | undefined): target is TargetProgress {
  return target !== undefined && !GAVE_UP.includes(target.state);
}

/** What one member has of the files meant for them. */
export function peerProgress(state: RoomState, peerId: number): Progress {
  const parts: Part[] = [];
  for (const { info, targets, stopped } of state.outgoing.values()) {
    const target = targets.get(peerId);
    if (!stopped && wanted(target)) {
      parts.push({ info, chunks: target.acked, done: target.state === 'verified' });
    }
  }
  return sum(parts);
}

/** What this device has sent, whoever it is for. */
export function sendProgress(state: RoomState): Progress {
  const files = [...state.outgoing.values()].filter(isLive);
  return sum(files.map((f) => ({ info: f.info, chunks: f.sent, done: isDelivered(f) })));
}

/** What this device has of the files it accepted; from one peer or from all. */
export function receiveProgress(state: RoomState, from?: number): Progress {
  const files = [...state.incoming.values()].filter(
    (f) => f.state !== 'offered' && (from === undefined || f.from === from),
  );
  return sum(
    files.map((f) => ({ info: f.info, chunks: f.received, done: f.state === 'received' })),
  );
}

/** Somebody has the file or may still get it. */
function isLive({ targets, stopped, needsSource }: OutgoingFile): boolean {
  return !stopped && (needsSource || [...targets.values()].some(wanted));
}

function isDelivered({ targets }: OutgoingFile): boolean {
  const open = [...targets.values()].filter(wanted);
  return open.length > 0 && open.every((t) => t.state === 'verified');
}

/** Files somebody still waits for or is asked to take. */
export function filesBeingSent(state: RoomState): OutgoingFile[] {
  return [...state.outgoing.values()].filter((f) => isLive(f) && !f.needsSource && !isDelivered(f));
}

/** Files are on their way out: this page must stay open. */
export function isSending(state: RoomState): boolean {
  return filesBeingSent(state).length > 0;
}

export function isReceiving(state: RoomState): boolean {
  return [...state.incoming.values()].some((f) => f.state === 'receiving');
}

export function offeredFiles(state: RoomState): IncomingFile[] {
  return [...state.incoming.values()].filter((f) => f.state === 'offered');
}

export function receivedFiles(state: RoomState): IncomingFile[] {
  return [...state.incoming.values()].filter((f) => f.state === 'received');
}

export function filesWithoutSource(state: RoomState): OutgoingFile[] {
  return [...state.outgoing.values()].filter((f) => f.needsSource && !f.stopped);
}
