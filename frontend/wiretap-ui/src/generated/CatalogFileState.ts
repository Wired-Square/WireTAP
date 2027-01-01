// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UnsupportedFormat } from "./UnsupportedFormat";

export type CatalogFileState = { 
/**
 * Why the contents will not load. Every session and app keeps the last good ones.
 */
error: string | null, 
/**
 * They load, but what is decoded from them may be wrong.
 */
unsupportedFormat: UnsupportedFormat | null, };
