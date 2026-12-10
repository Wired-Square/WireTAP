// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { DecodedUdsRecord } from "./DecodedUdsRecord";
import type { UdsDeclaredSafety } from "./UdsDeclaredSafety";
import type { UdsNamedDtc } from "./UdsNamedDtc";

/**
 * What a catalogue names and decodes in one request and its answer.
 */
export type UdsCatalogued = { 
/**
 * The `[frame.uds.<key>]` that names the request.
 */
frame: string | null, frameName: string | null, 
/**
 * A vendor service's name.
 */
service: string | null, 
/**
 * What the catalogue declares for a vendor service: shown, never what a
 * send or a scan acts on, which is the exchange's own `safety`.
 */
declaredSafety: UdsDeclaredSafety | null, session: string | null, securityLevel: string | null, 
/**
 * The catalogue's name for a refusal's code.
 */
refusal: string | null, 
/**
 * The DTCs in the answer that the catalogue names.
 */
dtcs: Array<UdsNamedDtc>, 
/**
 * What the request and its answer decoded to, request first.
 */
records: Array<DecodedUdsRecord>, };
