import { describe, it, expect } from "vitest";
import "../i18n";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { narrowTree, searchTree } from "../apps/catalog/tree/searchTree";
import { treeRows } from "../apps/catalog/tree/treeUtils";
import { NAME_KEYED_FRAME_ID } from "../generated/wireConstants";
import type { Catalog, Frame } from "../types/catalogModel";
import type { TomlNode } from "../apps/catalog/types";

const frame = (key: string, frameId: number, rest: Partial<Frame>): Frame =>
  ({ key, frameId, protocol: "can", length: 8, signals: [], ...rest }) as Frame;
const register = (key: string, frameId: number, rest: Partial<Frame> = {}) =>
  frame(key, frameId, { protocol: "modbus", modbusRegisterCount: 1, modbusDeviceAddress: 1, ...rest });

const rowsOf = (frames: Frame[], nodes: Catalog["nodes"] = []) =>
  treeRows(catalogToTree({ meta: { name: "c", version: 1 }, frames, nodes } as unknown as Catalog), null);

const modbus = rowsOf(
  [
    register("ems_control", 13049, {
      modbusRegisterCount: 4,
      signals: [
        { name: "Mode", startBit: 0, bitLength: 16, modbusRegister: 13049, modbusRegisterCount: 1 },
        { name: "Command", startBit: 16, bitLength: 16, modbusRegister: 13050, modbusRegisterCount: 1 },
        { name: "Power", startBit: 32, bitLength: 32, modbusRegister: 13051, modbusRegisterCount: 2 },
      ],
    }),
    register("limits", 13053, { modbusDeviceAddress: 7 }),
  ],
  [{ name: "Inverter", deviceAddress: 1 }, { name: "Meter", deviceAddress: 7 }],
);

const can = rowsOf([
  frame("0x0E0", 0xe0, { name: "Pack", transmitter: "BMS", isExtended: false }),
  frame("0x1000", 0x1000, { isExtended: true }),
  frame("1000", 1000, { isExtended: false }),
  frame("0x18FF50E5", 0x18ff50e5, { isExtended: true }),
]);

const find = (rows: TomlNode[], query: string) => searchTree(rows, query).map((path) => (path[0] === "node" ? path : path.slice(2)).join("."));

describe("finding a register", () => {
  it.each(["13050", "0x32FA", "0x32fa", "32FA", " 13050 "])("finds the signal at it and the frame whose span holds it: %s", (query) => {
    expect(find(modbus, query)).toEqual(["ems_control", "ems_control.signals.1"]);
  });

  it("finds a signal by any register it covers", () => {
    expect(find(modbus, "13052")).toEqual(["ems_control", "ems_control.signals.2"]);
  });

  it("stops at the end of the span", () => {
    expect(find(modbus, "13053")).toEqual(["limits"]);
    expect(find(modbus, "13054")).toEqual([]);
  });

  it("finds part of the displayed digits in either format", () => {
    expect(find(modbus, "0x32F")).toEqual(["ems_control", "ems_control.signals.0", "ems_control.signals.1", "ems_control.signals.2", "limits"]);
    expect(find(modbus, "32F9")).toEqual(["ems_control", "ems_control.signals.0"]);
    expect(find(modbus, "3049")).toEqual(["ems_control", "ems_control.signals.0"]);
  });

  it("takes a 0x prefix as the start of the number", () => {
    expect(find(modbus, "0x2F")).toEqual([]);
    expect(find(modbus, "2F")).not.toEqual([]);
  });
});

describe("finding a frame id", () => {
  it("finds a CAN id in hex, decimal and padded hex", () => {
    for (const query of ["0xE0", "0x0E0", "0E0", "224"]) expect(find(can, query)[0]).toBe("0x0E0");
  });

  it("finds an extended id in hex and decimal", () => {
    for (const query of ["0x18FF50E5", "18ff50e5", String(0x18ff50e5), "0x18FF"]) expect(find(can, query)).toEqual(["0x18FF50E5"]);
  });

  it("tries bare digits both ways", () => {
    expect(find(can, "1000")).toEqual(["0x1000", "1000"]);
    expect(find(can, "0x1000")).toEqual(["0x1000"]);
  });

  it("finds a serial id, and never the stand-in of a frame keyed by name", () => {
    const serial = rowsOf([
      frame("0x20", 0x20, { protocol: "serial" }),
      frame("heartbeat", NAME_KEYED_FRAME_ID, { protocol: "serial", name: "heartbeat" }),
    ]);
    expect(find(serial, "32")).toEqual(["0x20"]);
    expect(find(serial, "FFFFFFFF")).toEqual([]);
    expect(find(serial, "4294967295")).toEqual([]);
    expect(find(serial, "heart")).toEqual(["heartbeat"]);
  });

  it("steps to exact matches before part matches", () => {
    const rows = rowsOf([frame("0x1123", 0x1123, { isExtended: true }), frame("0x123", 0x123, {}), frame("0x1234", 0x1234, { isExtended: true })]);
    expect(find(rows, "123")).toEqual(["0x123", "0x1123", "0x1234"]);
  });
});

describe("finding a device address", () => {
  it("finds its frames and its node when it is the whole query, after any id of that number", () => {
    const rows = rowsOf([register("status", 100, { modbusDeviceAddress: 7 }), register("first", 7)], [{ name: "Meter", deviceAddress: 7 }]);
    expect(find(rows, "7")).toEqual(["first", "status", "node.Meter"]);
    expect(find(rows, "0x07")).toEqual(["first", "status", "node.Meter"]);
  });

  it("is not found as part of a longer or shorter number", () => {
    const rows = rowsOf([register("status", 100, { modbusDeviceAddress: 247 })]);
    expect(find(rows, "24")).toEqual([]);
    expect(find(rows, "2470")).toEqual([]);
    expect(find(rows, "247")).toEqual(["status"]);
    expect(find(rows, "F7")).toEqual(["status"]);
  });
});

describe("finding a UDS request", () => {
  const uds = rowsOf([
    frame("vin", 0x22f190, { protocol: "uds", udsRequest: [0x22, 0xf1, 0x90] }),
    frame("pack", 0x220100, { protocol: "uds", udsRequest: [0x22, 0x01, 0x00] }),
  ]);

  it.each(["22F190", "22 F1 90", "22 f1 90", "0x22F190", "F190", "22F", "22 F1"])("with or without spaces: %s", (query) => {
    expect(find(uds, query)).toEqual(["vin"]);
  });

  it("matches from the start of a byte, and not the packed number in decimal", () => {
    expect(find(uds, "2F1")).toEqual([]);
    expect(find(uds, String(0x22f190))).toEqual([]);
  });
});

describe("finding a name", () => {
  it("finds keys, CAN frame names, signals and transmitters in any case", () => {
    expect(find(modbus, "COMM")).toEqual(["ems_control.signals.1"]);
    expect(find(modbus, "invert")).toEqual(["node.Inverter"]);
    expect(find(can, "pack")).toEqual(["0x0E0"]);
    expect(find(can, "bms")).toEqual(["0x0E0"]);
  });

  it("finds no heading, and nothing for a blank query", () => {
    for (const query of ["meta", "modbus", "  ", ""]) expect(find(modbus, query)).toEqual([]);
  });
});

describe("narrowing the tree", () => {
  const shape = (nodes: TomlNode[]): unknown[] => nodes.map((n) => (n.children ? [n.key, shape(n.children)] : n.key));

  it("keeps the matches and their ancestors, in the tree's own order", () => {
    expect(shape(narrowTree(modbus, searchTree(modbus, "13050")))).toEqual([["modbus", [["ems_control", ["Command"]]]]]);
    expect(shape(narrowTree(can, searchTree(can, "1000")))).toEqual([["can", ["0x1000", "1000"]]]);
  });

  it("leaves the tree it was given alone", () => {
    const before = JSON.stringify(modbus);
    narrowTree(modbus, searchTree(modbus, "13050"));
    expect(JSON.stringify(modbus)).toBe(before);
  });
});
