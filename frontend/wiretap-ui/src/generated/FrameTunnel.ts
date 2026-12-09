// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { IsoTpTunnelAddressing } from "./IsoTpTunnelAddressing";
import type { IsoTpTunnelPayload } from "./IsoTpTunnelPayload";
import type { TunnelProtocol } from "./TunnelProtocol";

/**
 * A frame that carries a tunnelled protocol rather than a fixed bit layout
 * (`[frame.can.<key>.tunnel]`).
 *
 * A Modbus RTU tunnel's payloads concatenate into one byte stream on this id,
 * both directions together, which [`wslib_modbus::ModbusRtuStream`] frames.
 * An ISO-TP tunnel pairs this id with its `peer`, which
 * [`Catalogue::isotp_tap`] reassembles. Either needs state across frames,
 * which [`crate::decode`] deliberately does not have.
 */
export type FrameTunnel = { protocol: TunnelProtocol, 
/**
 * The Modbus slave address to sync on. Absent means "any valid address"
 * (`1..=247`), which resyncs more slowly after a dropped frame.
 */
deviceAddress?: number | null, 
/**
 * Unmodelled function codes this line is known to carry, beyond the
 * catalogue's [`ModbusConfig::function_codes`]. Empty means none; unioned
 * with any the caller adds.
 */
vendorFunctions?: Array<number>, 
/**
 * Whether this line's master broadcasts to address 0.
 */
allowBroadcast?: boolean, 
/**
 * ISO-TP: the id that answers, with responses and the flow control for requests.
 */
peer?: number | null, 
/**
 * ISO-TP: normal when absent.
 */
addressing?: IsoTpTunnelAddressing | null, 
/**
 * ISO-TP: the address byte the requests carry, for extended or mixed addressing.
 */
address?: number | null, 
/**
 * ISO-TP: the address byte the peer's frames carry; `address` when absent.
 */
peerAddress?: number | null, 
/**
 * ISO-TP: a functional request id this ECU also answers.
 */
functional?: number | null, 
/**
 * ISO-TP: raw when absent.
 */
carries?: IsoTpTunnelPayload | null, 
/**
 * ISO-TP: the `[node.<name>]` whose UDS data decodes these messages.
 */
node?: string | null, 
/**
 * Free-text notes on the tunnel declaration.
 */
notes?: Array<string>, };
