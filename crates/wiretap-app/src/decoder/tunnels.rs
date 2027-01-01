// Copyright 2026 Wired Square Pty Ltd

//! The messages a catalogue's tunnels carry, put back together from the frames they span, and
//! those of a serial line that is RTU-framed already.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use wslib_modbus::{Direction, ModbusRtuMessage, ModbusRtuStream};
use wslib_wiretap_catalogue::{Catalogue, FrameTunnel, Protocol, RtuSettings, TunnelProtocol};
use wslib_wiretap_protocol::ingest::MODBUS_RTU_PROTOCOL;

use super::uds::{UdsHeard, UdsTunnels};
use super::RawFrame;

/// A tunnel's payloads are slices of one byte stream, so its state depends on the frames'
/// order: a frame skipped or fed twice desyncs what follows.
pub(crate) struct Tunnels {
    /// The Modbus RTU tunnels, by masked frame id.
    pub(crate) declared: HashMap<u32, FrameTunnel>,
    /// One per **(bus, frame id)**: the same tunnel id on two buses is two serial lines, and
    /// one buffer would corrupt the messages that interleave.
    pub(crate) active: HashMap<(u8, u32), ModbusRtuStream>,
    /// One per bus of a serial line, whose frames are whole messages: kept to pair a read
    /// response with the register its request named. `Some` only for a Modbus catalogue, as
    /// some other framing can happen to parse as Modbus.
    pub(crate) serial: Option<HashMap<u8, ModbusRtuStream>>,
    /// The stamp of the last request per (bus, masked id, device, function). An
    /// unanswered request is superseded by the next rather than queued.
    requests: HashMap<(u8, u32, u8, u8), u64>,
    /// Apart from `declared`: no ISO-TP frame may reach the Modbus RTU reassembler.
    uds: UdsTunnels,
}

pub(crate) enum Finished {
    /// With, for a response, the time since its request.
    ModbusRtu(ModbusRtuMessage, Option<u64>),
    Uds(UdsHeard),
}

impl Tunnels {
    pub fn new(catalogue: &Catalogue) -> Self {
        let declared = catalogue
            .bus_frames()
            .filter_map(|f| Some((f.frame_id, f.tunnel.clone()?)))
            .filter(|(_, t)| t.protocol == TunnelProtocol::ModbusRtu)
            .collect();
        Self::of(declared, catalogue.protocol == Protocol::Modbus, UdsTunnels::new(catalogue))
    }

    pub fn of(declared: HashMap<u32, FrameTunnel>, modbus_catalogue: bool, uds: UdsTunnels) -> Self {
        Self {
            declared,
            active: HashMap::new(),
            serial: modbus_catalogue.then(HashMap::new),
            requests: HashMap::new(),
            uds,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.declared.is_empty() && self.serial.is_none() && self.uds.is_empty()
    }

    pub fn carries(&self, frame: &RawFrame, masked_id: u32) -> bool {
        frame.protocol == "can"
            && !frame.is_rtr
            && (self.declared.contains_key(&masked_id) || self.uds.carries(frame))
    }

    /// The messages `frame` finished, most often none.
    pub fn feed(
        &mut self,
        catalogue: &Catalogue,
        serial_framing: Option<&RtuSettings>,
        frame: &RawFrame,
        masked_id: u32,
    ) -> Vec<Finished> {
        let uds = self.uds.feed(frame);
        let rtu = self.feed_rtu(catalogue, serial_framing, frame, masked_id).into_iter().map(|message| {
            let latency = self.latency_us(frame, masked_id, &message);
            Finished::ModbusRtu(message, latency)
        });
        rtu.chain(uds.into_iter().map(Finished::Uds)).collect()
    }

    /// `masked_id` and not the raw one: under a `frame_id_mask` a tunnel is declared by an id
    /// no frame on the wire has.
    pub fn feed_rtu(
        &mut self,
        catalogue: &Catalogue,
        serial_framing: Option<&RtuSettings>,
        frame: &RawFrame,
        masked_id: u32,
    ) -> Vec<ModbusRtuMessage> {
        let recorded = frame.protocol == MODBUS_RTU_PROTOCOL;
        if recorded || frame.protocol == "serial" {
            let Some(streams) = &mut self.serial else {
                return Vec::new();
            };
            let stream = streams.entry(frame.bus).or_insert_with(|| {
                let settings = serial_framing.cloned().unwrap_or_else(|| {
                    if recorded { RtuSettings::tapped() } else { RtuSettings::default() }
                });
                // The framer already dropped the other devices' messages, but it left the
                // vendor codes, which `interpret` refuses undeclared.
                RtuSettings { device_address: None, ..settings }.options(Some(catalogue)).stream()
            });
            return stream.interpret(frame.bytes).into_iter().collect();
        }
        let Some(declared) = self.declared.get(&masked_id).filter(|_| frame.is_can()) else {
            return Vec::new();
        };
        let stream = match self.active.entry((frame.bus, masked_id)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => match catalogue.tunnel_stream(declared) {
                Some(stream) => e.insert(stream),
                None => return Vec::new(),
            },
        };
        stream.push(frame.bytes)
    }

    /// Microseconds since the request a response answers; records a request.
    fn latency_us(&mut self, frame: &RawFrame, masked_id: u32, message: &ModbusRtuMessage) -> Option<u64> {
        // An exception response carries its request's function code with the high bit set.
        let key = (frame.bus, masked_id, message.device_address, message.function & 0x7F);
        match message.direction {
            Direction::Request => {
                self.requests.insert(key, frame.timestamp_us);
                None
            }
            Direction::Response => {
                self.requests.get(&key).map(|sent| frame.timestamp_us.saturating_sub(*sent))
            }
        }
    }

    pub fn gap(&mut self) {
        self.active.clear();
        if let Some(streams) = &mut self.serial {
            streams.clear();
        }
        self.requests.clear();
        self.uds.gap();
    }
}
