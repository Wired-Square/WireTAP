// ui/src/apps/catalog/views/frameEditUtils.ts

import type { ProtocolConfig } from "../types";
import type { Catalog, Frame, Protocol } from "../../../types/catalogModel";
import type { FrameFields } from "../../../types/catalogEdit";
import type { FrameEditFields } from "./FrameEditView";
import { byteToHex, hexToBytes, spacedHex } from "../../../utils/byteUtils";

export function defaultFrameConfig(protocol: Protocol): ProtocolConfig {
  switch (protocol) {
    case "can":
      return { protocol, id: "" };
    case "modbus":
      return { protocol, register_type: "holding" };
    case "serial":
      return { protocol, frame_id: "" };
    case "uds":
      return { protocol, key: "", request: "", side: "response" };
  }
}

export function createDefaultFrameFields(protocol: Protocol): FrameEditFields {
  return {
    protocol,
    config: defaultFrameConfig(protocol),
    base: { length: protocol === "can" ? 8 : protocol === "modbus" ? 1 : 0 },
    modbusFrameKey: protocol === "modbus" ? "" : undefined,
  };
}

export function frameDefaultInterval(catalog: Catalog | null, protocol: Protocol): number | undefined {
  return (protocol === "can" ? catalog?.can?.defaultInterval : protocol === "modbus" ? catalog?.modbus?.defaultInterval : undefined) ?? undefined;
}

/** The frame's own `extended`, unset where the model took the default or the id's width. */
export function ownExtended(frame: Frame): boolean | undefined {
  return frame.inheritedFields?.includes("extended") ? undefined : frame.isExtended ?? undefined;
}

/** The form for an existing frame, every value as the model resolves it. */
export function frameEditFieldsFor(frame: Frame, catalog: Catalog | null): FrameEditFields {
  const { protocol } = frame;
  if (protocol === "uds") return udsEditFieldsFor(frame);
  const base = {
    length: protocol === "modbus" ? frame.modbusRegisterCount ?? 1 : frame.length,
    transmitter: frame.transmitter ?? undefined,
    interval: frame.interval ?? undefined,
    notes: frame.notes,
  };
  const isIntervalInherited =
    !!frame.inheritedFields?.includes("interval") && frameDefaultInterval(catalog, protocol) !== undefined;
  switch (protocol) {
    case "can":
      return {
        protocol,
        base,
        isIntervalInherited,
        config: {
          protocol,
          id: frame.key,
          extended: frame.isExtended ?? undefined,
          fd: frame.isFd ?? undefined,
          bus: frame.bus ?? undefined,
          copy: frame.copyFrom ?? undefined,
          mirror_of: frame.mirrorOf ?? undefined,
        },
      };
    case "modbus":
      return {
        protocol,
        base,
        isIntervalInherited,
        modbusFrameKey: frame.key,
        config: {
          protocol,
          register_number: frame.frameId,
          node_address: ownNodeAddress(frame, catalog),
          register_type: frame.modbusRegisterType ?? "holding",
        },
      };
    case "serial":
      return { protocol, base, isIntervalInherited, config: { protocol, frame_id: frame.key } };
  }
}

function udsEditFieldsFor(frame: Frame): FrameEditFields {
  return {
    protocol: "uds",
    base: { length: frame.length, notes: frame.notes },
    config: {
      protocol: "uds",
      key: frame.key,
      name: frame.name === frame.key ? undefined : frame.name ?? undefined,
      node: frame.udsNode ?? undefined,
      request: spacedHex(frame.udsRequest ?? []),
      side: frame.udsSide ?? "response",
      response: frame.udsResponse ? spacedHex(frame.udsResponse) : undefined,
      sessions: frame.udsSessions?.length ? spacedHex(frame.udsSessions) : undefined,
      security: frame.udsSecurity == null ? undefined : byteToHex(frame.udsSecurity),
    },
  };
}

/** The model resolves a register's slave without saying whether the frame names
 *  one; an address the legacy fallback would not give must be the frame's own. */
function ownNodeAddress(frame: Frame, catalog: Catalog | null): number | undefined {
  const fallback = catalog?.modbus?.deviceAddress ?? 1;
  return frame.modbusNode || frame.modbusDeviceAddress !== fallback ? frame.modbusDeviceAddress ?? undefined : undefined;
}

export function frameKeyOf(fields: FrameEditFields): string {
  const { config } = fields;
  switch (config.protocol) {
    case "can":
      return config.id.trim();
    case "modbus":
      return fields.modbusFrameKey?.trim() ?? "";
    case "serial":
      return config.frame_id?.trim() ?? "";
    case "uds":
      return config.key.trim();
  }
}

/** What the form asks the frame to say; the crate decides what is written. */
export function frameFieldsOf(fields: FrameEditFields): FrameFields {
  const { base, config } = fields;
  const common: FrameFields = {
    length: base.length,
    transmitter: base.transmitter,
    intervalMs: fields.isIntervalInherited ? undefined : base.interval,
    notes: base.notes,
  };
  switch (config.protocol) {
    case "can":
      return { ...common, extended: config.extended, fd: config.fd, bus: config.bus, copy: config.copy, mirrorOf: config.mirror_of };
    case "modbus":
      return { ...common, registerNumber: config.register_number, nodeAddress: config.node_address, registerType: config.register_type };
    case "serial":
      return common;
    case "uds":
      return {
        length: base.length,
        notes: base.notes,
        name: config.name,
        node: config.node,
        request: config.request,
        side: config.side,
        response: config.response,
        session: hexToBytes(config.sessions ?? ""),
        security: config.security ? hexToBytes(config.security)[0] : undefined,
      };
  }
}

export function isFrameFieldsValid(fields: FrameEditFields): boolean {
  return frameKeyOf(fields) !== "";
}
