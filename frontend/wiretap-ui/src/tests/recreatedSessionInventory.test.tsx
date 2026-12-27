// @vitest-environment jsdom
// The Rust half is `a_session_recreated_under_its_id_is_sent_its_new_captures_frames`
// in ws/dispatch.rs.

import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import type { CaptureFrameInfo } from "../generated/CaptureFrameInfo";

vi.mock("@sentry/react", () => ({ captureMessage: vi.fn() }));
const lifecycle = new Set<(event: { payload: unknown }) => unknown>();
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => unknown) => {
    if (name === "session-lifecycle") lifecycle.add(handler);
    return () => lifecycle.delete(handler);
  }),
  emit: vi.fn(async () => {}),
}));

const SESSION = "f_same";
const row = (frame_id: number): CaptureFrameInfo => ({
  protocol: "can", frame_id, max_dlc: 8, bus: 0, is_extended: false, has_dlc_mismatch: false, has_source_address: false,
});

/** The session's capture as Rust holds it, and the channel that carries its pushes. */
let capture: { id: string; rows: CaptureFrameInfo[] } | null = null;
let subscribed = false;
let onOpen: () => void = () => {};
/** Hold CaptureChanged back until the open's reply has landed. */
let replyFirst = false;
let held: (() => void)[] = [];

const invoke = vi.fn(async (cmd: string) => {
  if (cmd === "open_session") {
    onOpen();
    return {
      session_id: SESSION, created: true, start_error: null, startup_error: null, bus_mappings: null,
      capabilities: { traits: { temporal_mode: "realtime" } }, state: { type: "Running" },
      capture_id: capture?.id ?? null, capture_kind: "frames", subscriber_count: 1,
      origin_profile_ids: ["p"], source_type: "multi_source", source_kind: "device", mode: "live",
    };
  }
  if (cmd === "reinitialize_session_if_safe_cmd") return { success: true, reason: null, other_subscribers: [] };
  return null;
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));

vi.mock("../utils/subscriberId", () => ({ subscriberIdFor: (appName: string) => `main_${appName}` }));

const { useSessionStore } = await import("../stores/sessionStore");
const { useIOSession } = await import("../hooks/useIOSession");
const { wsTransport } = await import("../services/wsTransport");
const { MsgType, HEADER_SIZE } = await import("../services/wsProtocol");
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const handlers = new Map<number, Set<(payload: DataView, raw: ArrayBuffer) => void>>();
const push = (msgType: number, text: string) => {
  if (!subscribed) return;
  const body = new TextEncoder().encode(text);
  const raw = new Uint8Array(HEADER_SIZE + body.length);
  raw.set(body, HEADER_SIZE);
  handlers.get(msgType)?.forEach((h) => h(new DataView(raw.buffer, HEADER_SIZE), raw.buffer));
};
const pushInventory = (reset: boolean, rows: CaptureFrameInfo[]) =>
  push(MsgType.FrameInventory, JSON.stringify({ reset, rows }));
const pushCaptureChanged = () => {
  const id = capture?.id ?? "";
  const send = () => push(MsgType.CaptureChanged, id);
  if (replyFirst) held.push(send);
  else send();
};

vi.spyOn(wsTransport, "isConnected", "get").mockReturnValue(true);
vi.spyOn(wsTransport, "onSessionMessage").mockImplementation((_id, msgType, handler) => {
  if (!handlers.has(msgType)) handlers.set(msgType, new Set());
  handlers.get(msgType)!.add(handler);
  return () => void handlers.get(msgType)!.delete(handler);
});
vi.spyOn(wsTransport, "subscribe").mockImplementation(async () => {
  subscribed = true;
  if (capture) pushInventory(true, capture.rows);
  return 1;
});
vi.spyOn(wsTransport, "unsubscribe").mockImplementation(() => void (subscribed = false));

const startCapture = (id: string) => {
  capture = { id, rows: [] };
  pushCaptureChanged();
};
const orphanCapture = () => {
  capture = null;
  pushCaptureChanged();
};
const receive = (frameId: number) => {
  capture!.rows.push(row(frameId));
  pushInventory(false, [row(frameId)]);
};
const shown = () => [...(useSessionStore.getState().sessions[SESSION]?.frameInventory?.keys() ?? [])];
const deliverHeld = () => held.splice(0).forEach((send) => send());
const open = (subscriber = "discovery_1") =>
  useSessionStore.getState().openSession(SESSION, "Bench", subscriber, "discovery", {});

beforeEach(async () => {
  handlers.clear();
  lifecycle.clear();
  held = [];
  subscribed = false;
  replyFirst = false;
  capture = null;
  useSessionStore.setState({ sessions: {}, _eventListeners: {} });
  onOpen = () => startCapture("cap_old");
});

describe.each([
  ["before", false],
  ["after", true],
])("a session recreated under its id, its capture announced %s the open's reply", (_, late) => {
  it("shows only the new capture's frames to the window that replaced it", async () => {
    await open();
    receive(0x100);
    expect(shown()).toEqual(["can:256"]);

    replyFirst = late;
    onOpen = () => {
      orphanCapture();
      startCapture("cap_new");
    };
    await open();
    deliverHeld();
    receive(0x200);

    expect(shown()).toEqual(["can:512"]);
  });

  it("shows only the new capture's frames after a reinitialise", async () => {
    await open();
    receive(0x100);

    replyFirst = late;
    onOpen = () => startCapture("cap_new");
    await useSessionStore.getState().reinitializeSession(SESSION, "discovery_1", "discovery", "p", "Bench", {});
    deliverHeld();
    receive(0x200);

    expect(shown()).toEqual(["can:512"]);
  });
});

it("a window whose session is destroyed under it drops the rows and its subscription", async () => {
  const View = () => {
    useIOSession({ appName: "decoder", sessionId: SESSION });
    return null;
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(View)));
  receive(0x100);
  expect(shown()).toEqual(["can:256"]);

  await act(async () => {
    for (const handler of lifecycle)
      await handler({ payload: { session_id: SESSION, event_type: "destroyed", subscriber_id: "other_1", reset: true } });
  });

  expect(shown()).toEqual([]);
  expect(subscribed).toBe(false);
  await act(async () => root.unmount());
});
