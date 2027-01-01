// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { Protocol } from "./Protocol";
import type { UnsupportedFormat } from "./UnsupportedFormat";

/**
 * `[meta]` — catalogue identity.
 */
export type Meta = { name: string, 
/**
 * The file's own version, unrelated to its format.
 */
version: number, defaultFrame?: Protocol | null, 
/**
 * Why the file's `format` is not one this version knows. What is decoded
 * may then be wrong, so mark it or refuse it.
 */
unsupportedFormat?: UnsupportedFormat | null, };
