// @vitest-environment jsdom

import { describe, it, expect, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";
import TimelineScrubber from "../components/TimelineScrubber";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const event = (label: string, timeUs: number, durationUs = 0) => ({ id: label, label, timeUs, durationUs });

describe("events on the scrubber", () => {
  let root: Root;
  afterEach(() => act(() => root.unmount()));

  it("draws only the events that touch the loaded window, cut to it", () => {
    const host = document.createElement("div");
    root = createRoot(host);
    const items = [
      event("before", 50),
      event("ends before", 20, 60),
      event("runs in", 50, 100),
      event("first", 100),
      event("inside", 150),
      event("last", 200),
      event("after", 250),
    ];
    act(() => root.render(<TimelineScrubber minTimeUs={100} maxTimeUs={200} markers={{ items }} />));

    const drawn = [...host.querySelectorAll("button")].map((b) => [b.title, b.style.left, b.style.width]);
    expect(drawn).toEqual([
      ["runs in", "0%", "50%"],
      ["first", "0%", ""],
      ["inside", "50%", ""],
      ["last", "100%", ""],
    ]);
  });
});
