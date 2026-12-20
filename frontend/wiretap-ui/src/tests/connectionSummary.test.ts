import { describe, it, expect } from "vitest";
import i18next, { type TFunction } from "i18next";
import { resources } from "../locales";
import { formatBitrate, summariseConnection } from "../utils/connectionSummary";

const i18n = i18next.createInstance();
await i18n.init({ lng: "en-AU", ns: ["common"], defaultNS: "common", resources, interpolation: { escapeValue: false } });
const t = i18n.t.bind(i18n) as TFunction;

const GS_USB_DEFAULTS = { bitrate: 500_000, listen_only: true, enable_fd: false, data_bitrate: 2_000_000 };

describe("summariseConnection", () => {
  it("shows a CAN adapter's rates, the data phase only when FD is on", () => {
    expect(summariseConnection("gs_usb", {}, GS_USB_DEFAULTS, t)).toEqual({
      details: ["500 Kbit/s"],
      listenOnly: true,
    });
    expect(
      summariseConnection("gs_usb", { bitrate: "1000000", enable_fd: true, listen_only: false }, GS_USB_DEFAULTS, t),
    ).toEqual({ details: ["1 Mbit/s", "FD 2 Mbit/s"], listenOnly: false });
  });

  it("reads slcan's silent mode as listen-only, and a blank field as its default", () => {
    const defaults = { baud_rate: 115_200, bitrate: 500_000, silent_mode: true };
    expect(summariseConnection("slcan", { port: "/dev/tty.usb", bitrate: "" }, defaults, t)).toEqual({
      details: ["/dev/tty.usb", "500 Kbit/s"],
      listenOnly: true,
    });
  });

  it("leaves out a SocketCAN bitrate the system configures", () => {
    expect(summariseConnection("socketcan", {}, { interface: "can0" }, t)).toEqual({
      details: ["can0"],
      listenOnly: null,
    });
  });

  it("writes a serial port's framing the way a terminal does", () => {
    const defaults = { baud_rate: 115_200, data_bits: 8, stop_bits: 1, parity: "none" };
    expect(summariseConnection("serial", { port: "COM3", parity: "even", baud_rate: "9600" }, defaults, t).details)
      .toEqual(["COM3", "9600 8E1"]);
  });

  it("names a network device by host and port", () => {
    expect(summariseConnection("gvret_tcp", { host: "10.0.0.5", port: 23 }, {}, t).details).toEqual(["10.0.0.5:23"]);
    expect(summariseConnection("modbus_tcp", { host: "plc", port: 502, unit_id: 3 }, {}, t).details)
      .toEqual(["plc:502", "unit 3"]);
  });

  it("shows a virtual device's traffic, buses and generator rate", () => {
    const defaults = { traffic_type: "can", interfaces: [{ bus: 0, signal_generator: true, frame_rate_hz: 10 }] };
    const summary = (connection: object) => summariseConnection("virtual", connection, defaults, t).details;

    expect(summary({})).toEqual(["CAN", "1 bus", "10 Hz"]);
    expect(summary({ traffic_type: "canfd", interfaces: [{ frame_rate_hz: 50 }, { frame_rate_hz: "50" }] }))
      .toEqual(["CAN FD", "2 buses", "50 Hz"]);
    expect(summary({ interfaces: [{ frame_rate_hz: 50 }, { frame_rate_hz: 20 }] })).toEqual(["CAN", "2 buses", "mixed rates"]);
    expect(summary({ interfaces: [{ signal_generator: false }] })).toEqual(["CAN", "1 bus", "generator off"]);
  });
});

describe("formatBitrate", () => {
  it("is null for an unset rate", () => {
    expect(formatBitrate(undefined)).toBeNull();
    expect(formatBitrate("")).toBeNull();
    expect(formatBitrate(125_000)).toBe("125 Kbit/s");
  });
});
