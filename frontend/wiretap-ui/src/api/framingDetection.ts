// ui/src/api/framingDetection.ts
//
// Which framing a captured serial byte stream is using.
//
// The analysis runs in Rust, framing as the port and `set_capture_framing`
// do, reading the bytes straight out of the capture store. It used to be a
// brute-force CRC scan in TypeScript over a 100 KB copy fetched to the frontend
// for the purpose.

import { invoke } from "@tauri-apps/api/core";
import type { ModbusRtuOptions } from "./capture";
import type { FramingDetectionResult } from "../generated/FramingDetectionResult";

export type { FramingCandidate } from "../generated/FramingCandidate";
export type { FramingDetectionResult } from "../generated/FramingDetectionResult";

/**
 * Detect the framing of a byte capture.
 *
 * `modbus` should be whatever the session is currently framing with, and
 * `sessionId` the session whose catalogue it frames with, so the scores
 * describe the framer you would actually get.
 */
export async function detectSerialFraming(
  captureId: string,
  modbus?: ModbusRtuOptions,
  sessionId?: string,
  sampleBytes?: number,
): Promise<FramingDetectionResult> {
  return invoke("detect_serial_framing", {
    capture_id: captureId,
    sample_bytes: sampleBytes,
    modbus,
    session_id: sessionId,
  });
}
