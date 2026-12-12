// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type uPlot from "uplot";
import "../i18n";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve()) }));
vi.mock("../hooks/useSettings", () => ({ useSettings: () => ({ settings: null }) }));

const built = vi.hoisted(() => [] as uPlot.Options[]);
vi.mock("uplot", () => ({
  default: class {
    constructor(opts: uPlot.Options) {
      built.push(opts);
    }
    destroy() {}
    setData() {}
  },
}));

import LineChartPanel from "../apps/dashboard/views/panels/line-chart/LineChartPanel";
import type { DashboardPanel } from "../stores/dashboardStore";

Object.assign(globalThis, {
  IS_REACT_ACT_ENVIRONMENT: true,
  ResizeObserver: class {
    observe() {}
    disconnect() {}
  },
});

const APPROX_CHAR_WIDTH_PX = 7;

async function lineChartTimeAxis() {
  const panel = {
    id: "c", type: "line-chart", title: "", minValue: 0, maxValue: 100,
    signals: [{ frameId: 0x100, signalName: "Speed", colour: "#ff0000" }],
  } as DashboardPanel;
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<LineChartPanel panel={panel} />));
  return built[built.length - 1].axes![0];
}

let root: Root;

describe("a dashboard line chart's time axis over a two-minute span", () => {
  afterEach(() => act(() => root.unmount()));

  const start = new Date(2026, 10, 4, 14, 13, 0).getTime() / 1000;
  const tenSecondTicks = Array.from({ length: 13 }, (_, i) => start + i * 10);

  it("shows the date once, alone on its own row, and keeps the time labels apart", async () => {
    const axis = await lineChartTimeAxis();
    expect(axis.values).toBeTypeOf("function");
    const labels = (axis.values as (u: uPlot, splits: number[], axisIdx: number, space: number, incr: number) => string[])(
      {} as uPlot, tenSecondTicks, 0, 70, 10,
    );

    const [first, ...rest] = labels;
    const [, dateRow] = first.split("\n");
    expect(dateRow).toBe(new Date(start * 1000).toLocaleDateString("en-AU"));
    expect(rest.every((label) => !label.includes("\n"))).toBe(true);

    const timeRow = labels.map((label) => label.split("\n")[0]);
    expect(new Set(timeRow).size).toBe(timeRow.length);
    expect(axis.space).toBeGreaterThan(Math.max(...timeRow.map((label) => label.length)) * APPROX_CHAR_WIDTH_PX);
  });
});
