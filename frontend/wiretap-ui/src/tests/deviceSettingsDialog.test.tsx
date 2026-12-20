// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";
import "../i18n";

const invoke = vi.hoisted(() => vi.fn((..._args: unknown[]) => Promise.resolve({})));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));

import DeviceSettingsDialog from "../dialogs/DeviceSettingsDialog";
import { useDeviceEditorStore } from "../stores/deviceEditorStore";
import { useSettingsStore } from "../apps/settings/stores/settingsStore";
import type { IOProfile } from "../hooks/useSettings";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: { host: "10.0.0.5", port: "23" } } as unknown as IOProfile;

let unmount = () => {};
afterEach(() => unmount());

async function openDialog(sessionIds: string[]) {
  useSettingsStore.setState((s) => ({ ioProfiles: { ...s.ioProfiles, profiles: [gvret] } }));
  useDeviceEditorStore.getState().open(gvret.id, sessionIds);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<DeviceSettingsDialog />));
  unmount = () => act(() => root.unmount());
}

const applyButton = () =>
  [...document.querySelectorAll<HTMLButtonElement>(".dialog__footer button")].find((b) => b.textContent?.includes("reconnect"))!;

function type(input: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  act(() => {
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

describe("the device settings dialog", () => {
  it("says every holding session reconnects and keeps its frames", async () => {
    await openDialog(["f_a", "f_b"]);
    expect(document.body.textContent).toContain("reconnects the device in all 2 sessions");
    expect(document.body.textContent).toContain("Frames captured so far are kept");
  });

  it("applies only a change, and on Enter", async () => {
    await openDialog(["f_a"]);
    expect(applyButton().disabled).toBe(true);

    const hostField = [...document.querySelectorAll<HTMLInputElement>("input")].find((i) => i.value === "10.0.0.5")!;
    type(hostField, "10.0.0.6");
    expect(applyButton().disabled).toBe(false);

    await act(async () => {
      hostField.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(invoke).toHaveBeenCalledWith("reconfigure_device", expect.objectContaining({
      profile_id: gvret.id,
      connection: { host: "10.0.0.6", port: "23" },
      session_ids: ["f_a"],
    }));
  });
});
