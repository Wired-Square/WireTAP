// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

/**
 * Why a catalogue's `[meta] format` is not one this version knows. What is
 * decoded from such a file may be wrong, and it is never edited or commanded from.
 */
export type UnsupportedFormat = { "kind": "tooNew", format: number, newest: number, } | { "kind": "unreadable" };
