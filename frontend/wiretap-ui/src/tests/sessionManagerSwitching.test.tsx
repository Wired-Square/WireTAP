// @vitest-environment jsdom

import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { IOProfile } from "../hooks/useSettings";
import type { SessionPurpose } from "../generated/SessionPurpose";

const openedSessions: Array<string | undefined> = [];
let destroyed: (orphanedCaptureIds: string[], reset: boolean) => void = () => {};
let minted = 0;
const mintedFor = (purpose: SessionPurpose) =>
  `${purpose.purpose === "sources" ? purpose.profile_ids.join("+") : purpose.purpose}#${++minted}`;

vi.mock("../hooks/useIOSession", () => ({
  useIOSession: (opts: { sessionId?: string; onDestroyed: typeof destroyed }) => {
    openedSessions.push(opts.sessionId);
    destroyed = opts.onDestroyed;
    return {
      sessionId: opts.sessionId,
      subscriberId: "discovery_1",
      state: "stopped",
      capabilities: null,
      isReady: true,
      joinerCount: 1,
      playbackPosition: null,
      currentTimeUs: null,
      captureId: null,
      captureStartTimeUs: null,
      reinitialize: vi.fn(async () => {}),
      leave: vi.fn(async () => {}),
      rejoin: vi.fn(async (sessionId: string | null, sourceId?: string) => sessionId ?? `opened:${sourceId}`),
    };
  },
}));
vi.mock("../stores/sessionStore", async () => {
  const { create } = await import("@wired-square/store/react");
  return {
    createAndStartMultiSourceSession: vi.fn(async (o: { sessionId: string | null; profileIds: string[] }) => ({
      sessionId: o.sessionId ?? `opened:${o.profileIds.join("+")}`,
      busMappings: new Map(),
    })),
    useSessionStore: create(() => ({
      pendingJoins: {},
      sessions: {},
      roster: [],
      showAppError: vi.fn(),
      clearPendingJoin: () => {},
      setSessionCatalogPath: () => {},
    })),
  };
});
vi.mock("../stores/profileBusStore", () => ({
  useProfileBusStore: { getState: () => ({ ensureLoaded: async () => {} }) },
  isMultiSourceCapable: () => true,
  isRealtimeProfile: () => true,
}));
vi.mock("../api/io", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api/io")>()),
  generateSessionId: vi.fn(async (purpose: SessionPurpose) => mintedFor(purpose)),
  setSessionSubscriberActive: vi.fn(async () => {}),
  resumeSessionToLive: vi.fn(async () => { throw "Device is in use"; }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));

const { useIOSessionManager } = await import("../hooks/useIOSessionManager");
const { createAndStartMultiSourceSession, useSessionStore } = await import("../stores/sessionStore");
type Manager = ReturnType<typeof useIOSessionManager>;

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const virtualDevice = {
  id: "walk-v",
  name: "walk-v",
  kind: "virtual",
  connection: { traffic_type: "can" },
} as unknown as IOProfile;
const profiles = [virtualDevice];

let root: Root;
const manager = {} as { current: Manager };
let defaultSourceId: string | undefined;

function Harness() {
  manager.current = useIOSessionManager({ appName: "discovery", ioProfiles: profiles, defaultSourceId });
  return null;
}

async function run(step: (m: Manager) => Promise<void>) {
  await act(async () => step(manager.current));
  return manager.current.effectiveSessionId;
}

/** A stopped Virtual Device session: the multi-source path, then Change source. */
async function fromVirtualDevice() {
  expect(await run((m) => m.watchSource([virtualDevice.id], {}))).toBe("opened:walk-v");
}

beforeEach(() => {
  openedSessions.length = 0;
  defaultSourceId = undefined;
  root = createRoot(document.createElement("div"));
  act(() => root.render(<Harness />));
});

afterEach(() => {
  act(() => root.unmount());
});

describe("useIOSessionManager source switching", () => {
  it("follows each capture picked after a multi-source session", async () => {
    await fromVirtualDevice();

    const first = await run((m) => m.watchSource(["cap_a"], {}));
    expect(first).toMatch(/^cap_a#/);
    expect(first).toBe(manager.current.ioProfile);

    const second = await run((m) => m.watchSource(["cap_b"], {}));
    expect(second).toMatch(/^cap_b#/);
    expect(second).not.toBe(first);
    expect(openedSessions[openedSessions.length - 1]).toBe(second);
  });

  it("follows a load started after a multi-source session", async () => {
    await fromVirtualDevice();
    expect(await run((m) => m.loadSource(["cap_a"], {}))).toMatch(/^ingest#/);
  });

  it("follows a connect-only session started after a multi-source session", async () => {
    await fromVirtualDevice();
    expect(await run((m) => m.connectOnly("cap_a"))).toMatch(/^cap_a#/);
  });

  it("opens a picked source under the session Rust names for it, never under the source's own id", async () => {
    expect(await run((m) => m.selectProfile(virtualDevice.id))).toBe("opened:walk-v");
  });

  it("opens the default source the same way", async () => {
    act(() => root.unmount());
    defaultSourceId = virtualDevice.id;
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Harness />));
    expect(manager.current.effectiveSessionId).toBe("opened:walk-v");
  });

  it("connects one device under the session Rust answers, so an open one is joined", async () => {
    await fromVirtualDevice();
    expect(createAndStartMultiSourceSession).toHaveBeenLastCalledWith(expect.objectContaining({ sessionId: null }));
  });

  it("opens the snapshot a Leave hands back as a source, never under the capture's own id", async () => {
    await fromVirtualDevice();
    expect(await run(async () => destroyed(["cap_snapshot"], false))).toBe("opened:cap_snapshot");
  });

  it("returns to no source when the picker is skipped after a multi-source session", async () => {
    await fromVirtualDevice();
    expect(await run((m) => m.skipReader())).toBeUndefined();
  });

  it("shows why a stopped session could not go back to its device", async () => {
    await fromVirtualDevice();
    act(() => useSessionStore.setState({ sessions: { "opened:walk-v": { mode: "replaying", originProfileIds: ["walk-v"] } } } as never));
    await run((m) => m.resumeWithNewCapture());
    expect(useSessionStore.getState().showAppError).toHaveBeenCalledWith(expect.any(String), expect.any(String), "Device is in use");
    act(() => useSessionStore.setState({ sessions: {} } as never));
  });
});
