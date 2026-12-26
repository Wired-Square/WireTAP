// @vitest-environment jsdom

import { describe, it, expect, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));

await import("../i18n");
const { default: QueuePanel } = await import("../apps/query/views/QueuePanel");
const { useQueryStore } = await import("../apps/query/stores/queryStore");
import type { QueryItem } from "../api/query";

describe("a waiting query's submitted time", () => {
  it.each([
    [new Date(2026, 0, 2, 0, 5, 9), "00:05:09"],
    [new Date(2026, 0, 2, 9, 3, 0), "09:03:00"],
    [new Date(2026, 0, 2, 23, 59, 59), "23:59:59"],
  ])("is a 24-hour local clock time", (submitted, clock) => {
    const query = {
      id: "q",
      label: "Query",
      status: "pending",
      submitted_at_ms: submitted.getTime(),
      spec: { start_us: null, end_us: null },
    } as QueryItem;
    useQueryStore.setState({ queue: [query] });
    const markup = renderToStaticMarkup(<QueuePanel onSelectQuery={() => {}} onRemoveQuery={() => {}} />);
    expect(markup.match(/\d+:\d+:\d+[^<]*/)?.[0]).toBe(clock);
  });
});
