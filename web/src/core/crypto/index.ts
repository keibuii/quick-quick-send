// End-to-end encryption (docs/security/crypto-spec.md): SPAKE2 pairing,
// key schedule, SAS, per-file keys and chunk encryption. The relay never
// sees any key or plaintext.

export { NONCE_LEN } from './aead';
export type { OpenError } from './aead';
export { chunkNonce, openChunk, openFileDone, sealChunk, sealFileDone } from './chunk';
export type { ChunkPosition } from './chunk';
export {
  generateFileKey,
  openManifest,
  sealManifest,
  unwrapFileKey,
  wrapFileKey,
} from './file-key';
export type { Direction, UnwrapError } from './file-key';
export {
  loadPake,
  PAKE_COMMIT_LEN,
  PAKE_MODE,
  pakeRequest,
  parsePakeRequest,
  SPAKE2_MESSAGE_LEN,
  startPake,
} from './pake';
export type { PakeExchange, PakeMode, PakeRole } from './pake';
export {
  derivePairKeys,
  importPairKey,
  keyConfirm,
  pairingContext,
  pakeCommitment,
  transcript,
  verifyKeyConfirm,
} from './pairing';
export type { PairKeys, PakeMessages } from './pairing';
export { generateInviteId, generatePin, generateSecret, parseSecret, toBase64Url } from './random';
export { SAS_EMOJI, sasEmoji } from './sas';
export { generateStorageKey, openFileKeyFromStorage, sealFileKeyForStorage } from './storage-key';
