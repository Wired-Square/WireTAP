// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";

let addressed = true;
let captureId = "cap_a";
const metadata = () => ({ id: captureId, kind: "frames", name: "serial", count: 2, start_time_us: 0, end_time_us: 1, persistent: true });
const invoke = vi.fn(async (cmd: string): Promise<unknown> => {
  if (cmd === "get_capture_metadata" || cmd === "get_capture_metadata_by_id") return metadata();
  if (cmd === "get_capture_frame_info")
    return [
      { protocol: "serial", frame_id: 1, max_dlc: 8, bus: 0, is_extended: false, has_dlc_mismatch: false, has_source_address: false },
      { protocol: "serial", frame_id: 2, max_dlc: 8, bus: 0, is_extended: false, has_dlc_mismatch: false, has_source_address: addressed },
    ];
  return null;
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("../hooks/useMenuSessionControl", () => ({ useMenuSessionControl: () => {} }));
vi.mock("../hooks/useAllIOProfiles", () => ({ useAllIOProfiles: () => [] }));
vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });

const withStubs = <T extends object>(known: T) => {
  const stubs = new Map<PropertyKey, unknown>();
  return new Proxy(known, {
    get: (target, key) =>
      key in target ? target[key as keyof T] : stubs.get(key) ?? stubs.set(key, vi.fn()).get(key),
  });
};
const manager = () => ({
  ioProfile: `f_${captureId}`,
  ioProfileName: "serial",
  multiBusProfiles: [],
  sourceProfileId: captureId,
  outputBusToSource: new Map(),
  effectiveSessionId: `f_${captureId}`,
  session: withStubs({
    sessionId: `f_${captureId}`,
    state: "stopped",
    capabilities: null,
    captureId,
    captureKind: "frames",
    captureCount: 2,
    captureName: null,
    captureStartTimeUs: null,
    captureEndTimeUs: null,
    capturePersistent: true,
    isReady: true,
  }),
  isStreaming: false,
  isPaused: false,
  isStopped: false,
  canReturnToLive: false,
  isRealtime: false,
  isCaptureMode: true,
  sessionReady: true,
  capabilities: { traits: { protocols: ["serial"], temporal_mode: "capture" }, available_buses: [0] },
  joinerCount: 1,
  playbackPosition: null,
  currentTimeUs: null,
  currentFrameIndex: null,
  eventOwner: null,
  watchFrameCount: 0,
  watchUniqueFrameCount: 0,
  watchByteCount: 0,
  bytesCaptureId: null,
  isWatching: false,
  isLoading: false,
  loadProfileId: null,
  loadFrameCount: 0,
  loadError: null,
  streamCompletedRef: { current: true },
});
vi.mock("../hooks/useIOSessionManager", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../hooks/useIOSessionManager")>()),
  useIOSessionManager: () => withStubs(manager()),
}));

const { default: Discovery } = await import("../apps/discovery/Discovery");
const { useDiscoveryUIStore } = await import("../stores/discoveryUIStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("Discovery's Source column", () => {
  let root: Root;
  const show = async (id: string, hasSourceAddress: boolean) => {
    captureId = id;
    addressed = hasSourceAddress;
    await act(async () => root.render(<Discovery />));
    await act(async () => {});
  };
  const shown = () => useDiscoveryUIStore.getState().showSourceColumn;
  const toggle = () => act(() => useDiscoveryUIStore.getState().toggleShowSourceColumn());

  beforeEach(() => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
  });
  afterEach(() => act(() => root.unmount()));

  it("follows what each capture declares, and the menu until the next one", async () => {
    await show("cap_a", true);
    expect(shown()).toBe(true);

    toggle();
    await show("cap_a", true);
    expect(shown()).toBe(false);

    await show("cap_b", true);
    expect(shown()).toBe(true);

    await show("cap_c", false);
    expect(shown()).toBe(false);
  });
});
