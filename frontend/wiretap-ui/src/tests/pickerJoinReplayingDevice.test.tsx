// @vitest-environment jsdom

import { describe, it, expect, vi } from "vitest";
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
    default:
      return null;
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

await import("../i18n");
const { default: IoSourcePickerDialog } = await import("../dialogs/IoSourcePickerDialog");
const { useSessionStore } = await import("../stores/sessionStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: {} } as unknown as IOProfile;

const stopped = (id: string, mode: "live" | "replaying") => ({
  id,
  profileId: gvret.id,
  originProfileIds: [gvret.id],
  mode,
  lifecycleState: "connected",
  ioState: "stopped",
  capabilities: { traits: { temporal_mode: mode === "replaying" ? "capture" : "realtime" } },
});

describe("the picker's Join on a stopped device", () => {
  it("joins the session replaying its capture by its session id", async () => {
    useSessionStore.setState({
      sessions: { f_waiting: stopped("f_waiting", "live"), f_replaying: stopped("f_replaying", "replaying") },
      profileUsage: heldBy(gvret.id, "f_waiting"),
    } as never);
    const onJoinSession = vi.fn();
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () =>
      root.render(
        <IoSourcePickerDialog
          isOpen
          onClose={() => {}}
          ioProfiles={[gvret]}
          onSelect={() => {}}
          selectedId={gvret.id}
          onJoinSession={onJoinSession}
        />,
      ),
    );
    await act(async () => {});
    const join = [...document.querySelectorAll<HTMLElement>("button")].find((b) => b.textContent === "Join")!;
    await act(async () => join.click());

    expect(onJoinSession.mock.calls.map(([id]) => id)).toEqual(["f_replaying"]);
    act(() => root.unmount());
  });
});
