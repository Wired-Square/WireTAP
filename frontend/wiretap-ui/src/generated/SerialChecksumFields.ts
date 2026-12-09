// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";

/**
 * `[meta.serial.checksum]`, with a served [`crate::model::FrameChecksum`]'s keys.
 */
export type SerialChecksumFields = { name?: string | null, algorithm: string, startByte: number, byteLength?: number, calcStartByte?: number, calcEndByte?: number | null, endianness?: Endianness | null, polynomial?: number | null, init?: number | null, xorOut?: number | null, reflectIn?: boolean | null, reflectOut?: boolean | null, offset?: number | null, notes?: string | Array<string> | null, };
