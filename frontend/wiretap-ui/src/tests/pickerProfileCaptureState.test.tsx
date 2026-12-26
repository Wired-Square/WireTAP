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

const stoppedSession = (id: string, temporalMode?: "capture") => ({
  id,
  profileId: gvret.id,
  profileName: gvret.name,
  lifecycleState: "connected",
  ioState: "stopped",
  mode: temporalMode ? "replaying" : "live",
  capabilities: temporalMode ? { traits: { temporal_mode: temporalMode } } : undefined,
});

describe("the picker reads a profile several sessions hold as a capture from all of them", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("does not offer Resume while any session holding the checked profile replays its capture", async () => {
    useSessionStore.setState({ sessions: { f_0: stoppedSession("f_0"), f_1: stoppedSession("f_1", "capture") }, profileUsage: heldBy(gvret.id, "f_0") } as never);
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<IoSourcePickerDialog isOpen onClose={() => {}} ioProfiles={[gvret]} onSelect={() => {}} selectedId={gvret.id} />));
    await act(async () => {});
    expect(document.body.textContent).not.toContain("Resume and Join");
    act(() => root.unmount());
  });
});
