// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";
import type { HeaderFieldFields } from "./HeaderFieldFields";
import type { Mask } from "./Mask";
import type { SerialChecksumFields } from "./SerialChecksumFields";

/**
 * `[meta.serial]`, for [`super::EditOp::SetSerialConfig`].
 */
export type SerialConfigFields = { 
/**
 * A [`crate::FramingMode`] in either spelling is written as `Display` spells it.
 */
encoding?: string | null, byteOrder?: Endianness | null, frameIdMask?: Mask | null, 
/**
 * Not written when 0.
 */
headerLength?: number | null, 
/**
 * Not written when 0.
 */
minFrameLength?: number | null, checksum?: SerialChecksumFields | null, 
/**
 * A blank name, or a field with no mask or position, drops the field.
 */
fields?: { [key in string]: HeaderFieldFields }, };
