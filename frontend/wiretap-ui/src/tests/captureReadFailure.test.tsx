// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach } from "vitest";
import { act } from "react";
import { createRoot } from "react-dom/client";

const READ_FAILED = "The capture could not be read. The rows shown are from the last good read.";
const reads = vi.hoisted(() => ({ fail: false }));
const unreadable = () => Promise.reject(new Error("database is locked"));

const getCaptureFramesPaginatedFiltered = vi.fn(async (_captureId: string, offset: number, limit: number) => {
  if (reads.fail) return unreadable();
  const rows = Array.from({ length: Math.max(0, Math.min(limit, 33 - offset)) }, (_, i) => offset + i);
  return {
    frames: rows.map((row) => ({ protocol: "serial", timestamp_us: row * 1000, frame_id: 0, bus: 0, dlc: 1, bytes: [row] })),
    capture_indices: rows.map((row) => row + 1),
    total_count: 33,
  };
});
const getCaptureBytesPaginated = vi.fn(async () => {
  if (reads.fail) return unreadable();
  return { bytes: [0x41, 0x42].map((byte, i) => ({ byte, timestamp_us: i * 5000, bus: 0 })), chunk_starts: [0] };
});
vi.mock("../api/capture", () => ({
  getCaptureFramesPaginatedFiltered,
  getCaptureFramesTail: vi.fn(),
  getCaptureBytesPaginated,
  getCaptureMetadataById: vi.fn(async () => null),
  findCaptureOffsetForTimestamp: vi.fn(),
  findCaptureBytesOffsetForTimestamp: vi.fn(),
}));
vi.mock("../api/io", () => ({ getCaptureBytesTail: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

await import("../i18n");
const { useDiscoverySerialStore } = await import("../stores/discoverySerialStore");
const { useSessionStore } = await import("../stores/sessionStore");
const { default: FramedDataView } = await import("../apps/discovery/views/serial/FramedDataView");
const { default: ByteView } = await import("../apps/discovery/views/serial/ByteView");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

beforeEach(() => {
  reads.fail = false;
});

describe("a failed capture read", () => {
  it("is shown in a frame view, which keeps the last good rows until a read succeeds", async () => {
    useDiscoverySerialStore.getState().setFramedPageSize(20);
    const host = document.createElement("div");
    const root = createRoot(host);
    const framed = (frameCount: number) =>
      act(async () => useSessionStore.setState({ sessions: { f_serial: { id: "f_serial", framing: { frame_count: frameCount } } } } as never));
    await framed(1);
    await act(async () =>
      root.render(
        <FramedDataView captureId="cap_framed" sessionId="f_serial" onAccept={() => {}} onApplyIdMapping={() => {}} onApplySourceMapping={() => {}} accepted={false} />,
      ),
    );
    const goodRows = host.querySelectorAll("tbody > tr").length;
    expect(goodRows).toBeGreaterThan(0);

    reads.fail = true;
    await framed(2);
    expect(host.textContent).toContain(READ_FAILED);
    expect(host.querySelectorAll("tbody > tr")).toHaveLength(goodRows);

    reads.fail = false;
    await framed(3);
    expect(host.textContent).not.toContain(READ_FAILED);
    act(() => root.unmount());
  });

  it("is shown in the Byte view, which keeps the last good rows until a read succeeds", async () => {
    const host = document.createElement("div");
    const root = createRoot(host);
    const view = (byteCount: number) => (
      <ByteView viewConfig={{ displayMode: "individual", chunkGapUs: 1000 }} bytesCaptureId="cap" byteCount={byteCount} />
    );
    await act(async () => root.render(view(2)));
    expect(host.querySelectorAll("tbody tr")).toHaveLength(2);

    reads.fail = true;
    await act(async () => root.render(view(3)));
    expect(host.textContent).toContain(READ_FAILED);
    expect(host.querySelectorAll("tbody tr")).toHaveLength(2);

    reads.fail = false;
    await act(async () => root.render(view(4)));
    expect(host.textContent).not.toContain(READ_FAILED);
    act(() => root.unmount());
  });
});
