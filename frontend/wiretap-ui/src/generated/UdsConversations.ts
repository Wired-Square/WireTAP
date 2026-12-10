// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsTraffic } from "./UdsTraffic";

/**
 * A capture's UDS conversations, and the file of the catalogue they were read
 * with, when it has one.
 */
export type UdsConversations = { traffic: UdsTraffic, catalog: string | null, };
