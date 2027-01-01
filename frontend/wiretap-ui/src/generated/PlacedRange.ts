// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { RangeKind } from "./RangeKind";

export type PlacedRange = { cells: Array<number>, name?: string | null, startBit: number, bitLength: number, kind: RangeKind, 
/**
 * The item the path addresses.
 */
edited?: boolean, };
