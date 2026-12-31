// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { WriteValue } from "./WriteValue";

/**
 * One signal's write. A sound one has exactly one of `value` and `from`.
 */
export type CommandWrite = { signal?: string | null, value?: WriteValue | null, 
/**
 * As the file spells it, a [`FromName`] or not.
 */
from?: string | null, 
/**
 * What else the file has here, which stops the command, as on a
 * [`SignalRef`].
 */
unknownKeys?: Array<string>, };
