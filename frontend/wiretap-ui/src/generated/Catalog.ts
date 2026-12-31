// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CanConfig } from "./CanConfig";
import type { Device } from "./Device";
import type { EffectiveDefaults } from "./EffectiveDefaults";
import type { Frame } from "./Frame";
import type { Meta } from "./Meta";
import type { ModbusConfig } from "./ModbusConfig";
import type { NodeDef } from "./NodeDef";
import type { Protocol } from "./Protocol";
import type { SerialConfig } from "./SerialConfig";
import type { UdsConfig } from "./UdsConfig";

/**
 * A fully parsed, resolved catalogue.
 */
export type Catalog = { meta: Meta, 
/**
 * The catalogue's dominant protocol (from `meta.default_frame`, else
 * inferred from which frame sections are present).
 */
protocol: Protocol, can?: CanConfig | null, serial?: SerialConfig | null, modbus?: ModbusConfig | null, uds?: UdsConfig | null, 
/**
 * Every frame, UDS ones too, whose `frame_id` is no bus id: see
 * [`Catalogue::bus_frames`].
 */
frames: Array<Frame>, 
/**
 * Network nodes/peers from the `[node]` table, in key order.
 */
nodes?: Array<NodeDef>, 
/**
 * The product the file describes and how to drive it, from `[device]`.
 */
device?: Device | null, 
/**
 * The served copy of [`Catalogue::derived_defaults`], for consumers.
 */
effectiveDefaults: EffectiveDefaults, };
