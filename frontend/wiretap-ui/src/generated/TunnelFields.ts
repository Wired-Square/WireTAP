// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { IsoTpTunnelAddressing } from "./IsoTpTunnelAddressing";
import type { IsoTpTunnelPayload } from "./IsoTpTunnelPayload";
import type { TunnelProtocol } from "./TunnelProtocol";

/**
 * A CAN frame's `tunnel`, for [`super::EditOp::SetTunnel`]. Keys of the other
 * protocol are ignored, and removed from the file.
 */
export type TunnelFields = { protocol: TunnelProtocol, deviceAddress?: number | null, vendorFunctions?: Array<number>, 
/**
 * Not written when false.
 */
allowBroadcast?: boolean | null, peer?: number | null, 
/**
 * Not written when normal.
 */
addressing?: IsoTpTunnelAddressing | null, 
/**
 * Not written with normal addressing.
 */
address?: number | null, 
/**
 * Not written with normal addressing, or when it is `address`.
 */
peerAddress?: number | null, functional?: number | null, 
/**
 * Not written when raw.
 */
carries?: IsoTpTunnelPayload | null, node?: string | null, notes?: string | Array<string> | null, };
