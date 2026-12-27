// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { IOProfile } from "../hooks/useSettings";
import { servedTable } from "./fixtures/profileTraits";
import { heldBy } from "./fixtures/profileUsage";

const invoke = vi.fn(async (cmd: string) => {
  switch (cmd) {
    case "get_profile_bus_mappings":
    case "get_supported_protocols":
      return {};
    case "list_profile_traits":
      return servedTable();
    case "start_reader_session":
      return "Running";
    default:
      return null;
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

await import("../i18n");
const { default: IoSourcePickerDialog } = await import("../dialogs/IoSourcePickerDialog");
const { useSessionStore } = await import("../stores/sessionStore");
const { useDeviceEditorStore } = await import("../stores/deviceEditorStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: {} } as unknown as IOProfile;

const stoppedSession = (id: string, temporalMode?: "capture") => ({
  id,
  profileId: gvret.id,
  profileName: gvret.name,
  lifecycleState: "connected",
  ioState: "stopped",
  mode: temporalMode ? "replaying" : "live",
  capabilities: temporalMode ? { traits: { temporal_mode: temporalMode } } : undefined,
});

async function openPicker(sessions: Record<string, ReturnType<typeof stoppedSession>>, props: { mode?: "connect"; subscriberId?: string; selectedId?: string | null } = {}) {
  invoke.mockClear();
  const live = Object.values(sessions).filter((s) => s.mode === "live").map((s) => s.id);
  useSessionStore.setState({ sessions, profileUsage: heldBy(gvret.id, ...live) } as never);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(<IoSourcePickerDialog isOpen onClose={() => {}} ioProfiles={[gvret]} onSelect={() => {}} selectedId={gvret.id} {...props} />),
  );
  await act(async () => {});
  return root;
}

const button = (label: string) =>
  [...document.querySelectorAll<HTMLElement>("button")].find((b) => b.textContent?.includes(label) || b.title === label)!;

const sessionIdsSentTo = (cmd: string) =>
  invoke.mock.calls.filter(([c]) => c === cmd).map((call) => (call as unknown as [string, { session_id: string }])[1].session_id);

describe("the picker acts on every session holding a profile", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("resuming a profile starts every stopped session holding it", async () => {
    const root = await openPicker({ f_0: stoppedSession("f_0"), f_1: stoppedSession("f_1") });
    await act(async () => button("Resume and Join").click());
    expect(sessionIdsSentTo("start_reader_session").sort()).toEqual(["f_0", "f_1"]);
    act(() => root.unmount());
  });

  it("releasing a profile leaves every session holding it", async () => {
    const root = await openPicker(
      { f_0: stoppedSession("f_0"), f_1: stoppedSession("f_1", "capture") },
      { mode: "connect", subscriberId: "app_1" },
    );
    await act(async () => button("Leave").click());
    expect(sessionIdsSentTo("unregister_session_subscriber").sort()).toEqual(["f_0", "f_1"]);
    act(() => root.unmount());
  });

  it("editing a device reconnects every session holding it", async () => {
    const root = await openPicker({ f_0: stoppedSession("f_0"), f_1: stoppedSession("f_1") }, { selectedId: null });
    await act(async () => button("Edit connection").click());
    expect(useDeviceEditorStore.getState().request?.sessionIds).toEqual(["f_0", "f_1"]);
    act(() => root.unmount());
  });
});
