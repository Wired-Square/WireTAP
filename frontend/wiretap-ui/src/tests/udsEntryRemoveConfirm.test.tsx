// @vitest-environment jsdom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, it, expect } from "vitest";
import "../i18n";
import UdsTablesSection from "../apps/catalog/views/UdsTablesSection";
import type { UdsTables } from "../types/catalogModel";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("removing a UDS table entry", () => {
  it("asks to remove it, not to delete it", async () => {
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    const tables = { sessions: { "3": { name: "Extended" } } } as unknown as UdsTables;
    await act(async () => root.render(<UdsTablesSection tables={tables} node={null} onEditEntry={() => {}} onRemoveEntry={() => {}} />));
    await act(async () => (document.querySelector('[title="Remove entry"]') as HTMLElement).click());

    const body = document.querySelector('[role="dialog"] p')?.textContent ?? "";
    expect(body).toMatch(/remove/i);
    expect(body).not.toMatch(/delete/i);
    await act(async () => root.unmount());
  });
});
