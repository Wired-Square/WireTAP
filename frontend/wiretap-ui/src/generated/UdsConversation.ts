// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsEndpoint } from "./UdsEndpoint";

/**
 * A tester and the ECU it talks to, with the evidence for both.
 */
export type UdsConversation = { 
/**
 * 29-bit ids, or 11-bit.
 */
extended: boolean, tester: UdsEndpoint, ecu: UdsEndpoint, 
/**
 * The tester's typed requests the ECU gave a final answer.
 */
exchanges: number, 
/**
 * Of those, the ones answered with a negative response.
 */
negative: number, 
/**
 * responsePending answers before those final answers.
 */
pending: number, 
/**
 * Multi-frame requests the ECU answered with flow control, as
 * `wslib_isotp::detect` paired them.
 */
flowControlledRequests: number, 
/**
 * Multi-frame responses the tester answered with flow control.
 */
flowControlledResponses: number, };
