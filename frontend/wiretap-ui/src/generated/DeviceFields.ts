// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { DeviceProtocol } from "./DeviceProtocol";

/**
 * `[device]`'s own keys, for [`super::EditOp::SetDevice`].
 */
export type DeviceFields = { kind?: string | null, make?: string | null, 
/**
 * Left out, the key is removed, unless what it holds is no protocol this
 * version knows.
 */
protocol?: DeviceProtocol | null, };
