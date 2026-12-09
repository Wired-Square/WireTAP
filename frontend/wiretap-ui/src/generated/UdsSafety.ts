// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

/**
 * What sending a request may do to the ECU, least to most; see the crate
 * docs for the table.
 */
export type UdsSafety = "readOnly" | "stateChanging" | "destructive";
