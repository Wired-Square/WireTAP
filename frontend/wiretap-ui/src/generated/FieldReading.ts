// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { BlockOrder } from "./BlockOrder";
import type { Endianness } from "./Endianness";
import type { SignalFormat } from "./SignalFormat";

/**
 * How a field being edited is read.
 */
export type FieldReading = { byteLength: number, order: BlockOrder, 
/**
 * The field's own byte order, when it states one.
 */
byteOrder: Endianness | null, format: SignalFormat | null, };
