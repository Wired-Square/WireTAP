import type { ProfileUsageInfo } from "../../generated/ProfileUsageInfo";

/** The store's `profileUsage`, as Rust reports a profile the given sessions hold. */
export const heldBy = (profileId: string, ...sessionIds: string[]): Record<string, ProfileUsageInfo> => ({
  [profileId]: {
    profile_id: profileId,
    session_ids: sessionIds,
    session_count: sessionIds.length,
    config_locked: sessionIds.length >= 2,
  },
});
