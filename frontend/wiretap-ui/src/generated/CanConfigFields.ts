// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";
import type { HeaderFieldFields } from "./HeaderFieldFields";
import type { Mask } from "./Mask";

/**
 * `[meta.can]`, for [`super::EditOp::SetCanConfig`].
 */
export type CanConfigFields = { 
/**
 * Not written when it is decode's default and the file states none.
 */
defaultByteOrder?: Endianness | null, defaultInterval?: number | null, defaultExtended?: boolean | null, defaultFd?: boolean | null, frameIdMask?: Mask | null, 
/**
 * A blank name, or a field with no mask or position, drops the field.
 */
fields?: { [key in string]: HeaderFieldFields }, 
/**
 * Kept as it is when not sent, and removed by null, as is `data_bitrate`.
 */
bitrate?: number | null, dataBitrate?: number | null, };
