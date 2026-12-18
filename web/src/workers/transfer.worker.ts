// Everything heavy off the main thread: encryption, hashing, OPFS writes and
// the connection to the relay (docs/design/06-web-client.md §2).

import { lockRoom } from '../core/client/room-lock';
import { serve, type ClientPort } from '../core/client/serve';
import { SessionService } from '../core/client/service';
import { loadPake } from '../core/crypto';
import { openDatabase } from '../core/storage/idb';
import { opfsRoot } from '../core/storage/opfs';
import { pruneExpired } from '../core/storage/retention';
import { connectWebSocket } from '../core/transport';

// The DOM lib types the global scope as a window, not as a worker.
const port = globalThis as unknown as ClientPort;

async function start(): Promise<SessionService> {
  const [db, root] = await Promise.all([openDatabase(), opfsRoot(), loadPake()]);
  await pruneExpired(db, root);
  return new SessionService({
    db,
    root,
    lockRoom,
    connect: (url) => connectWebSocket(url),
    emit: (event) => {
      port.postMessage({ kind: 'event', event });
    },
  });
}

serve(port, start());
