// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => new Promise(() => {})) }));
vi.mock("../generated/protocolTraits", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../generated/protocolTraits")>()),
  FRAME_PROTOCOLS: ["serial", "can"],
}));

import CsvColumnMapperDialog from "../dialogs/csv-column-mapper/CsvColumnMapperDialog";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("The CSV import's protocol list", () => {
  let root: Root;
  afterEach(() => act(() => root.unmount()));

  it("offers the protocols Rust says a frame can carry", async () => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () =>
      root.render(
        <CsvColumnMapperDialog isOpen filePath="/tmp/trace.csv" sessionId="f_1" onCancel={() => {}} onImportComplete={() => {}} />,
      ),
    );

    const offered = [...document.querySelectorAll("select")]
      .map((s) => [...s.options].map((o) => o.value))
      .find((values) => values.includes("can"));
    expect(offered).toEqual(["serial", "can"]);
  });
});
