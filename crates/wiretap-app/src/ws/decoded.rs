// Copyright 2026 Wired Square Pty Ltd

//! The JSON entries of a `DecodedSignals` or `DecodedBacklog` batch, one per
//! frame. Fields are declared in key order so the bytes match what `json!`
//! wrote before these structs replaced it.

use serde::Serialize;
pub use wiretap_analysis::decoded::DecodedSignalValue;
use wslib_checksum::ChecksumValidationResult;
use wslib_wiretap_catalogue::decode::{HeaderFieldValue, MuxSelector};
use wslib_wiretap_catalogue::{Catalogue, MirrorVerdict};

use super::tunnel_signals::{self, DecodedTunnelMessage};
use super::uds_tunnel::DecodedUdsMessage;
use crate::decoder::{DecodedFrame, SignalValue};
use crate::io::FrameMessage;

impl From<SignalValue> for DecodedSignalValue {
    fn from(s: SignalValue) -> Self {
        Self { mirror_mismatch: s.mirror_mismatch, ..s.decoded.into() }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedMuxSelector {
    pub bit_length: u32,
    pub matched_case: Option<String>,
    pub name: Option<String>,
    pub start_bit: u32,
    pub value: i64,
}

impl From<MuxSelector> for DecodedMuxSelector {
    fn from(s: MuxSelector) -> Self {
        Self {
            bit_length: s.bit_length,
            matched_case: s.matched_case,
            name: s.name,
            start_bit: s.start_bit,
            value: s.value,
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DecodedHeaderField {
    pub display: String,
    /// `hex` or `decimal`.
    pub format: String,
    pub name: String,
    pub value: u64,
}

impl From<HeaderFieldValue> for DecodedHeaderField {
    fn from(h: HeaderFieldValue) -> Self {
        Self { display: h.display, format: h.format, name: h.name, value: h.value }
    }
}

/// A mirror frame's live comparison with its source.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedMirrorVerdict<'a> {
    /// Null until a first comparison has run.
    pub is_valid: Option<bool>,
    pub mismatched_byte_indices: &'a [usize],
    pub source_frame_id: u32,
    pub source_is_extended: bool,
    pub time_delta_ms: f64,
}

impl<'a> From<&'a MirrorVerdict> for DecodedMirrorVerdict<'a> {
    fn from(v: &'a MirrorVerdict) -> Self {
        Self {
            is_valid: v.is_valid,
            mismatched_byte_indices: &v.mismatched_byte_indices,
            source_frame_id: v.source_frame_id,
            source_is_extended: v.source_is_extended,
            time_delta_ms: v.time_delta_ms,
        }
    }
}

/// The serial catalogue's checksum over a frame.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ChecksumVerdict {
    pub calculated: u16,
    pub extracted: u16,
    pub valid: bool,
}

impl From<ChecksumValidationResult> for ChecksumVerdict {
    fn from(c: ChecksumValidationResult) -> Self {
        Self { calculated: c.calculated, extracted: c.extracted, valid: c.valid }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedFrameMsg<'a> {
    pub bus: u8,
    /// The payload this decode came from, for a byte row per mux case.
    pub bytes: &'a [u8],
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub checksum: Option<ChecksumVerdict>,
    pub dlc: u16,
    pub frame_id: u32,
    pub header_fields: Vec<DecodedHeaderField>,
    pub is_brs: bool,
    pub is_esi: bool,
    pub is_extended: bool,
    pub is_fd: bool,
    /// `frame_id` under the catalogue's `frame_id_mask`: the frame it decoded as.
    pub masked_frame_id: u32,
    /// Present only on a mirror frame, so absence means "not a mirror".
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub mirror: Option<DecodedMirrorVerdict<'a>>,
    pub protocol: &'a str,
    pub selectors: Vec<DecodedMuxSelector>,
    pub signals: Vec<DecodedSignalValue>,
    pub source_address: Option<u64>,
    /// Host timestamp (µs).
    pub t: u64,
    /// The tunnel messages this frame completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub tunnel: Option<Vec<DecodedTunnelMessage<'a>>>,
    /// The UDS messages this frame finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub uds: Option<Vec<DecodedUdsMessage>>,
}

impl<'a> DecodedFrameMsg<'a> {
    /// Moves out of `decoded` what the message owns, and borrows the rest.
    pub(crate) fn new(catalog: &Catalogue, f: &'a FrameMessage, decoded: &'a mut DecodedFrame) -> Self {
        fn taken<T, U: From<T>>(from: &mut Vec<T>) -> Vec<U> {
            std::mem::take(from).into_iter().map(U::from).collect()
        }
        Self {
            bus: f.bus,
            bytes: &f.bytes,
            checksum: decoded.checksum.take().map(ChecksumVerdict::from),
            dlc: f.dlc,
            frame_id: f.frame_id,
            header_fields: taken(&mut decoded.header_fields),
            is_brs: f.is_brs,
            is_esi: f.is_esi,
            is_extended: f.is_extended,
            is_fd: f.is_fd,
            masked_frame_id: decoded.masked_frame_id,
            mirror: decoded.mirror.as_deref().map(DecodedMirrorVerdict::from),
            protocol: &f.protocol,
            selectors: taken(&mut decoded.selectors),
            signals: taken(&mut decoded.signals),
            source_address: decoded.source_address,
            t: f.timestamp_us,
            tunnel: (!decoded.rtu.is_empty())
                .then(|| decoded.rtu.iter().map(|m| tunnel_signals::render(m, catalog)).collect()),
            uds: (!decoded.uds.is_empty()).then(|| taken(&mut decoded.uds)),
        }
    }
}

#[derive(Serialize, Clone, Copy)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UnroutedKind {
    /// The catalogue has no frame for the id.
    Unmatched,
    /// Shorter than the serial catalogue's `min_frame_length`.
    Short,
}

/// A frame the catalogue did not decode, and why.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnroutedFrameMsg<'a> {
    pub bus: u8,
    pub bytes: &'a [u8],
    pub dlc: u16,
    pub frame_id: u32,
    pub is_brs: bool,
    pub is_esi: bool,
    pub is_extended: bool,
    pub is_fd: bool,
    pub is_rtr: bool,
    pub kind: UnroutedKind,
    pub protocol: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub source_address: Option<u16>,
    pub t: u64,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged)]
pub enum DecodedSignalsEntry<'a> {
    Decoded(DecodedFrameMsg<'a>),
    Unrouted(UnroutedFrameMsg<'a>),
}
