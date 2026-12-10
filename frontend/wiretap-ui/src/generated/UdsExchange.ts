// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsCatalogued } from "./UdsCatalogued";
import type { UdsSafety } from "./UdsSafety";
import type { UdsTransaction } from "./UdsTransaction";

/**
 * One request, what it asks for, and how it ended.
 */
export type UdsExchange = { name: string, safety: UdsSafety, 
/**
 * The final answer's negative response code and its name, when it refused.
 */
negative: string | null, transaction: UdsTransaction, 
/**
 * Only when read with a catalogue.
 */
catalogued?: UdsCatalogued, };
