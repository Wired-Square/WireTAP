// @vitest-environment jsdom

import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import { act, createRef, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import * as icons from "../components/icons";
import { Check, CloudUpload, Loader2, Play, Sun, type Glyph } from "../components/icons";
import { exportSvgElementAsSvg } from "../apps/dashboard/utils/dashboardExportImage";
import { saveCatalog } from "../api/catalog";

vi.mock("../api/catalog", () => ({ saveCatalog: vi.fn(), saveBinaryFile: vi.fn() }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  root = createRoot(host);
});

afterEach(() => act(() => root.unmount()));

function draw(node: ReactNode): SVGSVGElement {
  act(() => root.render(node));
  return host.querySelector("svg")!;
}

const attributes = (svg: SVGSVGElement, ...names: string[]) => names.map((name) => svg.getAttribute(name));

describe("a library glyph", () => {
  it("draws a 24 px stroked outline by default", () => {
    const names = [
      "viewBox", "width", "height", "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "aria-hidden",
    ];
    expect(attributes(draw(<Check />), ...names)).toEqual([
      "0 0 24 24", "24", "24", "none", "currentColor", "2", "round", "round", "true",
    ]);
  });

  it("takes the props call sites pass", () => {
    const svg = draw(<Play size={12} strokeWidth={3} fill="currentColor" className="w-3" style={{ opacity: 0.5 }} />);
    expect(attributes(svg, "width", "height", "stroke-width", "fill", "class")).toEqual([
      "12", "12", "3", "currentColor", "w-3",
    ]);
    expect(svg.style.opacity).toBe("0.5");
  });

  it("is exposed to assistive technology once labelled", () => {
    const svg = draw(<Check role="img" aria-label="Saved" />);
    expect(attributes(svg, "aria-hidden", "role", "aria-label")).toEqual([null, "img", "Saved"]);
  });

  it("hands its ref the svg", () => {
    const ref = createRef<SVGSVGElement>();
    const svg = draw(<Check ref={ref} />);
    expect(svg).toBeInstanceOf(SVGSVGElement);
    expect(ref.current).toBe(svg);
  });

  it("spins by class", () => {
    const svg = draw(<Loader2 className="w-4 animate-spin" />);
    expect(svg.classList.contains("animate-spin")).toBe(true);
    expect(svg.innerHTML).toContain("<path");
  });

  it("exports as a self-contained svg", async () => {
    await exportSvgElementAsSvg(draw(<Sun strokeWidth={1.75} />), "sun.svg");
    const [, text] = vi.mocked(saveCatalog).mock.calls[0];
    const saved = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
    expect(saved.namespaceURI).toBe("http://www.w3.org/2000/svg");
    expect(saved.getAttribute("stroke-width")).toBe("1.75");
    expect(saved.querySelectorAll("circle, path")).toHaveLength(2);
    expect(saved.querySelector("use")).toBeNull();
  });
});

describe("the icons module", () => {
  it("gives each library drawing one component, whatever names share it", () => {
    const byDrawing = new Map<string, Set<Glyph>>();
    for (const Icon of Object.values(icons)) {
      const drawing = draw(<Icon />).innerHTML;
      byDrawing.set(drawing, (byDrawing.get(drawing) ?? new Set()).add(Icon));
    }
    expect(byDrawing.size).toBeGreaterThan(0);
    expect([...byDrawing.values()].filter((components) => components.size > 1)).toEqual([]);
    expect(icons.UploadCloud).toBe(CloudUpload);
  });
});
