// ui/src/types/frame.ts

export interface CANFrame {
  ts: number; // timestamp in seconds
  arbitration_id: number;
  data: number[]; // payload bytes
  is_extended?: boolean;
  is_fd?: boolean;
  bus?: number;
  direction?: "rx" | "tx";
}

export type { FrameMessage } from "../generated/FrameMessage";
