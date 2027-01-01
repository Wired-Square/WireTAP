// crates/wiretap-app/src/bit_layout.rs
//
// The cells (`byte * 8 + bit`, bit 0 lowest) a catalogue field is read from, found by
// putting one bit at a time through the decoder, and the field a drag over cells makes.

use serde::{Deserialize, Serialize};
use wslib_bits::{apply_word_swap, decode_text, extract_bits, extract_field, BitOrder, Endianness, SignalFormat};
use wslib_wiretap_catalogue::model::{Catalogue, Frame, Protocol, Signal};
use wslib_wiretap_catalogue::{frame_layout, LayoutRange, RangeKind};

/// The widest field `extract_field` reads; past it the value is NaN.
const MAX_VALUE_BITS: u32 = 128;
const MAX_FIELD_BITS: u32 = 1 << 16;
/// What the editor draws for a frame that states no length.
const UNSIZED_FRAME_BYTES: u32 = 8;

/// The order a block's bits are in, before a signal's own byte order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "bank", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BlockOrder {
    Registers {
        endianness: Endianness,
        word_order: Option<Endianness>,
    },
    Coils,
}

impl From<BlockOrder> for BitOrder {
    fn from(order: BlockOrder) -> Self {
        match order {
            BlockOrder::Registers { endianness, word_order } => BitOrder::Registers { endianness, word_order },
            BlockOrder::Coils => BitOrder::Coils,
        }
    }
}

/// How a field being edited is read.
#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FieldReading {
    pub byte_length: u32,
    pub order: BlockOrder,
    /// The field's own byte order, when it states one.
    pub byte_order: Option<Endianness>,
    pub format: Option<SignalFormat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlacedField {
    pub start_bit: u32,
    pub bit_length: u32,
    pub cells: Vec<u32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BitLayout {
    pub byte_length: u32,
    /// The frame's order, with the edited signal's own word order.
    pub order: BlockOrder,
    pub ranges: Vec<PlacedRange>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PlacedRange {
    #[serde(flatten)]
    pub range: LayoutRange,
    pub cells: Vec<u32>,
}

/// The crate's [`frame_layout`], each range with the cells it is read from.
pub fn bit_layout(catalogue: &Catalogue, protocol: Protocol, key: &str, path: &[String]) -> Option<BitLayout> {
    let layout = frame_layout(catalogue, protocol, key, path)?;
    let frame = catalogue.frame_by_key(protocol, key)?;
    let drawn_bytes = match layout.byte_length {
        0 => UNSIZED_FRAME_BYTES,
        stated => stated,
    };
    let mut order = frame_order(catalogue, frame);
    let block = FieldReading { byte_length: drawn_bytes, order, byte_order: None, format: None };
    let mut signals = signals_around(frame, path).into_iter();
    let ranges = layout
        .ranges
        .into_iter()
        .map(|range| {
            let (start, length) = (range.start_bit, range.bit_length);
            let cells = match range.kind {
                RangeKind::Checksum => (start..start.saturating_add(length).min(drawn_bytes * 8)).collect(),
                RangeKind::Selector => block.cells(start, length),
                RangeKind::Signal => {
                    let signal = signals.next()?;
                    let own = with_word_order(block.order, signal.word_order);
                    if range.edited {
                        order = own;
                    }
                    FieldReading { order: own, byte_order: signal.endianness, format: signal.format, ..block }
                        .cells(start, length)
                }
            };
            Some(PlacedRange { range, cells })
        })
        .collect::<Option<_>>()?;
    Some(BitLayout { byte_length: layout.byte_length, order, ranges })
}

/// The signals of every container on `path`, in the order `frame_layout` lists them.
fn signals_around<'a>(frame: &'a Frame, path: &[String]) -> Vec<&'a Signal> {
    let mut signals: Vec<_> = frame.signals.iter().collect();
    let mut mux = frame.mux.as_ref();
    let mut rest = path;
    while let [segment, case, tail @ ..] = rest {
        let Some(case) = mux.filter(|_| segment == "mux").and_then(|m| m.cases.get(case)) else {
            break;
        };
        signals.extend(&case.signals);
        mux = case.mux.as_deref();
        rest = tail;
    }
    signals
}

/// The catalogue crate's private `decode::frame_bit_order`.
fn frame_order(catalogue: &Catalogue, frame: &Frame) -> BlockOrder {
    if frame.modbus_register_type.is_some_and(|bank| !bank.is_register_bank()) {
        return BlockOrder::Coils;
    }
    let defaults = catalogue.derived_defaults();
    let (endianness, word_order) = match frame.protocol {
        Protocol::Modbus => (defaults.modbus_byte_order, Some(defaults.modbus_word_order)),
        Protocol::Can => (defaults.can_byte_order, None),
        Protocol::Serial => (defaults.serial_byte_order, None),
        Protocol::Uds => (defaults.uds_byte_order, None),
    };
    BlockOrder::Registers { endianness, word_order }
}

fn with_word_order(order: BlockOrder, own: Option<Endianness>) -> BlockOrder {
    match order {
        BlockOrder::Registers { endianness, word_order } => {
            BlockOrder::Registers { endianness, word_order: own.or(word_order) }
        }
        BlockOrder::Coils => BlockOrder::Coils,
    }
}

impl FieldReading {
    fn order(&self) -> BitOrder {
        BitOrder::from(self.order).with_overrides(self.byte_order, None)
    }

    fn is_text(&self) -> bool {
        matches!(self.format, Some(SignalFormat::Utf8 | SignalFormat::Ascii))
    }

    /// The cells the decoder reads the field from, ascending.
    pub fn cells(&self, start_bit: u32, bit_length: u32) -> Vec<u32> {
        let bit_length = bit_length.min(MAX_FIELD_BITS);
        let first_byte = start_bit / 8;
        let span = self.byte_length.saturating_sub(first_byte).min(bit_length.div_ceil(8) + 1);
        let mut probe = vec![0u8; span as usize];
        (0..span * 8)
            .filter(|cell| {
                let byte = (cell / 8) as usize;
                probe[byte] = 1 << (cell % 8);
                let read = self.reads_any(&probe, start_bit % 8, bit_length);
                probe[byte] = 0;
                read
            })
            .map(|cell| first_byte * 8 + cell)
            .collect()
    }

    fn reads_any(&self, bytes: &[u8], start: u32, length: u32) -> bool {
        let order = self.order();
        if self.is_text() {
            return !decode_text(bytes, start, length).is_empty();
        }
        if length <= MAX_VALUE_BITS {
            return extract_field(bytes, start, length, order, false) != 0.0;
        }
        let mut bytes = bytes.to_vec();
        if matches!(order, BitOrder::Registers { word_order: Some(Endianness::Little), .. }) {
            apply_word_swap(&mut bytes, start, length);
        }
        (0..length.min(bytes.len() as u32 * 8)).step_by(MAX_VALUE_BITS as usize).any(|at| {
            let part = (length - at).min(MAX_VALUE_BITS);
            extract_bits(&bytes, start + at, part, order.endianness(), false) != 0.0
        })
    }

    /// The field a drag between two cells makes: the run between them in reading order.
    /// Where no field reads just that run (swapped words, or text, off their boundaries),
    /// the whole registers or characters it touches.
    pub fn from_drag(&self, from: u32, to: u32) -> PlacedField {
        let big = self.order().endianness() == Endianness::Big;
        let frame_bits = self.byte_length * 8;
        let reading_position = |cell: u32| if big { cell ^ 7 } else { cell };
        let [from, to] = [from, to].map(|cell| reading_position(cell.min(frame_bits.saturating_sub(1))));
        let (start, end) = (from.min(to), from.max(to) + 1);
        let mut dragged: Vec<u32> = (start..end).map(reading_position).collect();
        dragged.sort_unstable();

        let cells = self.cells(start, end - start);
        if cells == dragged {
            return PlacedField { start_bit: start, bit_length: end - start, cells };
        }
        let unit = if self.is_text() { 8 } else { 16 };
        let (start, end) = (0..frame_bits)
            .step_by(8)
            .flat_map(|s| (s + unit..=frame_bits).step_by(unit as usize).map(move |e| (s, e)))
            .min_by_key(|&(s, e)| {
                let misses_some = s > start || e < end;
                (misses_some, s % unit, s.abs_diff(start) + e.abs_diff(end))
            })
            .unwrap_or((start, end));
        PlacedField { start_bit: start, bit_length: end - start, cells: self.cells(start, end - start) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wslib_wiretap_catalogue::decode::decode_frame;
    use wslib_wiretap_catalogue::model::Mux;
    use Endianness::{Big, Little};

    const ORDERS: [(Endianness, Endianness); 4] = [(Big, Big), (Little, Big), (Little, Little), (Big, Little)];

    fn reading(byte_length: u32, endianness: Endianness, word_order: Endianness) -> FieldReading {
        FieldReading {
            byte_length,
            order: BlockOrder::Registers { endianness, word_order: Some(word_order) },
            byte_order: None,
            format: None,
        }
    }

    fn bytes(list: &[u32]) -> Vec<u32> {
        list.iter().flat_map(|b| b * 8..b * 8 + 8).collect()
    }

    /// The cells whose bit alone changes what `decode_frame` makes of `signals` and `mux`.
    fn decoded_cells(catalogue: &Catalogue, frame: &Frame, signals: &[Signal], mux: Option<&Mux>) -> Vec<u32> {
        let probed = Frame { signals: signals.to_vec(), mux: mux.cloned(), ..frame.clone() };
        let read = |data: &[u8]| {
            let decoded = decode_frame(catalogue, &probed, data);
            decoded.selectors.first().map_or_else(
                || {
                    let signal = &decoded.signals[0];
                    let text = matches!(signal.format, Some(SignalFormat::Ascii | SignalFormat::Utf8));
                    if text { signal.display != "(empty)" } else { signal.value != 0.0 }
                },
                |selector| selector.value != 0,
            )
        };
        let mut data = vec![0u8; frame.length as usize];
        (0..frame.length * 8)
            .filter(|cell| {
                data[(cell / 8) as usize] = 1 << (cell % 8);
                let hit = read(&data);
                data[(cell / 8) as usize] = 0;
                hit
            })
            .collect()
    }

    /// Checks every preview of `frame` from `path` down and returns how many ranges it compared.
    fn compare_with_decoder(catalogue: &Catalogue, frame: &Frame, path: &[String], signals: &[Signal], mux: Option<&Mux>) -> usize {
        let layout = bit_layout(catalogue, frame.protocol, &frame.key, path).expect("layout");
        let own = signals.len() + usize::from(mux.is_some());
        let ranges = &layout.ranges[layout.ranges.len() - own..];
        for (signal, placed) in signals.iter().zip(ranges) {
            let expected = decoded_cells(catalogue, frame, std::slice::from_ref(signal), None);
            assert_eq!(placed.cells, expected, "{} {path:?} {:?}", frame.key, signal.name);
        }
        let Some(mux) = mux else { return own };
        let expected = decoded_cells(catalogue, frame, &[], Some(mux));
        assert_eq!(ranges[own - 1].cells, expected, "{} {path:?} selector", frame.key);
        own + mux
            .cases
            .iter()
            .map(|(key, case)| {
                let path = [path, &["mux".to_string(), key.clone()]].concat();
                compare_with_decoder(catalogue, frame, &path, &case.signals, case.mux.as_deref())
            })
            .sum::<usize>()
    }

    #[test]
    fn every_preview_lights_what_decode_frame_reads() {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../frontend/wiretap-ui/src/tests/fixtures/");
        let read = |name: &str| std::fs::read_to_string(format!("{fixtures}{name}")).expect("fixture");
        let files = ["sbrxxx.toml", "catalog/modbus.toml", "catalog/serial.toml", "catalog/uds.toml"];
        for text in files.map(read).iter().map(String::as_str).chain([ORDERS_CATALOGUE]) {
            let catalogue = Catalogue::parse(text).expect("catalogue");
            let compared: usize = catalogue
                .frames
                .iter()
                .filter(|f| f.length > 0)
                .map(|f| compare_with_decoder(&catalogue, f, &[], &f.signals, f.mux.as_ref()))
                .sum();
            assert!(compared > 0);
        }
    }

    const ORDERS_CATALOGUE: &str = r#"
[meta]
name = "orders"
version = 1
[meta.can]
default_byte_order = "big"
[meta.modbus]
device_address = 1
register_base = 0
default_byte_order = "little"
default_word_order = "little"

[frame.can.0x100]
length = 8
signals = [
  { name = "inherits", start_bit = 0, bit_length = 4 },
  { name = "own_little", start_bit = 12, bit_length = 7, byte_order = "little" },
  { name = "own_word_order", start_bit = 20, bit_length = 27, word_order = "little" },
]
[frame.can.0x100.mux]
name = "page"
start_bit = 60
bit_length = 3
[frame.can.0x100.mux.1]
signals = [{ name = "in_case", start_bit = 5, bit_length = 9 }]

[frame.modbus.block]
register_number = 100
register_type = "holding"
length = 4
signals = [
  { name = "badc", start_bit = 0, bit_length = 32 },
  { name = "cdab_off_byte", start_bit = 20, bit_length = 21, byte_order = "big" },
  { name = "dcba", start_bit = 8, bit_length = 24, word_order = "big" },
  { name = "abcd", start_bit = 3, bit_length = 40, byte_order = "big", word_order = "big" },
  { name = "text", start_bit = 0, bit_length = 24, format = "ascii" },
]

[frame.modbus.coils]
register_number = 1
register_type = "coil"
length = 16
signals = [{ name = "always_little", start_bit = 2, bit_length = 3, byte_order = "big" }]
"#;

    #[test]
    fn the_edited_signals_word_order_is_kept_and_its_byte_order_left_to_the_form() {
        let catalogue = Catalogue::parse(ORDERS_CATALOGUE).unwrap();
        let path = ["signals".to_string(), "2".to_string()];
        let layout = bit_layout(&catalogue, Protocol::Can, "0x100", &path).unwrap();
        assert_eq!(layout.order, BlockOrder::Registers { endianness: Big, word_order: Some(Little) });
        let unsaved = FieldReading { byte_order: Some(Little), ..reading(8, Big, Big) };
        assert_eq!(unsaved.cells(0, 4), [0, 1, 2, 3]);
    }

    #[test]
    fn a_field_wider_than_a_value_lights_every_register_it_spans() {
        assert_eq!(reading(32, Big, Little).cells(16, 160), (16..176).collect::<Vec<_>>());
        assert_eq!(reading(32, Little, Big).cells(4, 200), (4..204).collect::<Vec<_>>());
        assert!(reading(8, Big, Little).cells(u32::MAX, u32::MAX).is_empty());
    }

    #[test]
    fn a_drag_makes_the_field_that_lights_it_wherever_one_exists() {
        const BYTES: u32 = 6;
        let text = FieldReading { format: Some(SignalFormat::Ascii), ..reading(BYTES, Big, Little) };
        for field in ORDERS.map(|(b, w)| reading(BYTES, b, w)).into_iter().chain([text]) {
            let bits = BYTES * 8;
            let possible: std::collections::HashSet<Vec<u32>> =
                (0..bits).flat_map(|s| (1..=bits - s).map(move |l| (s, l))).map(|(s, l)| field.cells(s, l)).collect();
            let big = field.order().endianness() == Big;
            for from in 0..bits {
                for to in from..bits {
                    let at = |cell: u32| if big { cell / 8 * 8 + 7 - cell % 8 } else { cell };
                    let ends = at(from).min(at(to))..=at(from).max(at(to));
                    let dragged: Vec<u32> = (0..bits).filter(|&c| ends.contains(&at(c))).collect();
                    let placed = field.from_drag(to, from);
                    assert_eq!(placed.cells, field.cells(placed.start_bit, placed.bit_length));
                    assert!(dragged.iter().all(|c| placed.cells.contains(c)), "{field:?} {from}-{to}: {placed:?}");
                    if possible.contains(&dragged) {
                        assert_eq!(placed.cells, dragged, "{field:?} {from}-{to}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_drag_no_field_reads_takes_the_whole_registers_it_touches() {
        let placed = reading(8, Big, Little).from_drag(15, 33);
        assert_eq!((placed.start_bit, placed.bit_length), (0, 48));
        assert_eq!(placed.cells, bytes(&[0, 1, 2, 3, 4, 5]));
        let odd_frame = reading(7, Big, Little).from_drag(39, 48);
        assert_eq!((odd_frame.start_bit, odd_frame.bit_length), (24, 32));
    }

    #[test]
    fn the_four_orders_light_the_registers_they_read() {
        for (byte_order, word_order) in ORDERS {
            let r = reading(8, byte_order, word_order);
            assert_eq!(r.cells(0, 32), bytes(&[0, 1, 2, 3]), "{byte_order:?}/{word_order:?}");
            let three_bytes = if word_order == Little { [0, 2, 3] } else { [0, 1, 2] };
            assert_eq!(r.cells(0, 24), bytes(&three_bytes), "{byte_order:?}/{word_order:?}");
        }
        assert_eq!(reading(8, Big, Big).cells(4, 20), (0..4).chain(8..24).collect::<Vec<_>>());
        assert_eq!(reading(8, Little, Big).cells(4, 20), (4..24).collect::<Vec<_>>());
        assert_eq!(reading(8, Little, Little).cells(4, 20), (0..8).chain(20..32).collect::<Vec<_>>());
        assert_eq!(reading(8, Big, Little).cells(4, 20), (0..8).chain(16..20).chain(24..32).collect::<Vec<_>>());
    }
}
