import { describe, it, expect, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

const { SessionButton } = await import("../components/SessionControls");
const { useSessionStore } = await import("../stores/sessionStore");
type Session = import("../stores/sessionStore").Session;

const ID = "f_82e647";
const ioProfiles = [
  { id: "io_a", name: "Bench GVRET", kind: "gvret_tcp" },
  { id: "io_b", name: "Car CANable", kind: "slcan" },
];

function buttonText({ origins = [] as string[], picked = [] as string[], captureName = null as string | null, isCaptureMode = false }) {
  useSessionStore.setState({
    sessions: {
      [ID]: { id: ID, sourceKind: "device", originProfileIds: origins, capture: { id: "cap_1", name: captureName } } as unknown as Session,
    },
  });
  return renderToStaticMarkup(
    createElement(SessionButton, { ioProfile: ID, sessionId: ID, ioProfiles, multiBusProfiles: picked, isCaptureMode, onClick: () => {} }),
  )
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

describe("the session button names a device session the same by every route", () => {
  it.each([
    ["the picker", ["io_a"]],
    ["MCP", []],
  ])("a one-device session opened from %s reads as its device", (_route, picked) => {
    expect(buttonText({ origins: ["io_a"], picked })).toBe(`Bench GVRET ${ID}`);
  });

  it.each([
    ["the picker", ["io_a", "io_b"]],
    ["MCP", []],
  ])("a two-device session opened from %s reads as its id and device count", (_route, picked) => {
    expect(buttonText({ origins: ["io_a", "io_b"], picked })).toBe(`${ID} (2)`);
  });

  it("names a picked device before the session has reported what it was opened from", () => {
    expect(buttonText({ picked: ["io_a"] })).toBe(`Bench GVRET ${ID}`);
  });
});

describe("the session button on a stopped device session reviewing its capture", () => {
  it("reads as the device while the capture carries only the session's id", () => {
    expect(buttonText({ origins: ["io_a"], captureName: ID, isCaptureMode: true })).toBe(`Bench GVRET ${ID}`);
  });

  it("reads as the capture once it is renamed", () => {
    expect(buttonText({ origins: ["io_a"], captureName: "Bench run", isCaptureMode: true })).toBe("Bench run");
  });
});
