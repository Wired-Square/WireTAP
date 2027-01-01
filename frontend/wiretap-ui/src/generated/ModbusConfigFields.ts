// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";

/**
 * `[meta.modbus]`, for [`super::EditOp::SetModbusConfig`]. Function codes are kept.
 */
export type ModbusConfigFields = { deviceAddress?: number | null, registerBase?: number | null, defaultInterval?: number | null, defaultByteOrder?: Endianness | null, defaultWordOrder?: Endianness | null, 
/**
 * Kept as it is when not sent, and removed by null.
 */
port?: number | null, };
