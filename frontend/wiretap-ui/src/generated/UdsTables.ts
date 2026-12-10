// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { UdsEntry } from "./UdsEntry";
import type { UdsService } from "./UdsService";

/**
 * The tables one ECU's UDS data is named by.
 */
export type UdsTables = { 
/**
 * By session id.
 */
sessions?: { [key in string]: UdsEntry }, 
/**
 * By the seed request's sub-function, which is odd.
 */
securityLevels?: { [key in string]: UdsEntry }, dtcs?: { [key in string]: UdsEntry }, 
/**
 * Service ids the standard does not define.
 */
services?: { [key in string]: UdsService }, 
/**
 * Negative response codes.
 */
nrcs?: { [key in string]: UdsEntry }, };
