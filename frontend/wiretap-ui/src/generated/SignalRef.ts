// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

/**
 * A signal by name, in a frame of the device's protocol by key;
 * [`Catalogue::resolve`](crate::model::Catalogue::resolve) finds it. Either
 * half may be missing while a file is being written.
 */
export type SignalRef = { frame?: string | null, signal?: string | null, 
/**
 * What else the file has here. Any of it may change what is meant, so a
 * reference with some doesn't resolve. An edit op ignores this and keeps
 * the keys.
 */
unknownKeys?: Array<string>, };
