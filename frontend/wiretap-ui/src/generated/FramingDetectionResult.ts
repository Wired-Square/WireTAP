// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { FramingCandidate } from "./FramingCandidate";

export type FramingDetectionResult = { byteCount: number, candidates: Array<FramingCandidate>, bestCandidate: FramingCandidate | null, notes: Array<string>, 
/**
 * Function codes the Modbus arm could not frame, commonest first.
 * Declaring these as vendor codes is what makes such a line readable.
 */
unframedFunctions: Array<number>, 
/**
 * Address-0 messages it could not frame because broadcast was not allowed.
 */
unframedBroadcasts: number, 
/**
 * Declared function codes their own length rules keep rejecting.
 */
rejectedFunctions: Array<number>, };
