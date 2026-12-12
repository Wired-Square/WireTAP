// @vitest-environment jsdom

import { describe, it, expect, vi, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

import ContextMenu from "../components/ContextMenu";
import { useColumnVisibilityMenuItems } from "../apps/discovery/components/frameContextMenuItems";
import { useDiscoveryUIStore } from "../stores/discoveryUIStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

function ColumnMenu() {
  return <ContextMenu items={useColumnVisibilityMenuItems()} position={{ x: 0, y: 0 }} onClose={() => {}} />;
}

describe("the Discovery tables' column menu", () => {
  let root: Root;
  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  it("marks each column that is on with a check and leaves the others unmarked but aligned", () => {
    useDiscoveryUIStore.setState({ showRefColumn: true, showBusColumn: false, showAsciiColumn: true, showSourceColumn: false });
    root = createRoot(document.createElement("div"));
    act(() => root.render(<ColumnMenu />));

    const items = [...document.querySelectorAll<HTMLElement>('[role="menuitemcheckbox"]')];
    expect(items.map((item) => item.getAttribute("aria-checked"))).toEqual(["true", "false", "true", "false"]);
    expect(items.map((item) => !!item.querySelector(".menu__icon svg"))).toEqual([true, false, true, false]);
    expect(items.every((item) => item.querySelector(".menu__icon"))).toBe(true);
  });
});
