// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { FrameChecksum } from "./FrameChecksum";
import type { FrameTunnel } from "./FrameTunnel";
import type { Mux } from "./Mux";
import type { Protocol } from "./Protocol";
import type { RegisterType } from "./RegisterType";
import type { Signal } from "./Signal";
import type { UdsSide } from "./UdsSide";

/**
 * A resolved frame: one CAN message / serial frame / Modbus register read,
 * with its signals, mux, and inheritance applied.
 */
export type Frame = { 
/**
 * The authored catalogue table key (CAN: `"0x103"`; serial/modbus: the
 * frame name). The stable identifier the editor uses for tree paths and
 * comment-preserving edits — preserved verbatim, unlike the numeric
 * `frame_id`.
 */
key: string, 
/**
 * Numeric identifier: CAN arbitration ID, serial frame id, or Modbus
 * register number. [`NAME_KEYED_FRAME_ID`] for a serial frame keyed by a name.
 * A UDS frame's identifying bytes packed big-endian, which orders a list
 * but is no identity; [`NAME_KEYED_FRAME_ID`] past four bytes.
 */
frameId: number, protocol: Protocol, 
/**
 * A CAN frame's `name`, or the catalogue table key when it carries meaning
 * (e.g. a Modbus frame's `ems_control`).
 */
name?: string | null, 
/**
 * Frame length in bytes.
 */
length: number, transmitter?: string | null, interval?: number | null, bus?: number | null, isExtended?: boolean | null, isFd?: boolean | null, signals: Array<Signal>, mux?: Mux | null, 
/**
 * Set when the frame carries a tunnelled protocol instead of a bit layout.
 */
tunnel?: FrameTunnel | null, mirrorOf?: string | null, copyFrom?: string | null, 
/**
 * Modbus-specific: the file says not to poll it. It still decodes, and it is
 * no finding.
 */
disabled?: boolean, 
/**
 * Modbus-specific: register class.
 */
modbusRegisterType?: RegisterType | null, 
/**
 * Modbus-specific: register count (not bytes).
 */
modbusRegisterCount?: number | null, 
/**
 * Modbus-specific: the node whose `device_address` is
 * [`Self::modbus_device_address`].
 */
modbusNode?: string | null, 
/**
 * Modbus-specific: the node the frame's own `node` names. It doesn't set
 * the address, so a device's reference is refused where the two disagree.
 */
modbusNamedNode?: string | null, 
/**
 * Modbus-specific: the address the register is read from: the frame's
 * `node_address`, else `[meta.modbus] device_address`, else 1.
 */
modbusDeviceAddress?: number | null, 
/**
 * UDS-specific: the request bytes that identify the frame, those its
 * answer echoes; a parameter after them leaves it matching no response.
 */
udsRequest?: Array<number> | null, 
/**
 * UDS-specific: which message the layout describes.
 */
udsSide?: UdsSide | null, 
/**
 * UDS-specific: the ECU it belongs to; every ECU in the file when absent.
 */
udsNode?: string | null, 
/**
 * UDS-specific: a vendor service's response prefix, where it is not the
 * one [`Frame::uds_response_prefix`] derives.
 */
udsResponse?: Array<number> | null, 
/**
 * UDS-specific: the sessions it needs.
 */
udsSessions?: Array<number>, 
/**
 * UDS-specific: the security level it needs.
 */
udsSecurity?: number | null, 
/**
 * Serial-specific: explicit frame delimiter bytes (raw encoding).
 */
delimiter?: Array<number> | null, 
/**
 * Free-text notes, normalised from the catalogue's `notes` (a string or an
 * array of strings).
 */
notes?: Array<string>, 
/**
 * Per-frame checksum definitions (CAN/serial; absent on Modbus).
 */
checksums?: Array<FrameChecksum>, 
/**
 * Names of fields whose value was inherited (from a per-frame default,
 * a `copy`/`mirror_of` source, or auto-detection) rather than set
 * explicitly on this frame. Drives the editor's "(inherited)" labels.
 * Possible entries: `length`, `transmitter`, `interval`, `extended`,
 * `fd`, `signals` (some are [`Signal::inherited`]), `mux` (all of it, from
 * a `mirror_of` source), `deviceAddress`, `registerBase`.
 */
inheritedFields?: Array<string>, };
