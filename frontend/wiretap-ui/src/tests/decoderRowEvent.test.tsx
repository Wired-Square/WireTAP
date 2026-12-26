// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";
import type { DecodedFrameMsg } from "../services/wsProtocol";
import type { Frame } from "../types/catalogModel";

const invoke = vi.hoisted(() =>
  vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    if (cmd === "open_session") {
      return {
        session_id: "c_1",
        created: false,
        start_error: null,
        startup_error: null,
        bus_mappings: null,
        capabilities: { traits: { temporal_mode: "capture", protocols: ["can"] }, available_buses: [0] },
        state: { type: "Stopped" },
        capture_id: "cap_1",
        capture_kind: "frames",
        subscriber_count: 1,
        origin_profile_ids: ["cap_1"],
        source_type: "capture",
        source_kind: "capture",
        mode: "capture",
      };
    }
    if (cmd === "capture_events_add") return { id: "1", createdAtUs: 0, updatedAtUs: 0, ...args };
    if (cmd === "capture_events_list") return [];
    if (cmd === "get_profile_bus_mappings") return {};
    return null;
  }),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("../utils/subscriberId", () => ({ subscriberIdFor: (appName: string) => `main_${appName}` }));
vi.mock("../hooks/useMenuSessionControl", () => ({ useMenuSessionControl: () => {} }));
vi.mock("../hooks/useAllIOProfiles", () => ({ useAllIOProfiles: () => [] }));
vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });

const { default: Decoder } = await import("../apps/decoder/Decoder");
const { useDecoderStore } = await import("../stores/decoderStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const ROW_US = 1_700_000_000_123_456;
const PLAYHEAD_US = ROW_US + 60_000_000;

const frameAt = (frameId: number): Frame => ({ key: `can:${frameId}`, frameId, protocol: "can", length: 1, signals: [] });
const received: DecodedFrameMsg = {
  frameId: 0x100, maskedFrameId: 0x100, bus: 0, t: ROW_US, signals: [], selectors: [], headerFields: [],
  bytes: [7], sourceAddress: null, dlc: 1, isExtended: false, isFd: false, isBrs: false, isEsi: false, protocol: "can",
};

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)));
const button = (label: string) =>
  [...document.querySelectorAll<HTMLElement>("button")].find((b) => b.textContent?.trim() === label);
const rightClickRow = (id: string) => act(async () => {
  [...document.querySelectorAll("span.font-mono")].find((s) => s.textContent === id)!
    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
});

describe("Decoder's row menu", () => {
  let root: Root;

  beforeEach(async () => {
    invoke.mockClear();
    useDecoderStore.getState().setIoProfile("c_1");
    useDecoderStore.setState({
      frames: new Map([0x100, 0x200].map((id) => [`can:${id}`, frameAt(id)])),
      selectedFrames: new Set(["can:256", "can:512"]),
      hideUnseen: false,
    });
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<Decoder />));
    await settle();
    await act(async () => {
      useDecoderStore.getState().applyDecodedBatch([received]);
      useDecoderStore.getState().updateCurrentTime(PLAYHEAD_US / 1_000_000);
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    document.body.replaceChildren();
  });

  it("adds an event at the row's own time, not the playhead's", async () => {
    await rightClickRow("0x100");
    await act(async () => button("Add event here")!.click());
    await act(async () => button("Save Event")!.click());

    expect(invoke.mock.calls.find(([cmd]) => cmd === "capture_events_add")?.[1]).toMatchObject({ timestampUs: ROW_US });
  });

  it("offers no event on a row whose frame has not arrived", async () => {
    await rightClickRow("0x200");
    expect(button("Edit in Catalog")).toBeDefined();
    expect(button("Add event here")).toBeUndefined();
  });
});
