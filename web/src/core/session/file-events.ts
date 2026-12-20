// What file transfer reports to the UI. Plain data, like the room events.

import type { ErrorCode, FileId } from '../protocol';
import type { ReceiverState } from '../transfer/receiver';
import type { TargetState } from '../transfer/sender';

export interface FileInfo {
  fileId: FileId;
  name: string;
  size: number;
  mime: string;
  lastModified: number;
  totalChunks: number;
}

export type FileFailure =
  /** SHA-256 did not match: the chunks were deleted. */
  | 'hash_mismatch'
  | 'insufficient_storage'
  /** The file key could not be unwrapped. */
  | 'unsupported'
  /** The owner's file changed or cannot be read any more. */
  | 'unreadable'
  /** The relay stopped the file: a quota was reached. */
  | 'quota';

export type FileEvent =
  // Files others send to this device.
  | { type: 'file_offered'; from: number; file: FileInfo }
  | { type: 'receive_progress'; fileId: FileId; received: number; state: ReceiverState }
  /** Checked and complete: can be saved or shared. */
  | { type: 'file_received'; fileId: FileId; saved: boolean }
  // Files this device sends.
  | { type: 'file_announced'; file: FileInfo; targets: number[] }
  /** The relay refused the announcement; nothing was sent. */
  | { type: 'file_refused'; name: string; code: ErrorCode; message: string }
  /** Somebody accepted; the others get this long to answer (`startNow` skips it). */
  | { type: 'send_waiting'; fileId: FileId; startsInMs: number }
  | { type: 'send_progress'; fileId: FileId; sent: number; targets: Map<number, TargetProgress> }
  /** After a reload the `File` is gone: the user has to pick it again. */
  | { type: 'file_needs_source'; file: FileInfo }
  // Either way.
  | { type: 'file_failed'; fileId: FileId; reason: FileFailure }
  /** The other side cancelled. */
  | { type: 'file_cancelled'; fileId: FileId; by: number; reason: string };

export interface TargetProgress {
  state: TargetState;
  acked: number;
}
