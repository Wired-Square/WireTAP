// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { RegisterType } from "./RegisterType";
import type { UdsHexBytes } from "./UdsHexBytes";
import type { UdsSide } from "./UdsSide";

/**
 * A frame's own keys, for [`super::EditOp::SetFrame`]. Its signals, mux and
 * checksums are other ops'. Keys of another protocol than the op's are ignored.
 * A value the frame would inherit anyway, from its `copy` or `mirror_of` source
 * or a protocol default, is not written.
 */
export type FrameFields = { 
/**
 * Bytes, but registers (or coils) for Modbus, which must cover at least one.
 */
length?: number | null, transmitter?: string | null, intervalMs?: number | null, notes?: string | Array<string> | null, extended?: boolean | null, fd?: boolean | null, bus?: number | null, copy?: string | null, mirrorOf?: string | null, delimiter?: Array<number>, 
/**
 * Not written when the key already names the register.
 */
registerNumber?: number | null, nodeAddress?: number | null, 
/**
 * Not written when `holding`.
 */
registerType?: RegisterType | null, 
/**
 * UDS, as are the six below. Not written when it is the key.
 */
name?: string | null, node?: string | null, 
/**
 * Required: the bytes the answer echoes. Written as upper-case hex pairs
 * separated by spaces, as is `response`.
 */
request?: UdsHexBytes | null, 
/**
 * Not written when `response`.
 */
side?: UdsSide | null, response?: UdsHexBytes | null, session?: Array<number>, security?: number | null, };
