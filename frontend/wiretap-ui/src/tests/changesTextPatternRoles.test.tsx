// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { ByteColumn, ChangesFrame } from "../api/byteRoles";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { count?: number }) => (opts?.count === undefined ? key : `${key}(${opts.count})`),
    i18n: { language: "en-AU" },
  }),
}));

const { default: ChangesResultView } = await import("../apps/discovery/views/tools/ChangesResultView");
const { useDiscoveryToolboxStore } = await import("../stores/discoveryToolboxStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const byte = (position: number, role: "static" | "sensor", sampleCount = 100): ByteColumn => ({
  position,
  distinctValues: 50,
  min: 0,
  max: 200,
  constantValue: null,
  changes: 0,
  transitions: 0,
  entropyBits: 0,
  sampleCount,
  ...(role === "static"
    ? { role, value: 0 }
    : { role, trend: "increasing" as const, strength: 0, rollover: false }),
});

const frame: ChangesFrame = {
  protocol: "can",
  frameId: 0x123,
  isExtended: false,
  frameIdHex: "0x123",
  sampleCount: 100,
  minLen: 5,
  maxLen: 5,
  identical: null,
  analysedFrom: 0,
  columns: [byte(0, "static"), byte(1, "sensor"), byte(2, "static"), byte(3, "sensor", 40), byte(4, "sensor")],
  patterns: [{
    start: 1, len: 3, kind: "text", endianness: null, rollover: false, correlatedRollover: false,
    slowUpperBytes: false, range: null, sampleText: "abc",
  }],
  endianness: null,
  mux: null,
  notes: { frame: [], cases: [] },
  burst: false,
};

describe("Payload Changes text pattern", () => {
  let root: Root;

  beforeEach(async () => {
    useDiscoveryToolboxStore.setState(({ toolbox }) => ({
      toolbox: {
        ...toolbox,
        changesResults: {
          tool: "changes",
          window: { captureId: "capture", selection: [] },
          frameCount: 100,
          frames: [frame],
          mirrors: [],
        },
      },
    }));
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<ChangesResultView />));
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  it("a text chip does not hide the byte roles under it from the summary", () => {
    expect(document.body.textContent).toContain("changes.sensor(3)");
  });

  it("a text chip still shows the byte chips under it", () => {
    const chipTitles = [...document.querySelectorAll("[title]")].map((el) => el.getAttribute("title"));
    expect(chipTitles.filter((title) => title?.startsWith("changes.byteTooltipSensor"))).toHaveLength(3);
    expect(chipTitles.some((title) => title?.includes("changes.partialSamples(40)"))).toBe(true);
  });
});
