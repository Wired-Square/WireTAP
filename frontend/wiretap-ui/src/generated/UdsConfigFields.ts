// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";
import type { UdsDtcFormat } from "./UdsDtcFormat";

/**
 * `[meta.uds]`'s own keys, for [`super::EditOp::SetUdsConfig`].
 */
export type UdsConfigFields = { defaultByteOrder?: Endianness | null, dtcFormat?: UdsDtcFormat | null, };
