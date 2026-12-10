// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsChannel } from "./UdsChannel";
import type { UdsConversation } from "./UdsConversation";
import type { UdsTranscript } from "./UdsTranscript";

/**
 * A tester and its ECU on one bus, and what they said.
 */
export type UdsBusConversation = { bus: number, 
/**
 * For a pair only the catalogue named, the evidence is counted from its
 * transcript, and flow control is not counted.
 */
parties: UdsConversation, transcript: UdsTranscript, 
/**
 * The catalogue's tunnel the pair talks on, when it declares one.
 */
channel?: UdsChannel, };
