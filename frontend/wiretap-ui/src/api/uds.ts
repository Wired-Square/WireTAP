// ui/src/api/uds.ts
//
// UDS conversations read out of a capture's CAN frames, in Rust.

import { invoke } from "@tauri-apps/api/core";
import type { UdsTraffic } from "../generated/UdsTraffic";

export type { UdsBusConversation } from "../generated/UdsBusConversation";
export type { UdsEndpoint } from "../generated/UdsEndpoint";
export type { UdsExchange } from "../generated/UdsExchange";
export type { UdsOutcome } from "../generated/UdsOutcome";
export type { UdsSafety } from "../generated/UdsSafety";
export type { UdsUnsettledId } from "../generated/UdsUnsettledId";
export type { UdsTraffic };

/** The newest `newest` frames of the capture, or all of them. */
export async function udsConversations(captureId: string, newest?: number): Promise<UdsTraffic> {
  return invoke<UdsTraffic>("uds_conversations_cmd", { capture_id: captureId, newest });
}
