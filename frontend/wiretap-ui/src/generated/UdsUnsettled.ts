// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsEndpoint } from "./UdsEndpoint";
import type { UdsSender } from "./UdsSender";

/**
 * An id that exchanged UDS with others, whose partner in one role could not
 * be settled.
 */
export type UdsUnsettled = { extended: boolean, endpoint: UdsEndpoint, 
/**
 * Its role: `tester` when its ECU is unsettled, `ecu` when its tester is.
 */
side: UdsSender, 
/**
 * The ids it exchanged UDS with in that role, most exchanges first.
 */
candidates: Array<UdsEndpoint>, };
