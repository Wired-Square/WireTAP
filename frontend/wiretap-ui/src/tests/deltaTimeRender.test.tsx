import { describe, it, expect } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { renderDeltaNode } from "../utils/timeFormat";

const deltaText = (deltaUs: number) => renderToStaticMarkup(<>{renderDeltaNode(deltaUs)}</>).replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();

describe("renderDeltaNode", () => {
  it("truncates the seconds to the millisecond, leaving the rest to the microseconds", () => {
    expect(deltaText(2_500)).toBe("0.002s 500µs");
    expect(deltaText(1_999_999)).toBe("1.999s 999µs");
  });

  it("shows a whole millisecond with no microsecond remainder", () => {
    expect(deltaText(3_000)).toBe("0.003s 000µs");
  });
});
