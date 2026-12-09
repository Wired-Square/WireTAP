// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsOutcome } from "./UdsOutcome";

/**
 * A request and how it ended. Times are the capture's, in microseconds.
 */
export type UdsTransaction = { request: Array<number>, requestedAtUs: number, 
/**
 * responsePending answers before the end.
 */
pendingResponses: number, outcome: UdsOutcome, };
