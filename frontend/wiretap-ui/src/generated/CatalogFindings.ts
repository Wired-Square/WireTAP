// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { ValidationError } from "./ValidationError";

/**
 * What is wrong with a catalogue, and what is no fault but may be unfinished or unintended.
 */
export type CatalogFindings = { valid: boolean, errors: Array<ValidationError>, notes: Array<ValidationError>, };
