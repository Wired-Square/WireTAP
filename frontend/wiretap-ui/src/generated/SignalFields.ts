// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Confidence } from "./Confidence";
import type { DisplayHint } from "./DisplayHint";
import type { Endianness } from "./Endianness";

/**
 * One signal, for [`super::EditOp::UpsertSignal`].
 */
export type SignalFields = { name?: string, startBit?: number, bitLength?: number, 
/**
 * Not written when 1.
 */
factor?: number | null, 
/**
 * Not written when 0.
 */
offset?: number | null, unit?: string | null, 
/**
 * Not written when false.
 */
signed?: boolean | null, byteOrder?: Endianness | "" | null, 
/**
 * [`Signal::word_order`](crate::model::Signal::word_order), in every
 * protocol. A signal over 16 bits that loses its own decodes to another
 * value.
 */
wordOrder?: Endianness | "" | null, min?: number | null, max?: number | null, 
/**
 * Whether a command may write it. Not written when false, which means the
 * same as absent.
 */
writable?: boolean | null, format?: string | null, confidence?: Confidence | "" | null, enum?: { [key in string]: string }, notes?: string | Array<string> | null, display?: DisplayHint | null, };
