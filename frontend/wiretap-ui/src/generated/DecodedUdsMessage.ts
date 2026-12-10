// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { DecodedUdsRecord } from "./DecodedUdsRecord";
import type { UdsExchange } from "./UdsExchange";

/**
 * One UDS message a tunnel finished, decoded. It rides the frame that finished it.
 */
export type DecodedUdsMessage = { 
/**
 * The `[frame.can.<key>]` that declares the tunnel.
 */
channel: string, 
/**
 * Null for an ECU message that answered no open request.
 */
exchange: UdsExchange | null, node: string | null, peerId: number, 
/**
 * What the request and its answer decoded to, request first.
 */
records: Array<DecodedUdsRecord>, requestId: number, unsolicited: Array<number> | null, };
