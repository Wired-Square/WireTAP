import { describe, it, expect, vi, beforeEach } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { Catalog, Frame } from "../types/catalogModel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

await import("../i18n");
const { default: QueryBuilderPanel } = await import("../apps/query/views/QueryBuilderPanel");
const { useQueryStore } = await import("../apps/query/stores/queryStore");

const frame = (frameId: number, extra: Partial<Frame> = {}) =>
  ({ key: `0x${frameId.toString(16)}`, frameId, protocol: "can", length: 8, isExtended: false, signals: [], ...extra }) as Frame;
const catalog = (...frames: Frame[]) => ({ meta: { name: "c", version: 1 }, protocol: "can", frames }) as unknown as Catalog;
const mirrored = catalog(frame(0x100), frame(0x101, { mirrorOf: "0x100" }));

const canAddToQueue = () => {
  const html = renderToStaticMarkup(
    createElement(QueryBuilderPanel, {
      profileId: "p",
      timeBounds: {} as never,
      onTimeBoundsChange: () => {},
      displayIdFormat: "hex",
    }),
  );
  const [attributes] = html.split("Add to Queue")[0].split("<button").slice(-1)[0].split(">");
  expect(attributes).toContain("class=");
  return !attributes.includes('disabled=""');
};

const pick = (mirrorFrameId: number, sourceFrameId: number) =>
  useQueryStore.getState().updateQueryParams({ mirrorFrameId, sourceFrameId });

describe("a mirror validation from a catalogue's mirrors", () => {
  beforeEach(() => {
    useQueryStore.getState().setCatalog(mirrored);
    useQueryStore.getState().setQueryType("mirror_validation");
    pick(0, 0);
  });

  it("cannot be queued while no mirror is picked", () => {
    expect(canAddToQueue()).toBe(false);
  });

  it("cannot be queued on an id the select does not list", () => {
    pick(0x7ff, 0x100);
    expect(canAddToQueue()).toBe(false);
  });

  it("can be queued once a mirror is picked", () => {
    pick(0x101, 0x100);
    expect(canAddToQueue()).toBe(true);
  });

  it("does not hold back typed ids or another query type", () => {
    useQueryStore.getState().setQueryType("frame_changes");
    expect(canAddToQueue()).toBe(true);
    useQueryStore.getState().setQueryType("mirror_validation");
    useQueryStore.getState().setCatalog(catalog(frame(0x100)));
    expect(canAddToQueue()).toBe(true);
  });
});
