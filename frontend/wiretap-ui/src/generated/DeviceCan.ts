// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

/**
 * `[device.can]`: the bus the product expects, to check a connection against.
 * Never set a bus from it, as the wrong rate can stop every device there.
 */
export type DeviceCan = { 
/**
 * In bits a second.
 */
bitrate?: number | null, 
/**
 * The rate of a CAN FD frame's data, in bits a second.
 */
dataBitrate?: number | null, };
