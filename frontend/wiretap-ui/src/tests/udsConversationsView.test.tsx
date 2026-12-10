// @vitest-environment jsdom

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import "../i18n";
import type { UdsBusConversation, UdsConversations, UdsExchange, UdsTraffic } from "../api/uds";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));

const { default: UdsConversationsResultView } = await import("../apps/discovery/views/tools/UdsConversationsResultView");
const { useDiscoveryToolboxStore } = await import("../stores/discoveryToolboxStore");
type UdsConversationsResult = import("../stores/discoveryToolboxStore").UdsConversationsResult;

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const T0 = 1_700_000_000_000_000;
const captureWindow = { captureId: "c1" };

const exchange = (request: number[], name: string, outcome: UdsExchange["transaction"]["outcome"], negative: string | null = null): UdsExchange => ({
  name,
  safety: "readOnly",
  negative,
  transaction: { request, requestedAtUs: T0, pendingResponses: 0, outcome },
});

const conversation = (tester: number, ecu: number, exchanges: UdsExchange[]): UdsBusConversation => ({
  bus: 0,
  parties: {
    extended: false,
    tester: { id: tester, addressByte: null },
    ecu: { id: ecu, addressByte: null },
    exchanges: exchanges.length,
    negative: 0,
    pending: 0,
    flowControlledRequests: 0,
    flowControlledResponses: 0,
  },
  transcript: { exchanges, unsolicited: [], notices: [] },
});

const traffic: UdsTraffic = {
  conversations: [
    conversation(0x7e0, 0x7e8, [
      exchange([0x22, 0xf1, 0x90], "ReadDataByIdentifier DID 0xF190", { kind: "answered", response: [0x62, 0xf1, 0x90, 0x35], latencyUs: 2_000 }),
      exchange([0x22, 0xbe, 0xef], "ReadDataByIdentifier DID 0xBEEF", { kind: "answered", response: [0x7f, 0x22, 0x31], latencyUs: 1_200 }, "requestOutOfRange (0x31)"),
      exchange([0x3e, 0x80], "TesterPresent", { kind: "suppressed" }),
    ]),
    conversation(0x7e1, 0x7e9, [exchange([0x10, 0x03], "DiagnosticSessionControl session 0x03", { kind: "timedOut" })]),
  ],
  unsettled: [
    {
      bus: 0,
      unsettled: {
        extended: false,
        endpoint: { id: 0x700, addressByte: null },
        side: "tester",
        candidates: [{ id: 0x708, addressByte: null }, { id: 0x709, addressByte: null }],
      },
    },
  ],
};

let root: Root;
let container: HTMLDivElement;
const onClose = vi.fn();

function render(result: UdsConversationsResult) {
  act(() => root.render(<UdsConversationsResultView result={result} useLocalTimezone={false} onClose={onClose} />));
}

const sections = () => [...container.querySelectorAll("section")];
const transcriptRows = () => [...sections()[sections().length - 1].querySelectorAll("tbody tr")].map((row) => row.textContent);

beforeEach(() => {
  invoke.mockReset();
  container = document.body.appendChild(document.createElement("div"));
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  document.body.innerHTML = "";
});

describe("UDS Conversations view", () => {
  it("lists each settled conversation with its tester and ECU", () => {
    render({ window: captureWindow, state: "ready", traffic, catalog: null });
    const rows = [...sections()[0].querySelectorAll("tbody tr")].map((row) => row.textContent);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toContain("0x7E0");
    expect(rows[0]).toContain("0x7E8");
    expect(rows[1]).toContain("0x7E1");
  });

  it("sets unsettled ids apart, their partners as possibilities", () => {
    render({ window: captureWindow, state: "ready", traffic, catalog: null });
    const conversations = sections()[0].textContent!;
    expect(conversations).not.toContain("0x700");
    const card = [...container.querySelectorAll(".card")].find((c) => c.textContent!.includes("possibilities, not findings"))!;
    expect(card).toBeDefined();
    expect(card.textContent).toContain("0x700");
    expect(card.textContent).toContain("Possible partners");
    expect([...card.querySelectorAll(".badge")].map((b) => b.textContent)).toEqual(["0x708", "0x709"]);
  });

  it("shows the first conversation's transcript, and another's once picked", () => {
    render({ window: captureWindow, state: "ready", traffic, catalog: null });
    const rows = transcriptRows();
    expect(rows).toHaveLength(3);
    expect(rows[0]).toContain("22 F1 90");
    expect(rows[0]).toContain("ReadDataByIdentifier DID 0xF190");
    expect(rows[0]).toContain("Read-only");
    expect(rows[0]).toContain("Positive");
    expect(rows[0]).toContain("62 F1 90 35");
    expect(rows[0]).toContain("0.002s");
    expect(rows[1]).toContain("Negative: requestOutOfRange (0x31)");
    expect(rows[2]).toContain("No answer asked for");

    const second = sections()[0].querySelectorAll("tbody tr")[1] as HTMLElement;
    act(() => second.click());
    expect(second.getAttribute("aria-current")).toBe("true");
    expect(transcriptRows()).toEqual([expect.stringContaining("Timed out")]);
  });

  it("says when the capture holds no UDS", () => {
    render({ window: captureWindow, state: "ready", traffic: { conversations: [], unsettled: [] }, catalog: null });
    expect(container.textContent).toContain("No UDS in this capture");
    expect(container.querySelector("table")).toBeNull();
  });

  it("shows a failed read, and retries it", async () => {
    render({ window: captureWindow, state: "failed", error: "Failed to read the capture: gone" });
    const alert = container.querySelector(".alert")!;
    expect(alert.textContent).toContain("Failed to read the capture: gone");

    invoke.mockResolvedValue({ traffic, catalog: null });
    await act(async () => (alert.querySelector("button") as HTMLButtonElement).click());
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("uds_conversations_cmd", { capture_id: "c1", newest: undefined }),
    );
  });

  it("names a catalogued read: its catalogue, a declared tunnel, names, a declared class and decoded values", () => {
    const vendor = exchange([0xba, 0x01], "Unknown service 0xBA", { kind: "answered", response: [0x7f, 0xba, 0x11], latencyUs: 900 }, "serviceNotSupported (0x11)");
    vendor.safety = "destructive";
    const signal = (name: string, display: string, unit: string | null) => ({
      display, format: null, muxValue: null, name, scaled: 0, unit, value: 0,
    });
    const read = exchange([0x22, 0x01, 0x00], "ReadDataByIdentifier DID 0x0100", { kind: "answered", response: [0x62, 0x01, 0x00, 0x0f, 0xa0], latencyUs: 900 });
    read.catalogued = {
      frame: "pack_voltage", frameName: "Pack voltage", service: null, declaredSafety: null, session: null,
      securityLevel: null, refusal: null, dtcs: [],
      records: [{ frame: "pack_voltage", name: "Pack voltage", side: "response", signals: [signal("PackVoltage", "400", "V")] }],
    };
    vendor.catalogued = {
      frame: null, frameName: null, service: "Vendor log read", declaredSafety: "readOnly", session: null,
      securityLevel: null, refusal: "Pack too hot", dtcs: [], records: [],
    };
    const declared = { ...conversation(0x7e2, 0x7ea, [read, vendor]), channel: { key: "0x7E2", node: "PCS", detected: false } };
    render({ window: captureWindow, state: "ready", traffic: { conversations: [declared], unsettled: [] }, catalog: "uds-pack.toml" });

    expect(container.textContent).toContain("Named by uds-pack.toml");
    const conversationRow = sections()[0].querySelector("tbody tr")!.textContent;
    expect(conversationRow).toContain("PCS");
    expect(conversationRow).toContain("Declared");
    const [first, second] = transcriptRows();
    expect(first).toContain("Pack voltage");
    expect(first).toContain("PackVoltage 400 V");
    expect(second).toContain("Vendor log read");
    expect(second).toContain("Destructive");
    expect(second).toContain("Catalogue says Read-only");
    expect(second).toContain("Negative: serviceNotSupported (0x11) (Pack too hot)");
  });

  it("shows a read in progress", () => {
    render({ window: captureWindow, state: "loading" });
    expect(container.textContent).toContain("Reading UDS conversations…");
  });
});

describe("runUdsConversations", () => {
  const slot = () => useDiscoveryToolboxStore.getState().toolbox.udsConversationsResults;

  it("holds the answer for the window it read", async () => {
    invoke.mockResolvedValue({ traffic, catalog: "pack.toml" });
    await useDiscoveryToolboxStore.getState().runUdsConversations({ captureId: "c1", newest: 500 });
    expect(invoke).toHaveBeenCalledWith("uds_conversations_cmd", { capture_id: "c1", newest: 500 });
    expect(slot()).toEqual({ window: { captureId: "c1", newest: 500 }, state: "ready", traffic, catalog: "pack.toml" });
  });

  it("holds the error when the read fails", async () => {
    invoke.mockRejectedValue("Failed to read the capture: gone");
    await useDiscoveryToolboxStore.getState().runUdsConversations(captureWindow);
    expect(slot()).toEqual({ window: captureWindow, state: "failed", error: "Failed to read the capture: gone" });
  });

  it("drops an answer a newer read has overtaken", async () => {
    let answerFirst!: (read: UdsConversations) => void;
    invoke.mockReturnValueOnce(new Promise((resolve) => (answerFirst = resolve)));
    const first = useDiscoveryToolboxStore.getState().runUdsConversations({ captureId: "old" });
    invoke.mockResolvedValueOnce({ traffic, catalog: null });
    await useDiscoveryToolboxStore.getState().runUdsConversations({ captureId: "new" });
    answerFirst({ traffic: { conversations: [], unsettled: [] }, catalog: null });
    await first;
    expect(slot()).toMatchObject({ window: { captureId: "new" }, state: "ready", traffic });
  });
});
