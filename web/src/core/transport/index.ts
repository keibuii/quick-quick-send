// Connection to the relay: WebSocket by default (ADR-0009), reconnect with
// backoff, keepalive. The session layer runs HELLO / JOIN_ROOM on top.

export { backoffDelay } from './backoff';
export { CLOSE_SILENT, keepAlive } from './keepalive';
export type { KeepaliveOptions } from './keepalive';
export { maintainConnection } from './reconnect';
export type { ConnectionHandlers, ConnectionState, ReconnectOptions, Verdict } from './reconnect';
export { TransportClosedError } from './transport';
export type { CloseInfo, Transport } from './transport';
export { CLOSE_NORMAL, connectWebSocket, WS_SUBPROTOCOL } from './websocket';
export type { ConnectError, WebSocketOptions } from './websocket';
