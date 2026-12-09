// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsConversation } from "./UdsConversation";
import type { UdsTranscript } from "./UdsTranscript";

/**
 * A tester and its ECU on one bus, and what they said.
 */
export type UdsBusConversation = { bus: number, parties: UdsConversation, transcript: UdsTranscript, };
