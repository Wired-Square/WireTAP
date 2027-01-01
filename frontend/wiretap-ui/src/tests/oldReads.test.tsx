// @vitest-environment jsdom
// The Rust half is `io::roster::tests` and `io::modbus_tcp::tests`.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { ActiveSessionInfo } from "../api/io";

const PATH = "/decoders/plc.toml";
let outdated = false;
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

await import("../i18n");
const { useSessionStore } = await import("../stores/sessionStore");
const { useSettingsStore } = await import("../apps/settings/stores/settingsStore");
const { useSessionRosterSync } = await import("../hooks/useSessionRosterSync");
const { useModbusPolling } = await import("../hooks/useModbusPolling");
const { default: OldReadsNotice } = await import("../components/OldReadsNotice");
const { wsTransport } = await import("../services/wsTransport");
const { MsgType } = await import("../services/wsProtocol");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roster = (): ActiveSessionInfo[] => [
  {
    session_id: "m_plc",
    source_type: "realtime",
    state: { type: "Running" },
    subscriber_count: 1,
    subscribers: [],
    source_profile_ids: ["plc"],
    origin_profile_ids: ["plc"],
    paused_source_profile_ids: [],
    bus_statuses: [],
    catalog_path: PATH,
    reads_outdated: outdated,
  } as unknown as ActiveSessionInfo,
];

let push: () => void = () => {};
vi.spyOn(wsTransport, "onGlobalMessage").mockImplementation((msgType, handler) => {
  if (msgType === MsgType.CatalogChanged) push = () => handler(new DataView(new ArrayBuffer(0)), new ArrayBuffer(4));
  return () => {};
});
vi.spyOn(wsTransport, "onReconnect").mockImplementation(() => () => {});
const polls = [{ register_type: "holding", start_register: 20, count: 1, interval_ms: 1000, frame_id: 20, device_address: 1, from_catalogue: true }];
vi.spyOn(wsTransport, "command").mockImplementation((async () => polls) as typeof wsTransport.command);

const watchSource = vi.fn(async () => {});
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 10)));

let root: Root;
let host: HTMLElement;
beforeEach(() => {
  outdated = false;
  watchSource.mockClear();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "list_active_sessions") return roster();
    return cmd === "open_catalog" ? "the file" : [];
  });
  useSessionStore.setState({ sessions: {} });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

function Session() {
  useSessionRosterSync();
  return <OldReadsNotice sessionId="m_plc" catalogPath={PATH} watchSource={watchSource} />;
}

describe("a Modbus session whose catalogue now reads other registers", () => {
  const changeTo = async (value: boolean) => {
    outdated = value;
    await act(async () => push());
    await settle();
  };

  it("says so until the catalogue is changed back", async () => {
    await act(async () => root.render(<Session />));
    await settle();
    expect(host.textContent).toBe("");

    await changeTo(true);
    expect(host.textContent).toContain("This session still reads the old registers");
    expect(watchSource).not.toHaveBeenCalled();

    await changeTo(false);
    expect(host.textContent).toBe("");
  });

  it("reopens the same session on the file's reads when asked", async () => {
    outdated = true;
    await act(async () => root.render(<Session />));
    await settle();
    await act(async () => host.querySelector("button")!.click());
    await settle();
    expect(watchSource).toHaveBeenCalledExactlyOnceWith(["plc"], {
      modbusPollsJson: JSON.stringify(polls),
      sessionIdOverride: "m_plc",
      catalogPath: PATH,
    });
  });
});

describe("the Decoder's poll set changing while it streams", () => {
  const DEVICES = ["plc", "meter"];
  beforeEach(() => {
    const { ioProfiles } = useSettingsStore.getState();
    const profiles = DEVICES.map((id) => ({ id, name: id, kind: "modbus_tcp", connection: {} }));
    useSettingsStore.setState({ ioProfiles: { ...ioProfiles, profiles } } as never);
    useSessionStore.setState({ sessions: { m_plc: { id: "m_plc", originProfileIds: DEVICES } } } as never);
  });

  function Polling({ pollsJson, pollsPath }: { pollsJson: string; pollsPath: string }) {
    useModbusPolling({
      sessionId: "m_plc",
      isStreaming: true,
      ioProfiles: [],
      pollsJson,
      pollsPath,
      playbackSpeed: 1,
      watchSource,
    });
    return null;
  }
  const poll = (pollsJson: string, pollsPath: string) =>
    act(async () => root.render(<Polling pollsJson={pollsJson} pollsPath={pollsPath} />));

  it("reconnects for another catalogue, and not for an edit to the same one", async () => {
    await poll("[1]", PATH);
    await poll("[2]", PATH);
    expect(watchSource).not.toHaveBeenCalled();

    await poll("[3]", "/decoders/other.toml");
    expect(watchSource).toHaveBeenCalledOnce();
  });

  it("reconnects every device of a session it only joined", async () => {
    await poll("[1]", PATH);
    await poll("[2]", "/decoders/other.toml");
    expect(watchSource).toHaveBeenCalledExactlyOnceWith(DEVICES, {
      modbusPollsJson: "[2]", speed: 1, sessionIdOverride: "m_plc",
    });
  });
});
