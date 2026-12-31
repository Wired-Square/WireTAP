// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CapabilityName } from "./CapabilityName";
import type { CapabilitySource } from "./CapabilitySource";
import type { DeviceCan } from "./DeviceCan";
import type { DeviceCommand } from "./DeviceCommand";
import type { DeviceLimits } from "./DeviceLimits";
import type { DeviceModbus } from "./DeviceModbus";
import type { DeviceModel } from "./DeviceModel";
import type { DeviceProtocol } from "./DeviceProtocol";
import type { DeviceReadings } from "./DeviceReadings";
import type { SignalRef } from "./SignalRef";
import type { TriedOn } from "./TriedOn";

/**
 * The `[device]` section. A part that can't be read is left out, for
 * [`crate::validate::validate`] to report.
 */
export type Device = { kind?: string | null, make?: string | null, 
/**
 * As the file gives it.
 */
protocol?: DeviceProtocol | null, 
/**
 * [`Self::protocol`], or the only one the file has frames of. `None` where
 * neither says, and then no reference means anything.
 */
protocolInUse?: DeviceProtocol | null, 
/**
 * The protocol the file gives, or has the only frames of, where this
 * version can't use it.
 */
unknownProtocol?: string | null, modbus?: DeviceModbus | null, can?: DeviceCan | null, 
/**
 * The signal whose value tells the models apart.
 */
identify?: SignalRef | null, 
/**
 * `[device.model.<name>]`, by name.
 */
models?: { [key in string]: DeviceModel }, battery?: DeviceReadings | null, 
/**
 * `[[ device.solar ]]`, one per input.
 */
solar?: Array<DeviceReadings>, capability?: { [key in CapabilityName]?: CapabilitySource }, 
/**
 * `[device.command.<name>]`, by the name the file gives, known or not.
 */
commands?: { [key in string]: DeviceCommand }, limits?: DeviceLimits | null, triedOn?: Array<TriedOn>, };
