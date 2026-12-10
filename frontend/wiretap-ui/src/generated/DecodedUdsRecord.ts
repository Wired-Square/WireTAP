// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { DecodedSignalValue } from "./DecodedSignalValue";
import type { UdsSide } from "./UdsSide";

/**
 * One message decoded through a `[frame.uds.<key>]`.
 */
export type DecodedUdsRecord = { 
/**
 * The `[frame.uds.<key>]` it decoded through.
 */
frame: string, name: string | null, 
/**
 * Which message of the exchange carried it.
 */
side: UdsSide, signals: Array<DecodedSignalValue>, };
