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

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: {} } as unknown as IOProfile;

describe("the picker's Resume", () => {
  it("joins the resumed session by its session id", async () => {
    useSessionStore.setState({
      sessions: {
        f_0: { id: "f_0", profileId: gvret.id, profileName: gvret.name, lifecycleState: "connected", ioState: "stopped" },
      },
      profileUsage: heldBy(gvret.id, "f_0"),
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
    const resume = [...document.querySelectorAll<HTMLElement>("button")].find((b) => b.textContent?.includes("Resume and Join"))!;
    await act(async () => resume.click());

    expect(onJoinSession).toHaveBeenCalledWith("f_0");
    act(() => root.unmount());
  });
});
