// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CanConfigFields } from "./CanConfigFields";
import type { CapabilityName } from "./CapabilityName";
import type { CapabilitySource } from "./CapabilitySource";
import type { CommandStep } from "./CommandStep";
import type { DeviceBattery } from "./DeviceBattery";
import type { DeviceFields } from "./DeviceFields";
import type { DeviceLimits } from "./DeviceLimits";
import type { DeviceMeter } from "./DeviceMeter";
import type { DeviceModel } from "./DeviceModel";
import type { DeviceSolar } from "./DeviceSolar";
import type { DeviceSolarTotal } from "./DeviceSolarTotal";
import type { FrameFields } from "./FrameFields";
import type { MetaFields } from "./MetaFields";
import type { ModbusConfigFields } from "./ModbusConfigFields";
import type { MuxFields } from "./MuxFields";
import type { Protocol } from "./Protocol";
import type { SerialConfigFields } from "./SerialConfigFields";
import type { SignalFields } from "./SignalFields";
import type { SignalRef } from "./SignalRef";
import type { TriedOn } from "./TriedOn";
import type { TunnelFields } from "./TunnelFields";
import type { UdsConfigFields } from "./UdsConfigFields";
import type { UdsEntryFields } from "./UdsEntryFields";
import type { UdsTableName } from "./UdsTableName";

/**
 * One comment-preserving edit, as an edit request's params carry it
 * (internally tagged on `op`); an extra `content` param is ignored. Its fields,
 * and its field sets', are camelCase, and their snake_case names are read too.
 */
export type EditOp = { "op": "SetTable", path: Array<string>, value: { [key in string]: unknown }, managedKeys?: Array<string>, replaceContents?: boolean, sortParentNumeric?: boolean, skipIfExists?: boolean, errorIfExists?: boolean, } | { "op": "UpsertFrame", protocol: string, key: string, value: { [key in string]: unknown }, managedKeys?: Array<string>, renameFrom?: string | null, initialSignals?: Array<{ [key in string]: unknown }>, } | { "op": "UpsertArrayItem", arrayPath: Array<string>, value: { [key in string]: unknown }, index?: number | null, sortKeys?: Array<string>, } | { "op": "RemoveArrayItem", arrayPath: Array<string>, index: number, removeIfEmpty?: boolean, } | { "op": "RenameKey", parentPath: Array<string>, old: string, new: string, setValue?: { [key in string]: unknown } | null, managedKeys?: Array<string>, sortNumeric?: boolean, updateTransmitterRefs?: boolean, errorIfExists?: boolean, } | { "op": "DeleteAtPath", path: Array<string>, sortParentNumeric?: boolean, } | { "op": "UpsertSignal", ownerPath: Array<string>, index?: number | null, signal: SignalFields, } | { "op": "SetFrame", protocol: Protocol, key: string, renameFrom?: string | null, frame: FrameFields, } | { "op": "AddFrame", protocol: Protocol, key: string, frame: FrameFields, } | { "op": "SetMux", ownerPath: Array<string>, mux: MuxFields, } | { "op": "SetMeta", meta: MetaFields, } | { "op": "SetCanConfig", config: CanConfigFields, } | { "op": "SetSerialConfig", config: SerialConfigFields, } | { "op": "SetModbusConfig", config: ModbusConfigFields, } | { "op": "SetTunnel", key: string, tunnel?: TunnelFields | null, } | { "op": "SetUdsConfig", config: UdsConfigFields, } | { "op": "SetUdsEntry", node?: string | null, table: UdsTableName, key: number, entry?: UdsEntryFields | null, } | { "op": "SetNodeAddress", node: string, address?: number | null, } | { "op": "SetDevice", node: string, device: DeviceFields, } | { "op": "SetDeviceIdentify", node: string, identify?: SignalRef | null, } | { "op": "SetDeviceModel", node: string, name: string, renameFrom?: string | null, model?: DeviceModel | null, } | { "op": "SetDeviceBattery", node: string, battery?: DeviceBattery | null, } | { "op": "SetDeviceSolarTotal", node: string, total?: DeviceSolarTotal | null, } | { "op": "SetDeviceSolar", node: string, index?: number | null, input?: DeviceSolar | null, } | { "op": "SetDeviceMeter", node: string, index?: number | null, meter?: DeviceMeter | null, } | { "op": "SetDeviceCapability", node: string, capability: { [key in CapabilityName]?: CapabilitySource }, } | { "op": "SetDeviceCommand", node: string, name: string, renameFrom?: string | null, } | { "op": "RemoveDeviceCommand", node: string, name: string, } | { "op": "SetDeviceStep", node: string, command: string, index?: number | null, step?: CommandStep | null, } | { "op": "MoveDeviceStep", node: string, command: string, from: number, to: number, } | { "op": "SetDeviceLimits", node: string, limits?: DeviceLimits | null, } | { "op": "SetDeviceTriedOn", node: string, index?: number | null, entry?: TriedOn | null, };
