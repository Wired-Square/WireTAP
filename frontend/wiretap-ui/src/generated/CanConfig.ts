// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";
import type { HeaderField } from "./HeaderField";

/**
 * `[meta.can]`: defaults, and the bus the file expects.
 */
export type CanConfig = { 
/**
 * In bits a second, to check a connection against. Never set a bus from
 * it, as the wrong rate can stop every device there.
 */
bitrate?: number | null, 
/**
 * As `bitrate`, of a CAN FD frame's data.
 */
dataBitrate?: number | null, defaultByteOrder?: Endianness | null, defaultInterval?: number | null, defaultExtended?: boolean | null, defaultFd?: boolean | null, frameIdMask?: number | null, fields?: { [key in string]: HeaderField }, };
