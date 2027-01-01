// Copyright 2026 Wired Square Pty Ltd
//
// Window-global session-roster sync. Adopts backend sessions (including
// agent/MCP-created ones) into useSessionStore as known-only entries, and holds
// the roster and profile usage, re-read on each global SessionLifecycle broadcast.

import { useEffect } from "react";
import { getProfilesUsage, listActiveSessions } from "../api/io";
import { useSessionStore } from "../stores/sessionStore";
import { useWsResync } from "./useWsResync";
import { MsgType } from "../services/wsProtocol";
import { wsTransport } from "../services/wsTransport";

const readRoster = () => {
  listActiveSessions().then(useSessionStore.getState().registerKnownSessions).catch(() => {});
};

export function useSessionRosterSync(): void {
  useWsResync(MsgType.SessionLifecycle, () => {
    readRoster();
    getProfilesUsage().then(useSessionStore.getState().registerProfileUsage).catch(() => {});
  });
  // A catalogue's new contents can outdate what a Modbus session reads.
  useEffect(() => wsTransport.onGlobalMessage(MsgType.CatalogChanged, readRoster), []);
}
