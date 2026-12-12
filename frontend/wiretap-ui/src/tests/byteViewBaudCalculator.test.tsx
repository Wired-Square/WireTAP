// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";

const RUST_BYTE_TIME_8E1_AT_9600_BAUD_US = 1146;

const invoke = vi.fn(async (cmd: string, args?: { profile_id?: string | null; baud?: number }) =>
  cmd === "get_line_byte_time_us" && args?.profile_id === "serial_8e1" && args.baud === 9600 ? RUST_BYTE_TIME_8E1_AT_9600_BAUD_US : null,
);
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

await import("../i18n");
const { default: RawBytesViewDialog } = await import("../apps/discovery/views/serial/RawBytesViewDialog");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;

describe("the Byte view's baud calculator", () => {
  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  it("reads a character's time from Rust, counting the line's parity and stop bits", async () => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () =>
      root.render(
        <RawBytesViewDialog isOpen onClose={() => {}} profileId="serial_8e1" config={{ displayMode: "chunked", chunkGapUs: 1000 }} onApply={() => {}} />,
      ),
    );
    await act(async () => {});
    expect(document.body.textContent).toContain(`1 byte = ${RUST_BYTE_TIME_8E1_AT_9600_BAUD_US}μs`);
  });
});
