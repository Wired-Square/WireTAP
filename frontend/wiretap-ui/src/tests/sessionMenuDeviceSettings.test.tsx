// @vitest-environment jsdom

import { describe, it, expect, vi } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve()) }));

import { IOSessionControls } from "../components/SessionControls";
import { useSessionStore, type Session } from "../stores/sessionStore";
import { useDeviceEditorStore } from "../stores/deviceEditorStore";
import type { IOProfile } from "../hooks/useSettings";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const gvret = { id: "io_gvret", name: "Bench GVRET", kind: "gvret_tcp", connection: {} } as unknown as IOProfile;

const sessionOn = (id: string) =>
  ({
    id,
    profileId: gvret.id,
    originProfileIds: [gvret.id],
    lifecycleState: "connected",
    busStatuses: [],
    sourceProfileIds: [],
  }) as unknown as Session;

describe("the session menu's device settings", () => {
  it("reconnect every session holding the device", () => {
    useSessionStore.setState({ sessions: { f_mine: sessionOn("f_mine"), f_other: sessionOn("f_other") } });
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    act(() =>
      root.render(
        <IOSessionControls
          ioProfile="f_mine"
          ioProfiles={[gvret]}
          sessionId="f_mine"
          ioState="running"
          onOpenIoSessionPicker={() => {}}
          isStreaming
        />,
      ),
    );
    act(() => host.querySelector("button")!.click());
    act(() => document.querySelector<HTMLElement>(`[title="Interface settings — ${gvret.name}"]`)!.click());

    expect(useDeviceEditorStore.getState().request?.sessionIds.sort()).toEqual(["f_mine", "f_other"]);
    act(() => root.unmount());
  });
});
