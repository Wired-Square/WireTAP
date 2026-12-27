// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));

import CaptureList from "../dialogs/io-source-picker/CaptureList";
import type { CaptureMetadata } from "../api/capture";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const capture = (id: string, uploadable: boolean): CaptureMetadata => ({
  id,
  kind: "frames",
  name: id,
  count: 1,
  start_time_us: 1,
  end_time_us: 2,
  created_at: 1,
  is_streaming: false,
  owning_session_id: null,
  persistent: false,
  buses: [],
  uploadable,
});

describe("Send to backend in the capture list", () => {
  let root: Root;
  afterEach(() => act(() => root.unmount()));

  it("is disabled for a capture the metadata says cannot be uploaded", () => {
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    act(() =>
      root.render(
        <CaptureList
          captures={[capture("can_only", true), capture("modbus", false)]}
          selectedCaptureId={null}
          checkedSourceId={null}
          onSelectCapture={() => {}}
          onDeleteCapture={() => {}}
          onClearAllCaptures={() => {}}
        />,
      ),
    );

    const uploads = [...host.querySelectorAll("svg.lucide-cloud-upload")].map((icon) => icon.closest("button")!);
    expect(uploads.map((b) => [b.disabled, b.title])).toEqual([
      [false, "Send to backend"],
      [true, "Only a capture of CAN frames alone can be sent to a backend"],
    ]);
  });
});
