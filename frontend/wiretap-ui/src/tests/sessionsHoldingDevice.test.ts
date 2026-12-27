import { describe, it, expect, vi, beforeEach } from "vitest";
import { heldBy } from "./fixtures/profileUsage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

const { useSessionStore } = await import("../stores/sessionStore");
type Session = import("../stores/sessionStore").Session;

function openMultiBus(mode: Session["mode"]) {
  useSessionStore.setState({
    sessions: {
      f_multi: {
        id: "f_multi",
        profileId: "io_first",
        originProfileIds: ["io_first", "io_second"],
        mode,
        lifecycleState: "connected",
        ioState: "stopped",
      } as unknown as Session,
    },
    profileUsage: mode === "live" ? { ...heldBy("io_first", "f_multi"), ...heldBy("io_second", "f_multi") } : {},
  });
}

describe("a multi-bus session holds every device it was opened from", () => {
  beforeEach(() => openMultiBus("live"));

  it.each(["io_first", "io_second"])("lists it among the sessions of %s", (id) => {
    expect(useSessionStore.getState().getSessionsForProfile(id).map((s) => s.id)).toEqual(["f_multi"]);
  });

  it.each(["io_first", "io_second"])("reports its state for %s", (id) => {
    const { isProfileInUse, getProfileIoState } = useSessionStore.getState();
    expect([isProfileInUse(id), getProfileIoState(id)]).toEqual([true, "stopped"]);
  });

  it("leaves out a device it does not hold", () => {
    expect(useSessionStore.getState().getSessionsForProfile("io_other")).toEqual([]);
  });

  it("lets go of a later source once it is replaying its capture", () => {
    openMultiBus("replaying");
    expect(useSessionStore.getState().getSessionsForProfile("io_second")).toEqual([]);
  });
});
