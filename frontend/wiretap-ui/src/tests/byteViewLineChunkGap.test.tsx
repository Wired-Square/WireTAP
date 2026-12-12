// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";

const RUST_GAP_AT_9600_BAUD_US = 3645;

const invoke = vi.fn(async (cmd: string, args?: { profile_id?: string | null }) =>
  cmd === "get_line_chunk_gap_us" && args?.profile_id === "serial_9600" ? RUST_GAP_AT_9600_BAUD_US : null,
);
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

const getCaptureBytesPaginated = vi.fn(async () => ({ bytes: [], chunk_starts: [] }));
vi.mock("../api/capture", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api/capture")>()),
  getCaptureBytesPaginated,
  getCaptureMetadataById: vi.fn(async () => null),
  setCaptureFraming: vi.fn(async () => null),
}));

const { useSessionStore } = await import("../stores/sessionStore");
const { useDiscoverySerialStore } = await import("../stores/discoverySerialStore");
const { default: SerialDiscoveryView } = await import("../apps/discovery/views/SerialDiscoveryView");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const initialViewConfig = useDiscoverySerialStore.getState().rawBytesViewConfig;
let root: Root;

async function openByteViewOn(profileId: string) {
  useSessionStore.setState({ sessions: { b_serial: { id: "b_serial", profileId } } } as never);
  root = createRoot(document.createElement("div"));
  await act(async () =>
    root.render(
      <SerialDiscoveryView sessionId="b_serial" bytesCaptureId="cap" byteCount={10} emitsRawBytes useLocalTimezone={false} sessionFramesCaptureId={null} sessionFramesCount={0} />,
    ),
  );
  await act(async () => {});
}

const gapsAskedFor = () => getCaptureBytesPaginated.mock.calls.map((call) => (call as unknown[])[3]);

describe("the Byte view's chunk gap", () => {
  beforeEach(() => {
    getCaptureBytesPaginated.mockClear();
    useDiscoverySerialStore.setState({ rawBytesViewConfig: initialViewConfig, activeTab: "raw" });
  });
  afterEach(() => act(() => root.unmount()));

  it("defaults to the gap Rust derives from the session's line", async () => {
    await openByteViewOn("serial_9600");
    expect(gapsAskedFor().pop()).toBe(RUST_GAP_AT_9600_BAUD_US);
  });

  it("keeps a gap the user has set", async () => {
    useDiscoverySerialStore.setState({ rawBytesViewConfig: { displayMode: "chunked", chunkGapUs: 2500 } });
    await openByteViewOn("serial_9600");
    expect(gapsAskedFor()).toEqual([2500]);
  });
});
