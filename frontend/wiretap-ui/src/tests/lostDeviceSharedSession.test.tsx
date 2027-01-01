// @vitest-environment jsdom
// The Rust half is `a_session_whose_device_went_away_keeps_its_apps_and_can_return_to_live` in sessions/live.rs.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";
import { SESSION_MODES, SESSION_STATES, SESSION_TRANSITIONS, STREAM_END_REASONS, StreamEndedFlags } from "../generated/wireConstants";

const SESSION = "m_plc";
const CAPTURE = "cap_1";
const START_US = 1_700_000_000_000_000;

const lifecycleListeners = new Set<(event: { payload: unknown }) => void>();
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => {
    if (name === "session-lifecycle") lifecycleListeners.add(handler);
    return () => void lifecycleListeners.delete(handler);
  }),
  emit: vi.fn(async () => {}),
}));

const capabilities = (temporal_mode: string) => ({
  traits: { temporal_mode, protocols: ["modbus"] },
  available_buses: [0],
});
const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
  switch (cmd) {
    case "open_session":
      return {
        session_id: args?.session_id, created: false, start_error: null, startup_error: null, bus_mappings: null,
        capabilities: capabilities("realtime"), state: { type: "Running" }, capture_id: CAPTURE, capture_kind: "frames",
        subscriber_count: 2, origin_profile_ids: ["plc"], source_type: "realtime", source_kind: "device", mode: "live",
      };
    case "transition_to_capture_source": {
      const payload = { session_id: SESSION, event_type: "destroyed", subscriber_id: null, reset: false };
      lifecycleListeners.forEach((handler) => handler({ payload }));
      return capabilities("capture");
    }
    case "session_stop_to_capture":
      pushSwitchedToCapture();
      return null;
    case "get_capture_metadata":
      return { id: CAPTURE, name: CAPTURE, kind: "frames", count: 1, start_time_us: START_US, end_time_us: START_US, buses: [0] };
    case "get_orphaned_capture_ids":
      return [CAPTURE];
    case "capture_events_list":
      return [];
    case "get_profile_bus_mappings":
    case "get_supported_protocols":
      return {};
    case "list_profile_traits":
      return { profiles: {}, kinds: {} };
    default:
      return null;
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("../utils/subscriberId", () => ({ subscriberIdFor: (appName: string) => `main_${appName}` }));
vi.mock("../hooks/useMenuSessionControl", () => ({ useMenuSessionControl: () => {} }));
const profiles = [{ id: "plc", name: "PLC", kind: "modbus_tcp", connection: {} }] as never[];
vi.mock("../hooks/useAllIOProfiles", () => ({ useAllIOProfiles: () => profiles }));
vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });

const { default: Decoder } = await import("../apps/decoder/Decoder");
const { useDecoderStore } = await import("../stores/decoderStore");
const { useSessionStore } = await import("../stores/sessionStore");
const { useIOSessionManager } = await import("../hooks/useIOSessionManager");
const { wsTransport } = await import("../services/wsTransport");
const { MsgType, HEADER_SIZE } = await import("../services/wsProtocol");
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const handlers = new Map<number, Set<(payload: DataView, raw: ArrayBuffer) => void>>();
const prefixed = (text: string) => {
  const bytes = new TextEncoder().encode(text);
  return [bytes.length, 0, ...bytes];
};
const push = (msgType: number, body: number[]) => {
  const raw = new Uint8Array([...new Array<number>(HEADER_SIZE).fill(0), ...body]).buffer;
  handlers.get(msgType)?.forEach((h) => h(new DataView(raw, HEADER_SIZE), raw));
};
const pushStreamComplete = () =>
  push(MsgType.StreamEnded, [
    STREAM_END_REASONS.indexOf("complete"), StreamEndedFlags.CAPTURE_AVAILABLE | StreamEndedFlags.HAS_CAPTURE_ID,
    1, 0, 0, 0, ...prefixed(CAPTURE),
  ]);
const pushSwitchedToCapture = () =>
  push(MsgType.SessionLifecycle, [
    SESSION_STATES.indexOf("stopped"), SESSION_TRANSITIONS.indexOf("switched_to_capture"), SESSION_MODES.indexOf("replaying"),
    ...prefixed(JSON.stringify(capabilities("capture"))), ...prefixed(CAPTURE), 1, 0, 0, 0,
  ]);

vi.spyOn(wsTransport, "isConnected", "get").mockReturnValue(true);
vi.spyOn(wsTransport, "command").mockImplementation((async () => []) as typeof wsTransport.command);
vi.spyOn(wsTransport, "subscribe").mockResolvedValue(1);
vi.spyOn(wsTransport, "unsubscribe").mockImplementation(() => {});
vi.spyOn(wsTransport, "onSessionMessage").mockImplementation((_id, msgType, handler) => {
  if (!handlers.has(msgType)) handlers.set(msgType, new Set());
  handlers.get(msgType)!.add(handler);
  return () => void handlers.get(msgType)!.delete(handler);
});

let dashboard: ReturnType<typeof useIOSessionManager>;
function Dashboard() {
  dashboard = useIOSessionManager({ appName: "dashboard", ioProfiles: profiles });
  return null;
}

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)));

describe("a shared session whose device goes away", () => {
  let root: Root;
  beforeEach(async () => {
    invoke.mockClear();
    handlers.clear();
    lifecycleListeners.clear();
    useSessionStore.setState({ sessions: {}, _eventListeners: {} });
    useDecoderStore.getState().setIoProfile(SESSION);
    useDecoderStore.getState().setPlaybackSpeed(2);
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<><Decoder /><Dashboard /></>));
    await act(async () => dashboard.joinSession(SESSION, ["plc"]));
    await settle();
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    document.body.replaceChildren();
  });

  it("moves every app to its capture, from where it can return to live", async () => {
    await act(async () => pushStreamComplete());
    await settle();

    expect(useDecoderStore.getState().ioProfile).toBe(SESSION);
    expect(dashboard.effectiveSessionId).toBe(SESSION);
    expect(dashboard.canReturnToLive).toBe(true);
    expect(useSessionStore.getState().sessions[SESSION]).toMatchObject({
      originProfileIds: ["plc"], mode: "replaying", ioState: "stopped", capture: { id: CAPTURE, available: true },
    });
  });

  it("keeps the Decoder's playback speed on the capture", async () => {
    await act(async () => pushStreamComplete());
    await settle();

    expect(invoke).toHaveBeenCalledWith("session_stop_to_capture", { session_id: SESSION, speed: 2 });
  });
});
