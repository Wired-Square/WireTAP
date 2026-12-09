// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsDeclaredSafety } from "./UdsDeclaredSafety";

/**
 * One entry of a `uds` table, for [`super::EditOp::SetUdsEntry`].
 */
export type UdsEntryFields = { name?: string | null, 
/**
 * A `service` entry's alone.
 */
safety?: UdsDeclaredSafety | null, notes?: string | Array<string> | null, };
