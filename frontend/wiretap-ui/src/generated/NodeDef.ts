// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Device } from "./Device";
import type { UdsTables } from "./UdsTables";

/**
 * A network node/peer declared under `[node.<name>]`.
 */
export type NodeDef = { name: string, 
/**
 * Modbus-specific: the device (slave) address this node owns
 * (`[node.<name>].device_address`). `None` for CAN/serial nodes.
 */
deviceAddress?: number | null, 
/**
 * The `device_address` the file gives that is no address, for a message.
 * Such a node is at no address, not at the file's.
 */
unreadableAddress?: string | null, notes?: Array<string>, 
/**
 * `[node.<name>.uds]`: this ECU's own entries, which win over `[meta.uds]`'s.
 */
uds?: UdsTables | null, 
/**
 * `[node.<name>.device]`: the product this node is, and how to drive it.
 * A node without one is only a peer.
 */
device?: Device | null, };
