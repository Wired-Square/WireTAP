// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Endianness } from "./Endianness";

/**
 * The order a block's bits are in, before a signal's own byte order.
 */
export type BlockOrder = { "bank": "registers", endianness: Endianness, wordOrder: Endianness | null, } | { "bank": "coils" };
