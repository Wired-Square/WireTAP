// Copyright 2026 Wired Square Pty Ltd

import { useSessionStore } from "../stores/sessionStore";

/** The devices a session was opened from: the picked ones until it reports its own. */
export function useSessionDeviceIds(sessionId: string | null, picked: string[] = []): string[] {
  const reported = useSessionStore((s) => (sessionId ? s.sessions[sessionId]?.originProfileIds : undefined));
  return reported?.length ? reported : picked;
}
