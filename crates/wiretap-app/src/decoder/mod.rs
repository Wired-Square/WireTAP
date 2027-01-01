// Copyright 2026 Wired Square Pty Ltd

//! A catalogue and the state its frames leave behind: raw frames in, values out. Bound for
//! the catalogue library, so nothing of the app's belongs in its interface.

#[cfg(test)]
mod tests;
pub(crate) mod tunnels;
pub mod uds;

use std::collections::{HashMap, VecDeque};
use std::ops::RangeInclusive;
use std::sync::Arc;

use wslib_checksum::ChecksumValidationResult;
use wslib_modbus::ModbusRtuMessage;
use wslib_wiretap_catalogue::decode::{
    decode_by_id, frame_id_mask, Decoded, HeaderFieldValue, MuxSelector,
};
use wslib_wiretap_catalogue::mirror::inherited_byte_indices;
use wslib_wiretap_catalogue::{
    decode_rtu_message, Catalogue, Endianness, Frame, FrameIdConfig, MirrorTracker, MirrorVerdict,
    Protocol, RtuSettings, Signal,
};
use wslib_wiretap_protocol::ingest::MODBUS_RTU_PROTOCOL;
use wslib_wiretap_protocol::FrameKey;

use tunnels::{Finished, Tunnels};
use uds::UdsMessage;

#[derive(Debug, Clone, Copy)]
pub struct RawFrame<'a> {
    /// As `wslib_wiretap_protocol::ingest` names them: `can`, `canfd`, `serial`, `modbus_rtu`.
    pub protocol: &'a str,
    pub bus: u8,
    pub frame_id: u32,
    pub is_extended: bool,
    pub is_rtr: bool,
    pub timestamp_us: u64,
    pub bytes: &'a [u8],
}

impl RawFrame<'_> {
    fn is_can(&self) -> bool {
        matches!(self.protocol, "can" | "canfd")
    }

    /// `None` off CAN: only a CAN frame can be a mirror, and another protocol's id can equal
    /// a CAN one.
    fn mirror_key(&self) -> Option<FrameKey> {
        self.is_can().then(|| FrameKey::new(self.frame_id, self.is_extended))
    }
}

/// A frame's values, or why it has none.
pub type Outcome = Result<DecodedFrame, Unplaced>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unplaced {
    /// The catalogue has no frame for the id, or a [`MessageLimit`] left its serial message out.
    Unmatched,
    /// Shorter than the serial catalogue's `min_frame_length`.
    Short,
    /// Part of a tunnel's message, or the end of one a limit left out.
    TunnelPart,
}

#[derive(Debug)]
pub struct DecodedFrame {
    /// The id the catalogue knows the frame by, under its `frame_id_mask`.
    pub masked_frame_id: u32,
    /// The frame's own, then those of the Modbus RTU messages it finished.
    pub signals: Vec<SignalValue>,
    pub selectors: Vec<MuxSelector>,
    pub header_fields: Vec<HeaderFieldValue>,
    pub source_address: Option<u64>,
    pub checksum: Option<ChecksumValidationResult>,
    /// On a mirror frame, how it compared as of the last frame fed with it.
    pub mirror: Option<Arc<MirrorVerdict>>,
    pub rtu: Vec<RtuMessage>,
    pub uds: Vec<UdsMessage>,
}

#[derive(Debug)]
pub struct SignalValue {
    pub decoded: Decoded,
    /// On a mirror frame, whether the bytes this signal covers differed from the source.
    pub mirror_mismatch: Option<bool>,
}

impl From<Decoded> for SignalValue {
    fn from(decoded: Decoded) -> Self {
        Self { decoded, mirror_mismatch: None }
    }
}

#[derive(Debug)]
pub struct RtuMessage {
    pub message: ModbusRtuMessage,
    /// The catalogue register frame its values decoded through.
    pub frame: Option<String>,
    /// Since the request this response answers, when that was fed.
    pub latency_us: Option<u64>,
}

/// Which finished tunnel messages are decoded, as a long run finishes more than anybody reads:
/// not the first `skip`, counted down from one feed to the next, then each feed's newest `keep`.
#[derive(Debug, Clone, Copy)]
pub struct MessageLimit {
    pub skip: usize,
    pub keep: usize,
}

pub struct Decoder {
    catalogue: Arc<Catalogue>,
    mask: Option<u32>,
    pub(crate) mirrors: MirrorTracker,
    pub(crate) tunnels: Tunnels,
    serial_framing: Option<RtuSettings>,
}

impl Decoder {
    pub fn new(catalogue: Arc<Catalogue>) -> Self {
        Self {
            mask: frame_id_mask(&catalogue),
            mirrors: MirrorTracker::new(&catalogue),
            tunnels: Tunnels::new(&catalogue),
            serial_framing: None,
            catalogue,
        }
    }

    /// Decode by `catalogue` from here on. The line is still framed as it was, so only
    /// [`set_serial_framing`](Self::set_serial_framing) outlives the old one.
    pub fn replace(&mut self, catalogue: Arc<Catalogue>) {
        *self = Self { serial_framing: self.serial_framing.take(), ..Self::new(catalogue) };
    }

    /// How the serial line was framed, `None` for messages nobody said that of. Read when a
    /// bus's first message is fed, and after a [`gap`](Self::gap).
    pub fn set_serial_framing(&mut self, settings: Option<RtuSettings>) {
        self.serial_framing = settings;
    }

    /// One outcome a frame, in order. Mirrors are compared over the whole of `frames` first.
    pub fn feed(&mut self, frames: &[RawFrame]) -> Vec<Outcome> {
        self.feed_limited(frames, &mut MessageLimit { skip: 0, keep: usize::MAX })
    }

    pub fn feed_limited(&mut self, frames: &[RawFrame], limit: &mut MessageLimit) -> Vec<Outcome> {
        let verdicts = self.compare_mirrors(frames);
        let mut finished = VecDeque::new();
        for (i, frame) in frames.iter().enumerate() {
            for message in self.feed_tunnels(frame) {
                if limit.skip > 0 {
                    limit.skip -= 1;
                    continue;
                }
                finished.push_back((i, message));
                if finished.len() > limit.keep {
                    finished.pop_front();
                }
            }
        }

        let mut finished = finished.into_iter().peekable();
        frames
            .iter()
            .enumerate()
            .map(|(i, frame)| {
                let messages: Vec<_> =
                    std::iter::from_fn(|| finished.next_if(|(at, _)| *at == i)).map(|(_, m)| m).collect();
                let outcome = if messages.is_empty() && self.below_min_length(frame) {
                    Err(Unplaced::Short)
                } else {
                    decode(&self.catalogue, frame, self.verdict(&verdicts, frame), messages).ok_or(Unplaced::Unmatched)
                };
                outcome.map_err(|why| {
                    if self.tunnels.carries(frame, self.masked_id(frame)) { Unplaced::TunnelPart } else { why }
                })
            })
            .collect()
    }

    /// Whether any frame can carry a tunnel's message.
    pub fn reads_messages(&self) -> bool {
        !self.tunnels.is_empty()
    }

    /// How many messages `frames` finish, for a [`MessageLimit`]. They count as fed, so a
    /// [`gap`](Self::gap) comes before feeding them again.
    pub fn count_messages(&mut self, frames: &[RawFrame]) -> usize {
        frames.iter().map(|frame| self.feed_tunnels(frame).len()).sum()
    }

    /// Frames were missed: drop the half-built messages and the requests still unanswered.
    pub fn gap(&mut self) {
        self.tunnels.gap();
    }

    /// The frames start again: a [`gap`](Self::gap), and the mirrors' samples and verdicts go too.
    pub fn reset(&mut self) {
        self.gap();
        self.mirrors.reset();
    }

    fn masked_id(&self, frame: &RawFrame) -> u32 {
        self.mask.map_or(frame.frame_id, |m| frame.frame_id & m)
    }

    fn feed_tunnels(&mut self, frame: &RawFrame) -> Vec<Finished> {
        let masked_id = self.masked_id(frame);
        self.tunnels.feed(&self.catalogue, self.serial_framing.as_ref(), frame, masked_id)
    }

    /// Every CAN frame is compared, decoded or not: a source may have no signals of its own.
    pub(crate) fn compare_mirrors(&mut self, frames: &[RawFrame]) -> HashMap<FrameKey, Arc<MirrorVerdict>> {
        if self.mirrors.is_empty() {
            return HashMap::new();
        }
        for (key, frame) in frames.iter().filter_map(|f| Some((f.mirror_key()?, f))) {
            self.mirrors.observe(key, frame.bytes, frame.timestamp_us as f64 / 1_000_000.0);
        }
        self.mirrors.verdicts().map(|(key, verdict)| (key, Arc::new(verdict))).collect()
    }

    pub(crate) fn verdict(
        &self,
        verdicts: &HashMap<FrameKey, Arc<MirrorVerdict>>,
        frame: &RawFrame,
    ) -> Option<Arc<MirrorVerdict>> {
        if verdicts.is_empty() {
            return None;
        }
        verdicts.get(&self.mirrors.frame_key(frame.mirror_key()?)).cloned()
    }

    fn below_min_length(&self, frame: &RawFrame) -> bool {
        self.catalogue
            .serial
            .as_ref()
            .and_then(|s| s.min_frame_length)
            .is_some_and(|min| frame.bytes.len() < min as usize)
    }
}

/// What one frame says on its own, with no mirror verdict or tunnel message.
pub fn decode_frame(catalogue: &Catalogue, frame: &RawFrame) -> Option<DecodedFrame> {
    decode(catalogue, frame, None, Vec::new())
}

/// `None` when the catalogue says nothing about the frame or it is a remote request, which
/// carries no data.
pub(crate) fn decode(
    catalogue: &Catalogue,
    frame: &RawFrame,
    mirror: Option<Arc<MirrorVerdict>>,
    messages: Vec<Finished>,
) -> Option<DecodedFrame> {
    if frame.is_rtr {
        return None;
    }
    let id = catalogue_id(catalogue, frame);
    // A serial RTU message has no frame layout of its own, only the message's registers.
    let decoded = id.and_then(|id| decode_by_id(catalogue, id, frame.bytes)).unwrap_or_default();
    if messages.is_empty()
        && decoded.signals.is_empty()
        && decoded.selectors.is_empty()
        && decoded.header_fields.is_empty()
    {
        return None;
    }
    let id = id.unwrap_or(frame.frame_id);
    let masked_frame_id = frame_id_mask(catalogue).map_or(id, |m| id & m);
    let mismatches = mirror
        .as_deref()
        .zip(catalogue.frame(masked_frame_id))
        .map_or_else(Vec::new, |(verdict, declared)| mirror_mismatches(verdict, declared, &decoded.selectors));
    let mut signals: Vec<_> = decoded
        .signals
        .into_iter()
        .enumerate()
        .map(|(i, decoded)| SignalValue { decoded, mirror_mismatch: mismatches.get(i).copied().flatten() })
        .collect();
    let (mut rtu, mut uds) = (Vec::new(), Vec::new());
    for message in messages {
        match message {
            Finished::ModbusRtu(message, latency_us) => {
                let (message, values) = decode_rtu(catalogue, message, latency_us);
                signals.extend(values.map(SignalValue::from));
                rtu.push(message);
            }
            Finished::Uds(heard) => uds.push(uds::decode(catalogue, heard)),
        }
    }
    Some(DecodedFrame {
        masked_frame_id,
        signals,
        selectors: decoded.selectors,
        header_fields: decoded.header_fields,
        source_address: decoded.source_address,
        checksum: catalogue
            .serial
            .as_ref()
            .and_then(|s| s.checksum.as_ref())
            .and_then(|c| crate::checksums::validate_serial_checksum(c, frame.bytes)),
        mirror,
        rtu,
        uds,
    })
}

pub(crate) fn decode_rtu(
    catalogue: &Catalogue,
    message: ModbusRtuMessage,
    latency_us: Option<u64>,
) -> (RtuMessage, impl Iterator<Item = Decoded>) {
    let decoded = decode_rtu_message(catalogue, &message);
    let frame = decoded.frame.map(|f| f.key.clone());
    (RtuMessage { message, frame, latency_us }, decoded.header.into_iter().chain(decoded.values))
}

/// The id `catalogue` knows `frame` by, if any. A `modbus_rtu` row's id is its unit and
/// function, which only a serial catalogue reads, and by its own `id` field. A
/// `serial` frame's id is its extracted field, never a register.
fn catalogue_id(catalogue: &Catalogue, frame: &RawFrame) -> Option<u32> {
    if frame.protocol == "serial" && catalogue.protocol == Protocol::Modbus {
        return None;
    }
    if frame.protocol != MODBUS_RTU_PROTOCOL {
        return Some(frame.frame_id);
    }
    if catalogue.protocol != Protocol::Serial {
        return None;
    }
    let id_field = catalogue.serial.as_ref().and_then(|s| {
        Some(FrameIdConfig {
            start_byte: s.frame_id_start_byte?,
            num_bytes: s.frame_id_bytes? as u8,
            big_endian: s.frame_id_byte_order != Some(Endianness::Little),
        })
    });
    Some(id_field.and_then(|field| field.extract(frame.bytes)).unwrap_or(frame.frame_id))
}

/// Each decoded signal's mirror verdict, index-aligned with the decode: whether
/// the bytes it covers differed from the source, or `None` where the tracker
/// did not compare them — a signal the mirror declares itself, or a mux case
/// signal outside the inherited plain signals' bytes.
fn mirror_mismatches(verdict: &MirrorVerdict, frame: &Frame, selectors: &[MuxSelector]) -> Vec<Option<bool>> {
    let Some(is_valid) = verdict.is_valid else {
        return Vec::new();
    };
    let compared = inherited_byte_indices(frame);
    decoded_signal_defs(frame, selectors)
        .into_iter()
        .map(|def| {
            let span = byte_span(def)
                .filter(|span| def.inherited && span.clone().all(|i| compared.contains(&i)))?;
            // Per-signal crosses only once the frame has latched Mismatch.
            Some(!is_valid && span.into_iter().any(|i| verdict.mismatched_byte_indices.contains(&i)))
        })
        .collect()
}

/// The catalogue signals behind a frame's decode, in the order `decode_frame`
/// emits them: the plain signals, then each matched mux case's, outermost first.
fn decoded_signal_defs<'a>(frame: &'a Frame, selectors: &[MuxSelector]) -> Vec<&'a Signal> {
    let mut defs: Vec<_> = frame.signals.iter().collect();
    let mut mux = frame.mux.as_ref();
    for selector in selectors {
        let Some(case) = mux.zip(selector.matched_case.as_deref()).and_then(|(m, k)| m.cases.get(k))
        else {
            break;
        };
        defs.extend(&case.signals);
        mux = case.mux.as_deref();
    }
    defs
}

fn byte_span(signal: &Signal) -> Option<RangeInclusive<usize>> {
    let (start_bit, bit_length) = (signal.start_bit?, signal.bit_length?);
    (bit_length > 0).then(|| (start_bit / 8) as usize..=((start_bit + bit_length - 1) / 8) as usize)
}
