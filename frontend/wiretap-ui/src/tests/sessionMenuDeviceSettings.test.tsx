// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve({})) }));

import { IOSessionControls } from "../components/SessionControls";
import { useSessionStore, type Session } from "../stores/sessionStore";
import { useDeviceEditorStore } from "../stores/deviceEditorStore";
import { useSettingsStore } from "../apps/settings/stores/settingsStore";
import type { IOProfile } from "../hooks/useSettings";
import { heldBy } from "./fixtures/profileUsage";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: { host: "10.0.0.5", port: "23" } } as unknown as IOProfile;
const candle = { id: "io_candle", name: "Car candleLight", kind: "gs_usb", connection: { bitrate: "500000", listen_only: false } } as unknown as IOProfile;

const sessionOn = (id: string, profile: IOProfile) =>
  ({
    id,
    profileId: profile.id,
    originProfileIds: [profile.id],
    lifecycleState: "connected",
    busStatuses: [],
    sourceProfileIds: [],
  }) as unknown as Session;

function openMenu(profile: IOProfile, isCaptureMode = false, buses: number[] = []) {
  useSettingsStore.setState((s) => ({ ioProfiles: { ...s.ioProfiles, profiles: [gvret, candle] } }));
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  act(() =>
    root.render(
      <IOSessionControls
        ioProfile="f_mine"
        ioProfiles={[profile]}
        sessionId="f_mine"
        ioState="running"
        onOpenIoSessionPicker={() => {}}
        isStreaming
        isCaptureMode={isCaptureMode}
        outputBusToSource={new Map(buses.map((bus) => [bus, { profileName: profile.name, deviceBus: bus, profileId: profile.id }]))}
      />,
    ),
  );
  act(() => host.querySelector("button")!.click());
  unmount = () => act(() => root.unmount());
}

const interfaceItem = (profile: IOProfile) =>
  document.querySelector<HTMLElement>(`[role="menuitem"][title="Change settings for ${profile.name}"]`);

let unmount = () => {};
afterEach(() => unmount());

describe("the session menu's device settings", () => {
  it("reconnect every session holding the device", () => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine", gvret), f_other: sessionOn("f_other", gvret) }, profileUsage: heldBy(gvret.id, "f_mine", "f_other") });
    openMenu(gvret);

    const item = interfaceItem(gvret)!;
    expect(item.textContent).toContain("10.0.0.5:23");
    act(() => item.click());

    expect(useDeviceEditorStore.getState().request?.sessionIds.sort()).toEqual(["f_mine", "f_other"]);
  });

  it("reach the device with the arrow keys, as the menu's first item", () => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine", gvret) } });
    openMenu(gvret);

    const menu = document.querySelector<HTMLElement>('[role="menu"]')!;
    expect(document.activeElement).toBe(menu);
    act(() => {
      menu.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });

    const item = interfaceItem(gvret)!;
    expect(document.activeElement).toBe(item);
    // Enter and Space are a focused <button>'s own activation, which jsdom does not synthesise.
    expect(item.tagName).toBe("BUTTON");
    act(() => item.click());
    expect(useDeviceEditorStore.getState().request?.profileId).toBe(gvret.id);
  });

  it("flag an adapter that acknowledges on the bus", () => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine", candle) } });
    openMenu(candle);

    expect(interfaceItem(candle)!.textContent).toContain("500 Kbit/s");
    expect(interfaceItem(candle)!.textContent).toContain("Acknowledges");
  });

  it("offer no device to edit while reviewing a capture", () => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine", gvret) } });
    openMenu(gvret, true);

    expect(interfaceItem(gvret)).toBeNull();
  });

  it.each([
    ["leave out the bus on a single-bus session", [0], "GVRET TCP · 10.0.0.5:23"],
    ["say which buses a device feeds on a multi-bus session", [0, 1], "bus0 · bus1 · GVRET TCP · 10.0.0.5:23"],
  ])("%s", (_rule, buses, hint) => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine", gvret) } });
    openMenu(gvret, false, buses);

    expect(interfaceItem(gvret)!.textContent).toBe(`${gvret.name}${hint}`);
  });
});
