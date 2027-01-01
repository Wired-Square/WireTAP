// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Confidence } from "./Confidence";
import type { DisplayHint } from "./DisplayHint";
import type { Endianness } from "./Endianness";
import type { LimitKey } from "./LimitKey";
import type { SignalFormat } from "./SignalFormat";

/**
 * A single decoded field, resolved from the catalogue. Fields are optional
 * because mux-case and inherited signals may carry only overrides; a fully
 * resolved signal for decode has `name`/`start_bit`/`bit_length` set.
 */
export type Signal = { name?: string | null, startBit?: number | null, bitLength?: number | null, signed?: boolean | null, 
/**
 * Byte order (the catalogue's legacy key is `endianness`; the newer key is
 * `byte_order`). Stored here as the resolved byte order.
 */
endianness?: Endianness | null, 
/**
 * The order of the 16-bit words of a signal over 16 bits. `little` reverses
 * the words before `byte_order` is applied to the whole, so with a little
 * `byte_order` the high word comes first. `0x12345678` is sent as:
 *
 * | `byte_order` | `word_order` | Bytes |
 * |---|---|---|
 * | `big` | `big` | `12 34 56 78` |
 * | `little` | `big` | `78 56 34 12` |
 * | `little` | `little` | `34 12 78 56` |
 * | `big` | `little` | `56 78 12 34` |
 *
 * Left out, it is `[meta.modbus]`'s `default_word_order` on Modbus, and
 * `big` elsewhere.
 */
wordOrder?: Endianness | null, factor?: number | null, offset?: number | null, unit?: string | null, 
/**
 * Decimal places the numeric display is fixed to; every digit when unset.
 */
precision?: number | null, min?: number | null, max?: number | null, format?: SignalFormat | null, 
/**
 * Value↔label map (`enum` table in the catalogue). Keys are the numeric
 * register/field value.
 */
enum?: { [key in string]: string } | null, confidence?: Confidence | null, display?: DisplayHint | null, 
/**
 * Free-text notes on the signal (`notes` — a string or array in TOML).
 */
notes?: Array<string>, 
/**
 * True when this signal was inherited from a mirror/copy source rather
 * than defined directly on the frame.
 */
inherited?: boolean, 
/**
 * Modbus-specific: the signal's own register number, synthesised from the
 * frame's base register plus the signal's bit offset (word registers add
 * `start_bit / 16`; coils/discretes add `start_bit`). `None` for non-Modbus.
 */
modbusRegister?: number | null, 
/**
 * Modbus-specific: how many registers (or coils) this signal spans.
 */
modbusRegisterCount?: number | null, 
/**
 * The author's claim that a command may write it, used for Modbus alone.
 * Absent is "not said", and refuses a write as `false` does.
 */
writable?: boolean | null, 
/**
 * The `min` or `max` the file gives that is no number, so is not served;
 * `min` where both are.
 */
unreadableLimit?: LimitKey | null, };
