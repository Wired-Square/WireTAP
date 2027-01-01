// @vitest-environment jsdom
// The Rust half is `a_reopen_keeps_every_subscriber_on_the_session` in sessions/open.rs.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { ActiveSessionInfo } from "../api/io";
import { SESSION_STATES, SESSION_TRANSITIONS } from "../generated/wireConstants";

const SESSION = "m_plc";
vi.mock("@sentry/react", () => ({ captureMessage: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

/** What Rust holds for the session. */
let attached: string[] = [];
let capture: string | null = null;
let startError: string | null = null;
let outputBus = 0;
let devices = ["plc"];
const capabilities = { traits: { temporal_mode: "realtime" } };

const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
  if (cmd === "open_catalog") return "the file";
  if (cmd !== "open_session") return null;
  const { subscriber_id, opts } = args as { subscriber_id: string; opts: { sources?: unknown } };
  const created = attached.length === 0;
  if (!created && opts.sources) reopen();
  if (created) capture = "cap_old";
  if (!attached.includes(subscriber_id)) attached.push(subscriber_id);
  return {
    session_id: SESSION, created, start_error: startError, startup_error: null,
    bus_mappings: { plc: [{ device_bus: 0, output_bus: outputBus, enabled: true }] },
    capabilities, state: startError ? { type: "Error", message: startError } : { type: "Running" },
    capture_id: capture, capture_kind: "frames", subscriber_count: attached.length,
    origin_profile_ids: devices, source_type: "realtime", source_kind: "device", mode: "live",
  };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("../utils/subscriberId", () => ({ subscriberIdFor: (appName: string) => `main_${appName}` }));
vi.mock("../stores/profileBusStore", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../stores/profileBusStore")>()),
  useProfileBusStore: { getState: () => ({ ensureLoaded: async () => {} }) },
  isMultiSourceCapable: () => true,
}));

const { useSessionStore } = await import("../stores/sessionStore");
const { useIOSessionManager } = await import("../hooks/useIOSessionManager");
const { default: OldReadsNotice } = await import("../components/OldReadsNotice");
const { wsTransport } = await import("../services/wsTransport");
const { MsgType, HEADER_SIZE } = await import("../services/wsProtocol");
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const handlers = new Map<number, Set<(payload: DataView, raw: ArrayBuffer) => void>>();
const utf8 = (text: string) => [...new TextEncoder().encode(text)];
const prefixed = (text: string) => [utf8(text).length, 0, ...utf8(text)];
const push = (msgType: number, body: number[]) => {
  const raw = new Uint8Array([...new Array<number>(HEADER_SIZE).fill(0), ...body]).buffer;
  handlers.get(msgType)?.forEach((h) => h(new DataView(raw, HEADER_SIZE), raw));
};
const pushState = (state: (typeof SESSION_STATES)[number], error = "") =>
  push(MsgType.SessionState, [SESSION_STATES.indexOf(state), ...(error ? prefixed(error) : [])]);

/** The pushes of `reopen_session`. */
function reopen() {
  push(MsgType.CaptureChanged, []);
  push(MsgType.SessionLifecycle, [
    SESSION_STATES.indexOf("stopped"), SESSION_TRANSITIONS.indexOf("returned_to_live"), 0,
    ...prefixed(JSON.stringify(capabilities)), ...prefixed(""), 0, 0, 0, 0,
  ]);
  capture = startError ? null : "cap_new";
  push(MsgType.CaptureChanged, utf8(capture ?? ""));
  if (startError) pushState("error", startError);
  else pushState("running");
}

vi.spyOn(wsTransport, "isConnected", "get").mockReturnValue(true);
vi.spyOn(wsTransport, "command").mockImplementation((async () => []) as typeof wsTransport.command);
vi.spyOn(wsTransport, "subscribe").mockResolvedValue(1);
vi.spyOn(wsTransport, "unsubscribe").mockImplementation(() => {});
vi.spyOn(wsTransport, "onSessionMessage").mockImplementation((_id, msgType, handler) => {
  if (!handlers.has(msgType)) handlers.set(msgType, new Set());
  handlers.get(msgType)!.add(handler);
  return () => void handlers.get(msgType)!.delete(handler);
});

type Manager = ReturnType<typeof useIOSessionManager>;
const profiles = ["plc", "meter"].map((id) => ({ id, name: id, kind: "modbus_tcp", connection: {} })) as never[];
const app = (appName: string) => ({ appName, manager: null as unknown as Manager, cleared: vi.fn(), decoded: vi.fn() });
let decoder: ReturnType<typeof app>;
let dashboard: ReturnType<typeof app>;

function App({ of }: { of: ReturnType<typeof app> }) {
  of.manager = useIOSessionManager({
    appName: of.appName, ioProfiles: profiles, onBeforeWatch: of.cleared, onDecoded: of.decoded,
  });
  const { effectiveSessionId = null, watchSource } = of.manager;
  return <OldReadsNotice sessionId={effectiveSessionId} catalogPath="/decoders/plc.toml" watchSource={watchSource} />;
}

let root: Root;
let host: HTMLElement;
beforeEach(async () => {
  handlers.clear();
  attached = [];
  startError = null;
  outputBus = 0;
  devices = ["plc"];
  useSessionStore.setState({ sessions: {}, roster: [], _eventListeners: {} });
  useSessionStore.getState().closeAppError();
  decoder = app("decoder");
  dashboard = app("dashboard");
  host = document.createElement("div");
  root = createRoot(host);
  await act(async () => root.render(<><App of={decoder} /><App of={dashboard} /></>));
  await act(async () => decoder.manager.watchSource(["plc"], {}));
  await act(async () => dashboard.manager.joinSession(SESSION, ["plc"]));
  decoder.cleared.mockClear();
});
afterEach(() => act(async () => root.unmount()));

const reopenFromDashboard = () =>
  act(async () => dashboard.manager.watchSource(["plc"], { sessionIdOverride: SESSION, modbusPollsJson: "[]" }));

describe("one of two apps on a session reopens it", () => {
  it("both stay on it, cleared, and take the new source's values", async () => {
    await reopenFromDashboard();

    expect(decoder.cleared).toHaveBeenCalled();
    for (const { manager } of [decoder, dashboard]) {
      expect(manager.effectiveSessionId).toBe(SESSION);
      expect(manager.isStreaming).toBe(true);
      expect(manager.session.captureId).toBe("cap_new");
      expect(manager.joinerCount).toBe(2);
    }
    await act(async () => push(MsgType.DecodedSignals, utf8('[{"frame_id":1}]')));
    expect(decoder.decoded).toHaveBeenCalledOnce();
    expect(dashboard.decoded).toHaveBeenCalledOnce();
  });

  it("the other's buses follow the new source", async () => {
    outputBus = 3;
    await reopenFromDashboard();
    const broker_configs = [{ profile_id: "plc", bus_mappings: [{ device_bus: 0, output_bus: 3, enabled: true }] }];
    await act(async () =>
      useSessionStore.setState({ roster: [{ session_id: SESSION, broker_configs } as unknown as ActiveSessionInfo] })
    );

    for (const { manager } of [decoder, dashboard]) expect([...manager.outputBusToSource.keys()]).toEqual([3]);
  });

  it("from a join, on every device it was opened from", async () => {
    devices = ["plc", "meter"];
    await act(async () => decoder.manager.watchSource(devices, { sessionIdOverride: SESSION }));
    await act(async () => dashboard.manager.joinSession(SESSION));
    await act(async () =>
      useSessionStore.setState(({ sessions }) => ({
        sessions: { ...sessions, [SESSION]: { ...sessions[SESSION], readsOutdated: true } },
      }))
    );
    invoke.mockClear();
    const [, dashboardsButton] = host.querySelectorAll("button");
    await act(async () => dashboardsButton.click());

    const opened = invoke.mock.calls.filter(([cmd]) => cmd === "open_session").map(([, args]) => args);
    expect(opened[0]).toMatchObject({
      subscriber_id: "main_dashboard", session_id: SESSION,
      opts: { sources: [{ profile_id: "plc" }, { profile_id: "meter" }] },
    });
    for (const { manager } of [decoder, dashboard]) expect(manager.multiBusProfiles).toEqual(devices);
  });

  it("both read a start that failed as an error", async () => {
    startError = "PLC refused the connection";
    await reopenFromDashboard();

    for (const { manager } of [decoder, dashboard]) {
      expect(manager.effectiveSessionId).toBe(SESSION);
      expect(manager.session.state).toBe("error");
      expect(manager.session.errorMessage).toBe(startError);
    }
    expect(useSessionStore.getState().appErrorDialog).toMatchObject({ isOpen: true, details: startError });
  });
});
