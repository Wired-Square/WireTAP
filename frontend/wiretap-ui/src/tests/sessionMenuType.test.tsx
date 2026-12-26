// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve({})) }));

import { IOSessionControls } from "../components/SessionControls";
import { useSessionStore, type Session } from "../stores/sessionStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const ioProfiles = [
  { id: "io_a", name: "Bench GVRET", kind: "gvret_tcp" },
  { id: "io_b", name: "Car CANable", kind: "slcan" },
];

let unmount = () => {};
afterEach(() => unmount());

function menuType(origins: string[], picked: string[]) {
  useSessionStore.setState({
    sessions: { f_1: { id: "f_1", originProfileIds: origins, busStatuses: [] } as unknown as Session },
  });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  unmount = () => act(() => root.unmount());
  act(() =>
    root.render(
      <IOSessionControls
        ioProfile="f_1"
        ioProfiles={ioProfiles}
        multiBusProfiles={picked}
        sessionId="f_1"
        onOpenIoSessionPicker={() => {}}
        isStreaming
      />,
    ),
  );
  act(() => host.querySelector("button")!.click());
  const label = [...document.querySelectorAll('[role="menu"] span')].find((el) => el.textContent === "Type");
  return label?.nextElementSibling?.textContent;
}

describe("the session menu's Type reads the same by every route", () => {
  it.each([
    ["the picker", ["io_a"]],
    ["MCP", []],
  ])("a one-device session opened from %s reads as its device's kind", (_route, picked) => {
    expect(menuType(["io_a"], picked)).toBe("GVRET TCP");
  });

  it.each([
    ["the picker", ["io_a", "io_b"]],
    ["MCP", []],
  ])("a two-device session opened from %s reads as Realtime", (_route, picked) => {
    expect(menuType(["io_a", "io_b"], picked)).toBe("Realtime");
  });

  it("reads a picked device's kind before the session has reported what it was opened from", () => {
    expect(menuType([], ["io_a"])).toBe("GVRET TCP");
  });
});
