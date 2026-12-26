import { describe, it, expect, vi, beforeEach } from "vitest";
import type { ActiveSessionInfo } from "../api/io";
import type { SessionMode } from "../generated/SessionMode";
import { heldBy } from "./fixtures/profileUsage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

const { useSessionStore } = await import("../stores/sessionStore");

const row = (session_id: string, held: string[], origin = held, mode: SessionMode = "live") =>
  ({
    session_id,
    state: { type: "Stopped" },
    source_profile_ids: held,
    origin_profile_ids: origin,
    paused_source_profile_ids: [],
    bus_statuses: [],
    capture_id: null,
    mode,
  }) as unknown as ActiveSessionInfo;

const store = () => useSessionStore.getState();
const sessionsOf = (profileId: string) => store().getSessionsForProfile(profileId).map((s) => s.id).sort();

describe("a device's sessions are the ones Rust counts as holding it", () => {
  beforeEach(() => {
    store().registerKnownSessions([row("f_one", ["io_a"]), row("f_multi", ["io_a", "io_b"]), row("f_trimmed", ["io_gone", "io_b"])]);
    store().registerKnownSessions([row("f_one", ["io_a"]), row("f_multi", ["io_a", "io_b"]), row("f_trimmed", ["io_b"])]);
    store().registerProfileUsage(Object.values({ ...heldBy("io_a", "f_multi", "f_one"), ...heldBy("io_b", "f_multi", "f_trimmed") }));
  });

  it.each([
    ["a device two sessions hold", "io_a"],
    ["a device held as a later source", "io_b"],
    ["a device its session has since removed", "io_gone"],
    ["a device nothing holds", "io_idle"],
  ])("%s", (_case, profileId) => {
    expect(sessionsOf(profileId)).toEqual(store().profileUsage[profileId]?.session_ids ?? []);
    expect(store().isProfileInUse(profileId)).toBe(profileId in store().profileUsage);
  });

  it("keeps a stopped device's session while it replays its capture, though the device is free", () => {
    store().registerKnownSessions([row("f_one", ["cap_1"], ["io_a"], "replaying")]);
    store().registerProfileUsage(Object.values(heldBy("cap_1", "f_one")));
    expect(sessionsOf("io_a")).toEqual(["f_one"]);
  });
});
