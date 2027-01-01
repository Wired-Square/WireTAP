// @vitest-environment jsdom
// Copyright 2026 Wired Square Pty Ltd

import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import FlashNotification from "../components/FlashNotification";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it("goes on time although its app renders again every second", () => {
  vi.useFakeTimers();
  const dismissed = vi.fn();
  const root = createRoot(document.createElement("div"));
  const render = () =>
    act(() => root.render(<FlashNotification message="Saved" duration={2000} onDismiss={() => dismissed()} />));
  render();
  act(() => void vi.advanceTimersByTime(1000));
  render();
  act(() => void vi.advanceTimersByTime(1000));
  expect(dismissed).toHaveBeenCalledTimes(1);
  act(() => root.unmount());
  vi.useRealTimers();
});
