// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CanConfigFields } from "./CanConfigFields";
import type { CapabilityName } from "./CapabilityName";
import type { CapabilitySource } from "./CapabilitySource";
import type { CommandStep } from "./CommandStep";
import type { DeviceBattery } from "./DeviceBattery";
import type { DeviceCan } from "./DeviceCan";
import type { DeviceFields } from "./DeviceFields";
import type { DeviceLimits } from "./DeviceLimits";
import type { DeviceMeter } from "./DeviceMeter";
import type { DeviceModbus } from "./DeviceModbus";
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
export type EditOp = { "op": "SetTable", path: Array<string>, value: { [key in string]: unknown }, managedKeys?: Array<string>, replaceContents?: boolean, sortParentNumeric?: boolean, skipIfExists?: boolean, errorIfExists?: boolean, } | { "op": "UpsertFrame", protocol: string, key: string, value: { [key in string]: unknown }, managedKeys?: Array<string>, renameFrom?: string | null, initialSignals?: Array<{ [key in string]: unknown }>, } | { "op": "UpsertArrayItem", arrayPath: Array<string>, value: { [key in string]: unknown }, index?: number | null, sortKeys?: Array<string>, } | { "op": "RemoveArrayItem", arrayPath: Array<string>, index: number, removeIfEmpty?: boolean, } | { "op": "RenameKey", parentPath: Array<string>, old: string, new: string, setValue?: { [key in string]: unknown } | null, managedKeys?: Array<string>, sortNumeric?: boolean, updateTransmitterRefs?: boolean, errorIfExists?: boolean, } | { "op": "DeleteAtPath", path: Array<string>, sortParentNumeric?: boolean, } | { "op": "UpsertSignal", ownerPath: Array<string>, index?: number | null, signal: SignalFields, } | { "op": "SetFrame", protocol: Protocol, key: string, renameFrom?: string | null, frame: FrameFields, } | { "op": "AddFrame", protocol: Protocol, key: string, frame: FrameFields, } | { "op": "SetMux", ownerPath: Array<string>, mux: MuxFields, } | { "op": "SetMeta", meta: MetaFields, } | { "op": "SetCanConfig", config: CanConfigFields, } | { "op": "SetSerialConfig", config: SerialConfigFields, } | { "op": "SetModbusConfig", config: ModbusConfigFields, } | { "op": "SetTunnel", key: string, tunnel?: TunnelFields | null, } | { "op": "SetUdsConfig", config: UdsConfigFields, } | { "op": "SetUdsEntry", node?: string | null, table: UdsTableName, key: number, entry?: UdsEntryFields | null, } | { "op": "SetDevice", device: DeviceFields, } | { "op": "SetDeviceModbus", modbus?: DeviceModbus | null, } | { "op": "SetDeviceCan", can?: DeviceCan | null, } | { "op": "SetDeviceIdentify", identify?: SignalRef | null, } | { "op": "SetDeviceModel", name: string, renameFrom?: string | null, model?: DeviceModel | null, } | { "op": "SetDeviceBattery", battery?: DeviceBattery | null, } | { "op": "SetDeviceSolarTotal", total?: DeviceSolarTotal | null, } | { "op": "SetDeviceSolar", index?: number | null, input?: DeviceSolar | null, } | { "op": "SetDeviceMeter", index?: number | null, meter?: DeviceMeter | null, } | { "op": "SetDeviceCapability", capability: { [key in CapabilityName]?: CapabilitySource }, } | { "op": "SetDeviceCommand", name: string, renameFrom?: string | null, } | { "op": "RemoveDeviceCommand", name: string, } | { "op": "SetDeviceStep", command: string, index?: number | null, step?: CommandStep | null, } | { "op": "MoveDeviceStep", command: string, from: number, to: number, } | { "op": "SetDeviceLimits", limits?: DeviceLimits | null, } | { "op": "SetDeviceTriedOn", index?: number | null, entry?: TriedOn | null, };
