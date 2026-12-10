// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";
import type { UdsDtcFormat } from "./UdsDtcFormat";
import type { UdsTables } from "./UdsTables";

/**
 * `[meta.uds]`: the tables for every ECU in the file, and its defaults.
 */
export type UdsConfig = { tables?: UdsTables, defaultByteOrder?: Endianness | null, dtcFormat?: UdsDtcFormat | null, };
