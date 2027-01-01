// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { BlockOrder } from "./BlockOrder";
import type { PlacedRange } from "./PlacedRange";

export type BitLayout = { byteLength: number, 
/**
 * The frame's order, with the edited signal's own word order.
 */
order: BlockOrder, ranges: Array<PlacedRange>, };
