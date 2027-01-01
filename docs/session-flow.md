# Session Flow

This document describes how IO sessions are created, joined, driven, and torn
down in WireTAP. It is the canonical reference for the session subsystem.
For capture lifecycle and ownership, see [capture-flow.md](capture-flow.md).

## Architecture layers

```
┌─────────────────────────────────────────────────────────────────┐
│  UI                                                             │
│  Session chip + menu · IoSourcePickerDialog                     │
├─────────────────────────────────────────────────────────────────┤
│  useIOSessionManager        app-level orchestration             │
├─────────────────────────────────────────────────────────────────┤
│  useIOSession               per-subscriber React hook           │
├─────────────────────────────────────────────────────────────────┤
│  sessionStore               Zustand state, WS message routing   │
├─────────────────────────────────────────────────────────────────┤
│  WebSocket transport        binary frame/event delivery         │
├─────────────────────────────────────────────────────────────────┤
│  Rust backend (io/mod.rs)   IOSource trait, session lifecycle   │
└─────────────────────────────────────────────────────────────────┘
```

All frame data and most session events are delivered over a local WebSocket
rather than Tauri events — see [§ WebSocket transport](#websocket-transport).

---

## 1. Source traits

Every IO source declares its capabilities via two embedded structs on
`IOCapabilities` ([crates/wiretap-app/src/io/traits.rs](../crates/wiretap-app/src/io/traits.rs)):

```
┌──────────────────────────────────────────────────────────┐
│  InterfaceTraits                                         │
│    temporal_mode:  "realtime" | "recorded"               │
│    protocols:      ["can"] | ["canfd","can"]             │
│                    | ["serial"] | ["modbus"] | ...       │
│    tx_frames:      bool  (CAN, Modbus, framed serial)    │
│    tx_bytes:       bool  (raw serial)                    │
│    multi_source:   bool                                  │
├──────────────────────────────────────────────────────────┤
│  SessionDataStreams                                      │
│    rx_frames:      bool  (produces FrameMessage batches) │
│    rx_bytes:       bool  (produces raw serial bytes)     │
│  serial_link:      bool  (the transport is a serial link)│
└──────────────────────────────────────────────────────────┘
```

**`serial_link` is not `rx_bytes`.** The first says the transport is a serial
link the Discovery serial view belongs on; the second says raw bytes are actually
on the wire. A SLIP or Modbus RTU port is the first without the second, and the
two were one field until it had to mean both — Discovery tested `rx_bytes` to
decide whether to show the serial view at all, so making `rx_bytes` truthful
would have hidden the Raw Bytes and Framed tabs from every framed-serial source.
A FrameLink RS-485 interface is neither: it contributes `Protocol::Serial` to the
trait union but delivers framed messages, and its kind is `framelink`.

Both fields are non-optional on `IOCapabilities`. When multiple interfaces are
combined through `IOBroker`, `validate_session_traits()` merges them:
temporal modes must match, protocols are unioned, tx flags are OR'd. Sources
with `multi_source: false` cannot be combined with others.

The frontend asks the same questions of a *profile* before any session exists.
`list_profile_traits` serves each kind's and each profile's traits, read off the
buses its reader would open (`device_kinds::KINDS` holds the per-kind columns),
and `profileBusStore` caches them. The picker checks a multi-source selection
with `validate_source_selection`, which runs `validate_session_traits` and the
gs_usb adapter check over the profiles it holds.

### Source inventory

| Source            | Module                                   | Temporal  | Protocols     | tx_frames | tx_bytes | multi |
|-------------------|------------------------------------------|-----------|---------------|-----------|----------|-------|
| GVRET (TCP/USB)   | [io/gvret/](../crates/wiretap-app/src/io/gvret/)  | realtime  | can           | ✓         | ✗        | ✓     |
| slcan             | [io/slcan/](../crates/wiretap-app/src/io/slcan/)  | realtime  | can, canfd    | ✓/✗       | ✗        | ✓     |
| gs_usb            | [io/gs_usb/](../crates/wiretap-app/src/io/gs_usb/)| realtime  | can, canfd    | ✓/✗       | ✗        | ✓     |
| SocketCAN         | [io/socketcan/](../crates/wiretap-app/src/io/socketcan/) | realtime | can, canfd | ✓         | ✗        | ✓     |
| Serial (framed)   | [io/serial/](../crates/wiretap-app/src/io/serial/)| realtime  | serial¹       | ✗         | ✗        | ✓     |
| Serial (raw)      | [io/serial/](../crates/wiretap-app/src/io/serial/)| realtime  | serial        | ✗         | ✓        | ✓     |
| MQTT              | [io/mqtt/](../crates/wiretap-app/src/io/mqtt/)    | realtime  | can           | ✗         | ✗        | ✗     |
| Modbus TCP        | [io/modbus_tcp/](../crates/wiretap-app/src/io/modbus_tcp/) | realtime | modbus | ✗         | ✗        | ✓     |
| Modbus scan²      | [io/modbus_tcp/scan_source.rs](../crates/wiretap-app/src/io/modbus_tcp/scan_source.rs) | realtime | modbus | ✗ | ✗ | ✗ |
| FrameLink         | [io/framelink/](../crates/wiretap-app/src/io/framelink/) | realtime | (per rule) | ✓ | ✗        | ✓     |
| Virtual device    | [io/virtual_device/](../crates/wiretap-app/src/io/virtual_device/) | realtime | can\|serial | loopback | loopback | ✓ |
| WireTAP backend   | [io/recorded/backend_api.rs](../crates/wiretap-app/src/io/recorded/backend_api.rs) | recorded | can \| modbus_rtu³ | ✗ | ✗ | ✗ |
| Capture replay    | [io/recorded/capture.rs](../crates/wiretap-app/src/io/recorded/capture.rs) | capture | (inherited) | ✗ | ✗ | ✗ |

¹ Framed serial (SLIP, Modbus RTU, delimiter) emits frames, not raw bytes.
² A discovery sweep, not a device you configure — see *Modbus discovery* below.
  It cannot be paused (there is no coherent half-way state to pause into) and it
  ends itself when the sweep finishes.
³ One per profile: the gateway's archive has a `protocol` column and every read
  on it is CAN unless asked, so the profile names which it reads
  (`apiclient::ArchiveProtocol`). A Modbus archive row is a whole RTU message,
  `id` = unit << 8 | function, delivered as `modbus_rtu` — not `modbus`, which
  is a register poll and would read that word as a register number.

**Bus mappings are built from the profile, and that is a known gap.**
`sessions::profile_bus_mappings` runs before a connection exists, so the only
thing it can read is the profile's `interfaces[]` — an array the frontend writes
after a successful probe. When that probe never ran the array is absent and the
mapping falls back to a single `can0`. For FrameLink that is a **silent drop, not
a mislabel**: the device does send `iface_index 1` frames and `reader.rs`
discards them at `if !my_interfaces.contains(&sf.iface_index)`, with nothing
logged and no bus dimension in the view to suggest anything is missing. Measured
against the Home Assistant add-on, which serves the same interfaces on both its
endpoints, an unprobed FrameLink profile saw 20 of the 26 ids GVRET saw — the 6
it lost were all on bus 1. Probing the profile takes it to
`available_buses: [0, 1]` and 90 unique ids, i.e. parity with GVRET, which is why
the always-visible Probe button is the answer until the gap below is closed.

**One enumerator, in Rust (2026-09-03).** `profile_bus_mappings` is now the only
thing that answers "which buses does this profile declare", for every kind:
`parse_interfaces_from_profile` (GVRET `interfaces[]`, its `_probed_bus_count`
fallback, and virtual) falling through to `create_default_bus_mapping` (FrameLink
`interfaces[]` and the legacy single-bus tail). `get_profile_bus_mappings`
exposes it to the frontend, which caches it in `stores/profileBusStore.ts` —
the picker and the session graph no longer derive a bus list of their own. Two bugs fell out of the old arrangement
and are fixed: the TypeScript copy read `interfaces[]` for FrameLink but *not*
for GVRET or virtual, so a probed 2-bus GVRET reached a multi-source session as
one bus-0 mapping; and `resolve_source_config` synthesised a lone `device_bus: 0`
mapping whenever the frontend sent none, which is how *any* multi-interface
device lost its extra buses on that path. `apply_bus_mapping` passing an unmapped
device bus through unchanged is what made the GVRET half invisible — the frames
still arrived, un-remapped, while `available_buses` and `transmit_routes` never
knew the bus existed.

**Rust allocates a session's output buses.** `open_session` with `sources`
and `add_source_to_session_cmd` take each source as `{profile_id, overrides?}`.
`allocate_output_buses` lays the sources' buses end to end — the profile's
declared buses, else as many as a cached multi-bus probe counted, else one —
counting a disabled bus too so unticking it moves nothing, then applies the
`BusOverride`s (enabled, output bus, protocol) the user set in the picker. An
added source starts after the highest output bus the session already holds. The
picker shows `preview_source_buses`, the same allocation for the same input, and
the open returns what it allocated so the app labels each bus from it. The
picker and the session manager used to count separately and could put two
sources on one bus; `io/bus_mapping/ts-allocation-golden.json` pins where.

**A bus carries a protocol, and its traits follow from it (2026-09-03).** Each
`BusMapping` has a `protocol` — the *input*, set from the profile's saved value
and overridable per session by the source picker's per-bus dropdown — alongside
two *outputs* the frontend never sends: `traits`, always
`traits::traits_for_protocol(protocol)`, and `supported_protocols`, the options
the dropdown renders. `traits::normalise_bus_traits` re-derives both on the way
in, on the session-create path (`allocate_output_buses`) and the running-session
hot-swap (`io::update_source_bus_mappings`) alike, so a stale or hand-written
traits blob cannot claim a capability the protocol beside it does not imply.
Seven copies of the protocol→traits match had accumulated across `sessions.rs`
and the GVRET module; there is now one. (`BusMapping` itself now lives in
`io/bus_mapping.rs` — it was only ever in the GVRET module because GVRET was the
first driver to need it.)

The protocol is taken as given rather than checked against the kind.
`traits::supported_protocols_for_kind` answers per *kind* and is deliberately a
default for the picker, not a gate: it is coarser than the truth, since a
FrameLink RS485 port or a virtual Modbus adaptor carries a protocol its kind's
list does not mention. A mapping that knows its own narrower list keeps it.

What this changes is **capability reporting** — the traits `IOBroker::new`
combines, and through them the FD checkbox in the transmit editor, the CAN-vs-
serial transmit view, and toolbox gating. It selects no codec: readers still
dispatch on `profile.kind`. Modbus on a serial port is a different mechanism
again (`framing_encoding: "modbus_rtu"` plus the attached catalogue's protocol),
which is why the dropdown deliberately does not offer it — a third way to say
the same thing would be free to disagree with the other two.

Two disagreements fell out and are fixed: `enable_fd` on slcan / gs_usb /
socketcan was read by the frontend registry but ignored by Rust, so an
FD-enabled slcan was *shown* FD-capable and *ran* classic CAN; and a probed-but-
unconfigured GVRET advertised CAN FD while the same device with a saved bus list
advertised plain CAN. Both now come from one derivation, and plain CAN is the
default a bus gets until something says otherwise.

**A source now revises its mappings once connected (2026-09-03).** The profile
is the starting guess; the device gets the last word. A driver that can
enumerate its interfaces sends `SourceMessage::MappingsResolved(source_idx,
mappings)`, the merge task records it under that source's **profile id**, and
`IOBroker` reads through it in all four places that matter —
`combined_capabilities().available_buses`, `effective_session_traits()`,
`route_for_bus()` for transmit, and `broker_configs()`, which is what the
session graph draws its bus handles from. Reconciliation rule, shared by both
drivers: the device decides which buses exist; a profile entry overrides only
`enabled` and `output_bus`; a bus the profile has never seen streams by default;
one the device does not report is dropped.

An earlier attempt (`91396ac`, reverted in `e2ad44d`) did the FrameLink half only
and was pulled because `available_buses` and `transmit_routes` were both built
pre-connect: frames arrived tagged `bus: 1` while transmit rejected bus 1 as
having no source. That objection is what the read-through closes — the eager
`transmit_routes` table is gone entirely, so there is one definition of the
routing rules rather than a pre-connect one and a post-connect one.

Both GVRET transports reconcile, and share one enumeration policy in
`gvret/common.rs::mappings_from_num_buses`: a device that answers is reconciled
to its count; a live link that stayed quiet keeps the profile's mappings (as
FrameLink does when a device reports no interfaces); a link that closed or
errored fails the source immediately, naming which of the two happened. Keeping
those apart is deliberate — collapsing them once reported a dead endpoint as a
device that ignores the command, which sends the reader at firmware instead of
at the network.

`probe_gvret_tcp` and `probe_gvret_usb` ask through the same `query_num_buses`
(hence its timeout parameter — a probe may wait longer than a reader), and
differ only in what they do with silence: a probe reports single-bus rather than
refusing, because its job is to let you add the device. Add a fifth caller by
reusing that function, not by writing the exchange again — the two probes used to
carry their own copy, and answered silence the opposite way from the streaming
path. Note FrameLink still spells the keep-the-profile rule itself in
`reconcile_bus_mappings`, so the two drivers agree by convention, not by
construction; the register carries the entry.

**Residual gap.** The serial half of `IOCapabilities` is settled before any
driver runs: `device_kinds::resolve_serial_framing` resolves a source's framing
from the session override, then the profile, then the kind default, and writes it
onto `SourceConfig` at creation — so `IOBroker` reads a settled answer rather
than an absence. That fixed the fields being *wrong*; they are still a
pre-connect guess, and a FrameLink RS-485 interface discovered at connect does
not flip a session into byte mode.

**Resolve serial framing once, at session creation.** `SourceConfig.framing_encoding`
used to be `None` for single-source sessions, on the reasoning that the reader
would read it off the profile — and it did. But `IOBroker` reads that same field
to decide `emits_raw_bytes`, `has_framing` and `rx_frames`, all *before* the
reader exists, and an absent framing read as `"raw"`. A SLIP or Modbus RTU device
opened on its own therefore got a bytes capture nothing wrote to, **no frames
capture at all**, and every framed row dropped by `append_frames_to_session`. Two
consumers deriving the same fact from the same optional field, one of them ahead
of the value being known, is the shape to watch for.

`has_framing` and `rx_frames` were two statements of the second rule, and only
one knew about live `set_framing` overrides; both now call
`IOBroker::emits_frames()`. **Add a new stream fact there, not beside it** — the
three that exist (`rx_frames`, `rx_bytes`, `serial_link`) are already computed at
three different times, which is the open register entry above.

**A serial setting is declared in one place and threaded whole:
`io::broker::SerialOverrides`.** `SourceConfig` embeds it with `#[serde(flatten)]`,
so the wire shape stays the flat keys the frontend sends; `MultiSourceInput`
flattens the same struct; the single-device command takes it as one argument; and
`run_source_reader` passes the `SourceConfig` down to `parse_profile_for_source`
rather than exploding it. **`parse_profile_for_source` returns a fully resolved
config** — framing, raw-bytes, CRC and both extraction triples — so no caller
re-applies an override afterwards; doing that in the spawner was how a session's
frame-id override reached the reader only because someone remembered to. On the
frontend the mirror is one `InterfaceFramingConfig` in `api/io.ts` and one
`serialPayload()`, used by all three send sites and by the picker.

**This was five enumerations of the same list, and every one of them had lost
something.** Three Rust structs and two parameter ladders down to the reader; three
TypeScript mappings, of which `createMultiSourceSession` had dropped
`min_frame_length`; and a second, narrower `PerInterfaceFramingConfig` in the
store that carried only `encoding` and `delimiterHex` — so the picker's *Capture
raw bytes* and *Validate CRC* ticks reached nothing at all, on any path. **A
setting enumerated at N sites is a setting silently dropped at the N+1th**, and
the compiler cannot help, because every one of those lists was individually
well-typed. Add a serial setting to `SerialOverrides` and it reaches the reader
on its own.

**A FrameLink device serves exactly one TCP client**, so `io/framelink/shared.rs`
pools one connection per device and every consumer — the reader and the ~40
rules/signal commands alike — holds a `ConnectionLease`. The last lease dropping
starts a 30 s linger, after which one process-wide sweeper evicts the entry;
dropping the last `Arc<FrameLinkSession>` runs its `Drop`, which aborts the IO
task and closes the socket (there is no explicit close to call). The linger is
what keeps a burst of short-lived rules commands on one warm connection. A
connection is created already idle, because a probe connects and reads the cache
without ever taking a lease. Before releasing, a reader calls `stop_stream` for
its interfaces — the connection may outlive the session, and nothing would be
reading those frames — bounded by a short timeout, since `STREAM_STOP` is sent
with no ACK flag and the library otherwise waits out its full 15 s command
timeout for a reply that never comes, once per interface, inside session stop. **Do not hand out a bare `Arc<ManagedConnection>`**: the
pool previously had no `remove` at all, so a stopped session held the device's
only client slot for the life of the process.

**Host resolution.** TCP-based sources accept either a hostname or a literal IP
for their host. FrameLink, the GVRET TCP probe and the Modbus scanner resolve
through [`io/net.rs::resolve_host_port`](../crates/wiretap-app/src/io/net.rs), a
wrapper over `tokio::net::lookup_host` that bounds the lookup with `DNS_TIMEOUT`
and classifies failures as `IoError::DnsResolution`. The GVRET TCP reader and the
Modbus TCP poll hand `net::tcp_endpoint` to `wslib-tcp`, which resolves with its
own bound; GVRET words the library's resolve failure the same way
(`gvret/tcp.rs::connect_failed`). New TCP transports must do one or the other —
parsing `"host:port"` straight into a `SocketAddr` accepts only numeric IPs and
rejects any DNS name with "invalid socket address syntax".

MQTT and the WireTAP backend API are the exceptions: their client libraries
(rumqttc, reqwest) resolve internally, so the helper cannot wrap them. They get a
library-level bound instead — `net::CONNECT_TIMEOUT`, applied through
`NetworkOptions::set_connection_timeout` for MQTT and `connect_timeout` on the
one `apiclient::HTTP` client the backend's query *and* stream paths share — so an
unroutable address fails in seconds rather than inheriting the OS default.
Neither kind declares a `timeout` in `device_kinds`, so the bound is fixed rather
than per-profile. **New backend HTTP work goes through `apiclient::http()`**; a
second `reqwest::Client` is a second connection pool that has to be told about
the bound separately, which is how the streaming path came to lack one.

**Resolve first, then connect to the returned `SocketAddr`.** Passing a
`(host, port)` tuple to `TcpStream::connect` resolves *inside* the connect
future, so a DNS failure is indistinguishable from an unreachable host. That is
not hypothetical: `getaddrinfo` does not fail fast when the resolver itself is
unreachable (a VPN dropping, say) — it blocks until libc gives up. Before this
was bounded, GVRET TCP reported `[gvret_tcp(host:23)] connect timed out` for a
DNS outage, and FrameLink — which resolved *outside* its 5s timeout — hung
indefinitely with no message at all. A hostname problem and a connectivity
problem have different fixes, so they must read differently.

**A session whose sources all failed reports failure.** `IOState::Error` was
declared but never constructed, and the merge task emitted `stream-ended`
`complete` regardless — so a session that never carried a frame reported a clean
finish while `get_session_state` still said `Running`, and only the frontend
store knew otherwise. The merge task keeps the last source error and, on exit,
picks its reason through `stream_ended_reason(stopped, had_error)`: a deliberate
stop outranks everything, otherwise an error beats `complete`. Because the merge
task is detached and cannot reach the broker's `state` field, it writes to a
shared `fatal_error` slot that `IOBroker::state()` consults *ahead of* that
field; `start` and `stop` both clear it. On the frontend, `StreamEnded` maps
reason `error` to `ioState: "error"` — collapsing every non-paused reason to
`"stopped"` would overwrite the failure that arrived moments earlier.

**Device errors.** The serial-family readers (serial, slcan, gvret_usb) word a
read failure through `IoError::device_stream_error_message`, with
[`serial::utils::probe_serial_presence`](../crates/wiretap-app/src/io/serial/utils.rs)
(`serialport::available_ports`) telling access-denied apart as *in use* vs
*disconnected* — `serial/reader.rs::line_lost` for a serial port,
`can_task::port_lost` for slcan and gvret_usb — so the message names the device
and says what to do rather than a raw `os error`. Stream errors are shown once,
centrally, by the `SessionError` handler in `sessionStore.ts` — per-app `onError`
handlers only log (they must not raise their own dialog, or Sentry double-reports).

That central handler suppresses a small set of *expected* errors without a
dialog. Keep the predicate narrow and anchored (`EXPECTED_MISSING_ENTITY` matches
only a `Session`/`Capture` that has already gone — a teardown race). It was once
a bare `includes("not found")`, which also swallowed real faults on this channel:
SocketCAN's "pkexec not found", gs_usb's "Device not found" and FrameLink's
"Device '…' not found via discovery" all reached the error state with nothing
shown. When adding an error message, check it cannot be caught by that filter by
accident — and note the sibling `includes("Modbus read error")` clause is still an
unanchored substring test.

FrameLink joined that ladder late, and the gap was expensive. `fetch_capabilities`
used to return an empty probe on both its error and timeout paths, so
`connect_by_address` pooled a half-open connection, named it `host:port` and
returned `Ok`. A Home Assistant add-on speaking FrameLink protocol v3 to a
WireTAP built against v1 therefore presented as a **healthy session that streamed
nothing** — no dialog, no error state, `Running` throughout. A device that cannot
describe itself is not a device we have connected to: the failure is now an
`IoError::Timeout`/`IoError::Protocol` and the session errors out. Likewise a
FrameLink stream channel closing unasked-for is an `Error`, not the `Ended` it
used to send.

**`Ended` now carries an `EndReason`, and the merge task branches on it.**
*`Ended` = we asked; `Error` = we didn't* was a convention every producer agreed
on by spelling `"stopped"` or `"disconnected"` into a free-text reason, and the
merge task read neither — so a GVRET adapter pulled out of its socket, or a
serial port that returned EOF, ended the run as `"complete"`. `EndReason::Disconnected`
is the one variant `is_fault()` returns true for, and the merge arm raises
`emit_session_error` for it exactly as the `Error` arm does. A new driver has to
choose a variant, which is the point: the contract is checked rather than spelled.

**A FrameLink timeout is diagnosed, not just reported.** The protocol has no
handshake — `connect` writes nothing, so a successful TCP connect proves only
that a socket opened, and a peer on a different protocol version drops our
frames *before dispatch* without replying. A timeout is therefore ambiguous, so
[`framelink/version_probe.rs`](../crates/wiretap-app/src/io/framelink/version_probe.rs)
asks the device directly: one `PING` per protocol version `0..=15` in a single
write, then one read. The device answers the single dialect it understands and
ignores the rest, and `parse_frame` reports a foreign peer's version in
`FrameError::UnsupportedVersion(v)` — so nothing needs hand-parsing, and only
the outgoing header is assembled by hand (a test pins it byte-identical to
`build_frame`, which can only stamp our own version). Four outcomes: the peer
speaks *v* (name both versions, point at firmware upgrade — which works, since
SMP shares nothing with this codec); it answered unintelligibly (firmware
predating the CRC removal, which shipped without a version bump); it speaks our
version (so the fault is elsewhere — report the original error and do **not**
claim a mismatch); or silence, which on a device that serves exactly one client
is `IoError::busy`.

Three constraints on that path, each of which was got wrong first:

- **Drop the `FrameLinkSession` before probing.** One client at a time means the
  probe cannot connect until the failed session's socket is closed.
- **Only probe a timeout.** A decode failure means the device already answered
  in our version, so the verdict is necessarily "same version" and the window is
  spent to reach an arm that discards it.
- **One read, not a drain.** `read_to_end` returns at EOF and the device holds
  the socket open, so waiting for it burned the whole window even when the reply
  arrived immediately — and reading a cancelled `read_to_end`'s buffer relies on
  behaviour tokio does not specify.

---

### Connection defaults — one table

What a device kind's `connection` map holds — its defaults and its required
fields — is declared once, in
[io/device_kinds.rs](../crates/wiretap-app/src/io/device_kinds.rs). Read it before adding
a device kind or a connection field.

**Defaults are resolved at read time, never written to disk.** The `req_*` and
`conn_*` accessors take the profile's value, else the kind's declared default,
so a profile hand-edited into `settings.json` and one built by the form behave
identically. `apply_defaults` exists for the other job — seeding a *new*
profile's map — and must not be used on a profile about to be saved: a default
written into `settings.json` stops being a default, and changing it in a later
release would then reach only profiles created after the change.

`req_*` returns a named error for a field it cannot resolve; `conn_*` returns
`Option` and is for the three fields the table deliberately leaves undeclared,
where absent is itself an instruction (`gs_usb.serial` — take whichever adapter
is there; `socketcan.bitrate`/`data_bitrate` — leave the interface as the system
configured it).

This replaced five copies of the table in Rust — the broker spawner,
`create_reader_session`, `probe_device`, `probe_gvret_device` and
`modbus_endpoint` — which had already drifted from the four in TypeScript. Three
disagreements were resolved in the process, the third of them a real fault:

| field | was (Rust) | was (TS form) | now |
|---|---|---|---|
| `gvret_tcp.host` | `127.0.0.1` | `192.168.1.100` | `192.168.1.100` |
| `modbus_tcp.host` | `127.0.0.1` | `192.168.1.100` | `192.168.1.100` |
| `slcan.silent_mode` | `false` | `true` | `true` |

An slcan profile saved before `silent_mode` existed was **shown as listen-only
and run as active** — `IOConnectionFields` renders `silent_mode !== false` while
the reader took `.unwrap_or(false)`. `transmit.rs` had it right (`true`); the
reader was the one that disagreed, which is why the symptom was an adapter
ACKing on a bus the user believed it was only listening to.

The form seeds from `default_connection_for_kind`. Defaults are written into a
profile when it is stored, and validation runs there too: every device write
(`create_device`, `update_device`, `save_ad_hoc_device`, `reconfigure_device` in
[`io::profiles`](../crates/wiretap-app/src/io/profiles.rs)) fills blanks with
`apply_defaults` and checks `validate_profile` against every saved and ad-hoc
device, rejecting with a `DeviceWriteError` the form translates.

---

## 2. Source selection

All sources — hardware devices, databases, recorded sources, and captures — are
selected through a single dialog, [IoSourcePickerDialog](../frontend/wiretap-ui/src/dialogs/IoSourcePickerDialog.tsx).
Clicking the session chip opens the **session menu**; its **Change source** item
opens the picker (with no current source, clicking the chip opens it directly).

```
┌────────────────────────┐   Change source    ┌──────────────────────────┐
│   Session chip + menu   │  ───────────────▶  │  IoSourcePickerDialog    │
│    (SessionControls)    │                    │                          │
└────────────────────────┘                    │  Loads on open:          │
                                              │   • IO profiles          │
                                              │   • Orphaned captures    │
                                              │   • Active sessions      │
                                              │   • Profile usage map    │
                                              └────────┬─────────────────┘
                                                       │
                                     ┌─────────────────┼─────────────────┐
                                     ▼                 ▼                 ▼
                               realtime source   recorded source     pick an active
                               (profile)         (backend, capture) session to join
```

Action buttons are **trait-driven**. A source with `temporal_mode: "realtime"`
gets `[Connect]`; a `recorded` source gets `[Load]` and `[Connect]`. An
existing session gets `[Join]` / `[Restart]` / `[Resume & Join]`. Joinability
is gated by `InterfaceTraits.multi_source`.

### Where a device lives — saved and ad-hoc profiles

A device is an `IOProfile`, and it lives in one of two places:

| | Saved | Ad-hoc |
|---|---|---|
| Stored in | `settings.json` (`io_profiles`) | `io::ephemeral`, in memory |
| Id | `io_<epoch_ms>` | `adhoc_<epoch_ms>` |
| Lifetime | Forever | This run |
| `IOProfile.ephemeral` | `false` (skipped on serialise) | `true` |

**Every profile consumer sees both, with no code of its own.**
`settings::load_settings` (and `load_settings_sync`) call
[`ephemeral::overlay`](../crates/wiretap-app/src/io/ephemeral.rs), which appends the
ad-hoc devices to `io_profiles` on the way out; `save_settings` drops them again
on the way in. So `choose_profile_by_id`, `resolve_source_configs`, the broker
spawner, `probe_device`, transmit, Modbus and MCP all resolve an ad-hoc device by
id exactly as they resolve a saved one. The alternative — a resolver threaded
through ~22 lookup sites, several returning a borrowed `&'a IOProfile` — is what
this avoids.

Two rules hold the design up, both enforced in Rust:

- **A saved profile wins an id collision** (`overlay` skips an id already
  present), and `create_device` mints both kinds of id, each with its own prefix
  and re-drawn past any id already in use, so the collision cannot be created.
- **An ad-hoc device cannot be discarded while a session holds it** — the
  session would be left pointing at a profile nothing can resolve. The UI hides
  the affordance; `unregister_ephemeral_profile` enforces it against races.

The frontend keeps the two apart: `normalizeSettings` filters `ephemeral` out of
`io_profiles`, and [`useAllIOProfiles`](../frontend/wiretap-ui/src/hooks/useAllIOProfiles.ts) merges
the settings store with `adHocProfileStore` for anything that feeds session
start. `useIOSessionManager` resolves ids through a `findProfile` that also
reads the ad-hoc store imperatively — a device registered and connected in the
same handler is not in the prop array's closure yet.

### Reconfiguring a device

Changing a device's connection parameters — bitrate, baud rate, 8N1, host, port
— is **one backend command**,
[`io::profiles::reconfigure_device`](../crates/wiretap-app/src/io/profiles.rs):

```
reconfigure_device(profile_id, connection, session_ids)
        │
        ├─ apply_defaults, validate       blanks filled; refused as on create
        ├─ credentials::split_secrets     saved profiles: secrets → keyring, markers stay
        ├─ write                          settings.json, or the ephemeral registry
        ├─ clear_probe_cache              the id is unchanged; the device may not be
        └─ reload_session_source          for each session given
```

The steps are inseparable, which is why it is one command rather than a frontend
sequence: the profile must be written *before* the source respawns, or the device
comes back on the settings that were just replaced.

`reload_session_source` re-applies the bus mappings the source already has, which
is one `ReplaceSource` command to the broker's merge task, which stops the reader and
holds its successor in the same step, and re-reads the profile when it respawns the
source. As a separate remove and add, the old reader's `Ended` could land between
them and end the stream of a session with no other source. **The session id does not change**, so every app
watching simply sees the device reconnect. **Neither does its capture**: the hot swap
never calls the broker's `start()`, which is what orphans a session's captures, so
frames keep appending to the same capture and the WS frame offset runs on. A source
outside the broker (MQTT) is rebuilt and restarted, and reopens its capture with
`capture_store::resume_session_capture` rather than creating a second one.

Reconnecting is a session-lifecycle operation, not a device capability: no device
can re-tune a bitrate or a baud rate in place, so there is nothing per-type to
dispatch on. It needs `broker_configs()`, so a single-source session (which boxes
its device directly) reports the limit rather than failing obscurely.

Two surfaces open this, both landing on the same command:

- **The session menu's interface rows** ([SessionControls](../frontend/wiretap-ui/src/components/SessionControls.tsx)),
  one menu item per device, so a multi-bus session needs no "which device?" step.
  Each shows its buses and a one-line summary of its connection
  ([connectionSummary](../frontend/wiretap-ui/src/utils/connectionSummary.ts)), with a
  Listen-only or Acknowledges badge on a CAN adapter. A capture session lists none.
- **The pencil on a device row** in the source picker, which reconnects every
  session holding the device.

Both open [DeviceSettingsDialog](../frontend/wiretap-ui/src/dialogs/DeviceSettingsDialog.tsx), hosted
once at the app root and driven by `deviceEditorStore`. It dispatches globally
rather than taking a prop because the action is app-agnostic — the backend does
the whole thing from `(profileId, sessionIds)` — and the alternative is a prop
threaded through six app top bars.
[DeviceEditor](../frontend/wiretap-ui/src/dialogs/io-source-picker/DeviceEditor.tsx) inside the
picker is **creation only**; it needs the kind selector, the name and the connect
that follows, none of which apply to a device that already exists.

---

## 3. From dialog to backend

```
IoSourcePickerDialog
        │   (Connect / Load / Join / Switch clicked)
        ▼
useIOSourcePickerHandlers
        │   ── onBeforeStart() app cleanup hook
        │   ── merges framing / bus mappings / time bounds
        │   ── routes to manager method
        ▼
useIOSessionManager
        │   watchSource(profileIds[], opts)       unified entry
        │   loadSource(profileIds[], opts)        (recorded ingest)
        │   joinSession(sessionId)
        │   ── generates session ID (see § prefixes)
        │   ── onBeforeWatch callbacks
        │   ── flags: isWatching / isLoading
        ▼
useIOSession              (wraps one sessionStore session for one subscriber)
        │   ── registers unique subscriberId
        │   ── subscribes to WS messages for this session
        │   ── exposes start/stop/pause/resume/seek/leave/reinitialize
        ▼
sessionStore.openSession
```

### IO-profile secrets

A profile's passwords and API keys are **not** in `settings.json` — the
connection map holds only a `_{field}_stored: true` marker, and the value lives
in the OS keyring under `IO_PROFILE_SERVICE`
(`com.wiredsquare.wiretap.io-profiles`), account `{profile_id}:{field}`.
Catalogue-sharing tokens are in a separate bucket (see
[catalog-sharing.md § Auth](catalog-sharing.md#auth)).

Resolve secrets through **`credentials::resolve_secret(profile, field)`** — never
re-implement the marker check. It reads the keyring when the marker is set and
falls back to a plaintext connection value for pre-keyring profiles, so both
shapes work at every call site (`sessions.rs` API/MQTT branches,
`dbquery.rs`). `apiclient.rs` uses the `has_stored_marker` predicate directly
because it distinguishes "marker set but no entry" from "keyring error" in the
message it returns.

Only the prefixed marker is recognised. Unprefixed variants (`password_stored`)
were never written by any release and their read support has been removed.

Writing is the mirror of that, and equally not to be re-implemented:
**`credentials::split_secrets(&mut profile)`** moves any plaintext secret out of
`connection` into the keyring and leaves the marker. Every path that persists a
profile goes through it — a password left in `connection` would be serialised
into `settings.json`, which `save_settings` does nothing to prevent. A field the
caller did not supply is left alone, so an edit that never touched the password
keeps the stored one rather than clearing it. Ad-hoc devices deliberately skip
it: they never reach disk, and `resolve_secret` falls back to the inline value
when there is no marker.

**Legacy namespace drain (transitional).** Entries written before the CANdor →
WireTAP rename sit under `com.candor.io-profiles`. `get_credential` falls back to
that namespace, copies the value into the live one and deletes the old entry, so
a secret migrates on its way to being used; `migrate_legacy_io_profile_credentials`
additionally sweeps entries nothing ever reads, called via `spawn_blocking` from
`setup` — deliberately **off** the pre-first-paint path, because `setup` reads
settings synchronously and keyring access is OS IPC that can block or prompt.
Deletes clear both namespaces, or the fallback would resurrect a deleted secret.
`credentials.rs`'s module doc names the deletable unit; remove it once 0.10 is
well established.

### Session ID prefixes

Session IDs are independent of profile IDs. Format: `{prefix}_{6-hex}`. Every
one is minted by Rust's `generate_session_id`, which takes a `SessionPurpose`:
`sources` (profile or capture ids), `ingest` or `modbus_scan`. The MCP open and
scan tools mint through the same function. The prefix is **cosmetic**: nothing
classifies a session by its id. A session's kind is `source_type`, which
registration (`RegisterSubscriberResult`) and the roster both carry.

`generate_session_id` resolves the `b_` vs `f_` choice for a serial profile
itself, through `device_kinds::resolve_serial_framing` — the frontend cannot know
a profile's framing before the session exists. An explicit `emit_raw_bytes` from
the picker still wins.

| Prefix    | Meaning                                                   |
|-----------|-----------------------------------------------------------|
| `f_`      | realtime + rx_frames (CAN, framed serial, GVRET, gs_usb…) |
| `b_`      | realtime + rx_bytes (raw serial)                          |
| `m_`      | realtime with a Modbus source                             |
| `t_`      | recorded (WireTAP backend)                                |
| `c_`      | replay of a stored capture                                |
| `s_`      | a profile the settings do not hold                        |
| `load_`   | file ingest                                               |
| `m_scan_` | Modbus register or unit-id sweep                          |

Captures have their own immutable `capture_id` (6–8 char random string such
as `xk9m2p`). **The capture ID is not the session ID** — a session replaying
a capture gets a fresh `c_` session ID that owns the capture. See
[capture-flow.md § Identity](capture-flow.md#3-identity).

### `sessionStore.openSession` steps

One Rust command, `open_session(session_id, subscriber_id, app_name, opts)`
([sessions/open.rs](../crates/wiretap-app/src/sessions/open.rs)), joins or
creates, starts and registers. The store:

1. Sets up the session's WebSocket handlers and subscribes its channel, and waits
   for the subscription, so a source the open starts loses no frames
   (see [§ WebSocket transport](#websocket-transport)).
2. Calls `open_session`. Rust waits out any operation in flight on the id (a
   same-id teardown included), then:
   - joins a live session, registering the subscriber; or
   - reopens a live session on `opts.sources`, every subscriber staying on it
     (see [§ Reopen](#reopen--a-new-source-under-the-same-id)); or
   - creates it from `opts.sources` (devices merged), else from `opts.source_id` or
     the session id itself, as a capture when that names one and a saved profile
     otherwise. A session it creates is started unless it replays a capture or `connect_only` is set, and the
     start's refusal comes back as `start_error`, the session left in its error
     state.
3. Records what Rust reported — state, capabilities, capture (a capture session's
   is the capture it replays), counts, `source_kind` (`device` or `capture`) and
   `mode` — and shows `start_error` (or an earlier `startup_error`).

`mode` (`SessionMode`: live, recorded, capture, replaying) is what the manager's
`isRealtime`, `isCaptureMode` and `canReturnToLive` read; only `replaying`, a device
session replaying the capture it streamed, can return to live. Registration, the
roster and every scoped `SessionLifecycle` carry it.

A refusal is a `SessionRefusal`: `not_found` when there is no session and nothing
to open one from, which the hook treats as expected, or `failed`. `stop` and the
two seeks reject the same way.

One subscriber's opens and leaves run in the order they were asked for, and a
view holds the session it is mounted on (`holdSession` / `releaseSession`): a
StrictMode remount, or an effect re-run on the same id, holds it again before the
release's leave runs, so the leave is skipped instead of raced.

### Headless open — the MCP path

[crates/wiretap-app/src/mcp/session.rs](../crates/wiretap-app/src/mcp/session.rs) is the Rust-native
equivalent of the flow above, for `open_session` with no window open. It calls the
same `open_from`, connect-only, under a subscriber per session (`mcp_<session id>`):
a subscriber is on one session at a time, and an agent may hold several. Then it:

- **Starts the source** after binding the catalogue — only when `Stopped`, since
  `start_session` is idempotent for `Running`
  but would restart a `Paused` one, which an explicit `session_id` can reach. If the
  start fails the session is destroyed rather than left holding the profile open.
- **Binds the profile's `preferred_catalog`** via `ws::dispatch::attach_catalog`,
  before the start, so frames decode from the first one. This is what puts a value
  on `ActiveSessionInfo.catalog_path` — which every session-aware panel mirrors
  one-way through `useSessionCatalog` — so a session later surfaced by
  `attach_source` arrives **decoded** in Decoder/Dashboard/Query rather than as a
  raw stream. A catalogue that fails to parse is logged and skipped; the session
  still opens.
- **Passes a time window through.** `start_time` / `end_time` / `speed` / `limit`
  reach `OpenSessionOptions`, each overriding the profile's own `connection` value
  without modifying the profile
  ([sessions/open.rs](../crates/wiretap-app/src/sessions/open.rs) — `profile_reader`).
  Without them a recorded source replays its entire archive from the head, which on
  a long-term store is rarely what an agent wants; `speed` defaults to `0` (as fast
  as the source allows).

- **Builds Modbus poll groups.** A Modbus session reads nothing until it is told
  what to poll, and that normally comes from the profile's catalogue. When the
  device has no catalogue yet — the whole point of discovery — `register_ranges`
  supplies an address range instead, via
  [`build_polls_from_ranges`](../crates/wiretap-app/src/io/modbus_tcp/ranges.rs). An
  explicit range **wins over** a present `preferred_catalog`, which is how you
  re-sweep a device whose catalogue you already know is incomplete. With neither,
  the open fails naming both remedies: silently sweeping an unknown industrial bus
  on an agent's behalf is not a safe default.

A keepalive task then touches the MCP subscriber every 10 s so the heartbeat
watchdog doesn't reap a session with no window attached, and drops the subscriber
from the roster once the session has gone. A Modbus scan the MCP starts gets the
same subscriber and keepalive.

### Modbus discovery

Three operations, in the order you'd use them against an unknown device:

| Step | Entry point | What it answers |
|------|-------------|-----------------|
| Probe | `modbus_probe_function_codes` | Which of FC01–FC04 does this device answer? |
| Sweep | `create_modbus_scan_session` → `ScanJob::Registers` | Which addresses exist? |
| Poll  | The picker's **Poll a register range**, or `open_session` with `register_ranges` | Which of them change? |

The probe is a plain call — at most four requests per unit, no frames, no
capture — so its verdict table lives in the toolbox store rather than arriving
through the frame path. It still opens a results tab like every other tool: a
verdict you read against the sweep you run next is not something to lose by
closing the dialog it was launched from. The sweeps are sessions
(`ModbusScanSource`), because owning a session
is what gets them a capture, the analysis tools, capture paging and
cancel-as-`stop_session`. The session id *is* the scan id, so sweeps against
different devices run concurrently; what cannot overlap is two sweeps of the same
`host:port`, which `create_modbus_scan_session` refuses by name.

All three take the device from a picker rather than from a session — see
*Connection contention* below for why they run with no source selected.

**Polling needs a poll set, and a catalogue is not the only way to author one.**
`modbus_polls_from_ranges` turns "read these addresses this often" into poll
groups, chunked and clamped to the protocol maximum per register type. The IO
source picker offers it for the selected Modbus source (`ModbusPollConfig` → the
picker's `modbusRanges`, built into `modbusPollsJson` in
`useIOSourcePickerHandlers` before the watch starts), which is what lets
Discovery open a Modbus session that actually reads something — a catalogue is
loaded only by the Decoder. It is off by default: enabling it puts continuous
traffic on someone's device. The control is session-level because
`modbusPollsJson` is: one poll plan is injected into every Modbus source in the
session, so a per-row control would promise a per-device plan the session cannot
keep. It carries the profile's unit id, since the poll loop sets the slave per
request and a spec that omits it silently reads unit 1.

**A range beats a catalogue** when both are present, in the UI and over MCP alike
(`mcp::session::open`): ticking the box is an explicit act, and re-reading a span
the catalogue already covers is how you check a catalogue you suspect is
incomplete. The two agreeing is the point — the same session should not poll
different registers depending on who opened it.

The interval is validated in `build_polls_from_ranges` (by the library's
`chunk_ranges`) rather than at each caller. A zero interval is not a fast poll:
it is refused before the poll task starts, where it would otherwise fail with no
diagnosis.

The distinction the probe draws is the load-bearing one. A Modbus **exception**
proves the device implements that function code and the address was simply wrong;
**silence** carries no information at all and usually means the function code is
unimplemented. The sweep treats them differently for the same reason: it bisects
a chunk that excepted (the reply localised the fault) but not one that went
silent, because bisecting silence turns a single sweep into thousands of
full-timeout requests. After `max_consecutive_timeouts` silences it abandons that
register type and records why.

**Progress rides the session channel.** A sweep's progress is pushed as
`ModbusScanState` (0x1A) on the scan session's own channel — the same one its
frames use — throttled to 2 Hz by the caller-side `SignalThrottle`. That
placement is load-bearing rather than tidiness: the terminal status and
`StreamEnded` now share one mpsc, so they are ordered rather than racing across
two transports, and because the whole state is *pushed*, `ModbusScanSource::stop`
clearing the scan-state store can no longer strand a reader that arrived late.
It was previously a Tauri event carrying nothing, answered by a command
round-trip.

**The results tab is opened once the session exists, not before.** Discovery's
`runModbusScan` creates the scan session, joins it, and only then calls
`startModbusScan`. The store record *is* the tab, so a sweep the backend refuses
would otherwise leave an empty one behind. (Until `ownsData` landed there was a
second reason: joining runs `onBeforeWatch`, which cleared every tool result
including the sweep's own — that is no longer true.)

**Scan tabs accumulate; analysis tabs do not.** `TOOL_TAB_CONFIG` marks the three
Modbus tools `ownsData`, and `clearAnalysisResults` skips those — so working
through a device leaves probe, unit scan and register sweep tabs side by side
instead of each one wiping the last. The distinction is real rather than a
convenience: an analysis tool describes the frames on screen and is invalidated
by dropping the source, whereas a sweep went and got its own answer.

That is only safe because each tab can find its own rows. `ModbusScanResultView`
reads the shared frame store **only while its own sweep is the session on
screen** (`sessionId === currentSessionId`), which is what fills it live and
costs nothing — and it subscribes to `frameVersion` only then, so a finished tab
does not rebuild itself on another session's flushes. Start a second sweep and
the store is cleared and refilled with that one's registers, so the older tab
falls back to `captureId` and asks for `get_capture_latest_frames` — one row per
`(protocol, frame_id)`, reduced in SQLite next to `get_frame_info`, which already
groups the same way. That matters because a sweep writes each register once *per
pass*: a 20-pass sweep of 4096 registers is ~80k rows for a table of 4096, and
reading them all to keep the last of each ships 20× the data for the same answer. Without the fallback the older tab would keep its heading
and silently show the newer sweep's values.

**`capture_id` rides `ModbusScanState`** rather than being read off whichever
session Discovery is joined to. The capture is created in
`ModbusScanSource::start`, which runs *after* the subscriber attaches, so
registration cannot report it — and observing it from the session only works
while someone is still watching, which is exactly not the case for a tab that has
to outlive the sweep. Sending it on every tick means the first progress message
settles it.

A scan result therefore keeps its `sessionId` for life; `isScanning` is what
bounds the progress subscription and what Cancel targets.

The ordering only holds because a teardown names its cause (§ App cleanup on
teardown). Joining the scan session is what empties the poller session, and its
`destroyed` arrives *after* the tab has been opened — so if the app acted on it, a
second, asynchronous `onBeforeWatch` would clear the tab all over again.

MCP is the exception, and deliberately: it is in-process Rust rather than a
WebSocket client, so it reads the same state from the store and waits for a
sweep's summary through `await_scan_result`.

**Connection contention.** A sweep opens its own connection. Routing it through
a running source's connection would avoid that and is not implemented: that
connection belongs to the source's `wslib-modbus` `PollTask`, which is reachable
only as a `PollWriter` for MCP writes (`modbus_tcp::poll::poll_writer`), not for
a sweep's reads.

**The tools run from "No source", and are withheld while any source is
selected.** `SessionShape.hasSource` is the whole condition
(`toolboxGating.ts`), and it is not Modbus-specific: a CAN or serial session
withholds them just as a Modbus one does. Three things make that the right shape
rather than a restriction:

- A sweep **names its own device**. `ModbusConnectionFields` picks a saved
  profile or takes a typed address, and `create_modbus_scan_session` needs
  neither a session nor a catalogue — so there is nothing a session could supply.
- A sweep **takes the view over**: Discovery joins the scan session to show the
  results. Joining is what empties and destroys whichever session was selected
  (see § App cleanup on teardown), so a sweep launched from a live session
  silently kills it.
- Nothing else can be holding the device, because this app is holding nothing.
  `endpoint_in_use_by_poller` still refuses a sweep when *another* app polls the
  same endpoint — that refusal is by name, and it is the only contention check
  that has to survive.

A sweep's own session is exempt (its `source_type` is `"modbus_scan"`, and the
panel's record of a sweep it started covers the join before that lands). Chaining probe → unit scan → register sweep is how an unknown
device gets worked out, and each answer aims the next; making the results tab
withhold the tool that produced it would break the loop it exists to serve.

Two consequences worth knowing. The **Tools button itself is never disabled** —
at "No source" with no frames the Modbus tools are still runnable, so a greyed
button would hide the one thing the toolbox has to offer. And the top bar's poll
switch (`useModbusPollControl` → `pause_source_polling`) is now **only** a
session control: it pauses and resumes the selected Modbus session's poller and
gates nothing. Pausing stops requests but keeps the socket; only stopping the
session frees it.

`create_modbus_scan_session` sweeps the address in the job — it never resolves
one from, or stops, another session. Before creating the scan session it
refuses a competing sweep (`scan_holding`) and, unless `allow_contention` is
set, a competing poller (`endpoint_in_use_by_poller`). Discovery leaves
contention refused; MCP passes `allow_contention: Some(true)`, because an agent
has no way to answer a refusal.

`endpoint_in_use_by_poller` counts a **paused** session as holding the device,
not just a running one — pause stops requests and keeps the socket, so a paused
poller contends exactly as a live one does. `scan_holding` only ever saw other
*sweeps*.

Once a sweep starts, Discovery joins the scan session, which reports
`Protocol::Modbus` too — so from then on the app's "current Modbus device" is the
sweep, not the poller. The frontend latches the last non-sweep Modbus target, and
the poll switch addresses that latch rather than the current session, so it does
not start driving the sweep it is sitting beside. Sweep-vs-poller is decided by
`source_type` (`"modbus_scan"`, generated as `MODBUS_SCAN_SOURCE_TYPE`), carried
onto `Session` by registration and the roster reconcile.

**A broker session tells the truth about having stopped.** The gate reads
`isStreaming`, so the backend has to be honest about when a session stopped
running, and it was not: `IOBrokerSource.state` was set `Running` at start and
never written again, and `StreamEnded` rides the *session* channel. A Modbus
source with no poll groups ends within a millisecond of session creation —
reliably *before* the frontend subscribes to that channel — so the push was
missed and the state went on saying "running" forever.

Two pieces close it, and neither is a new event. `SourceLifecycle`
([`io/lifecycle.rs`](../crates/wiretap-app/src/io/lifecycle.rs)) is a terminal-state slot
stamped by a `Drop` guard the merge task holds for its life — a guard rather than
an explicit store, because `run_merge_task` also returns early when settings fail
to load, and a flag written at one of two exit points is exactly the hole this
closes. Taking a guard also clears the previous ending, so "a new run is
starting" cannot be forgotten separately from "this run has one". `state()` reads
through it. Then `registerSessionSubscriber`'s reported state is adopted by the
multi-source create and join paths, which had been discarding it: registration is
the first moment a subscriber exists, so its answer is the one that cannot be
missed. A push nobody is listening for wants a pull at the point of listening,
not a second broadcast.

Three more sources had the same shape and now use the same primitive: the Modbus
scan source, MQTT and gs_usb each spawn a detached task and left `self.state` on
`Running` forever. `CaptureSource`'s `completed_flag` is deliberately *not*
folded in — `start()` reads it to choose resume-vs-restart, so it is not purely a
terminal-state slot — and neither is `fatal_error`, which carries a message
rather than a state.

It is opt-in: a source adopts it with four mechanical edits (field, `new`,
`guard()` at start, `state_or` in `state()`). `modbus_tcp::reader` and
`virtual_device` have since opted in, and `modbus_rtu::reader` is gone.

**Per-source pause is readable, so nothing has to remember it.** The broker owns
`source_pause_flags` (the merge task still creates each flag, into the shared
map), `IOSource::paused_source_profile_ids()` reports them, and
`ActiveSessionInfo` carries the list. `pause_source_polling` and
`resume_source_polling` broadcast a `SessionLifecycle` event with event type
`"updated"`, because `useSessionRosterSync` re-fetches on a lifecycle push, on
mount and on reconnect — and on nothing else. `useModbusPollControl` reads the
store, so two panels on one session agree and a reload comes back correct; it
used to hold `isPolling` as optimistic React state because there was nothing to
read.

The mirror check, `refuse_if_swept`, runs where a poller connects
(`run_modbus_tcp_client`), so every way of opening or restarting one is refused
while a sweep holds the endpoint. `resume_source_polling` calls it too, since a
paused poller is already connected.

---

## 4. Rust session lifecycle

A session is a `SessionState` in the global `IO_SESSIONS` map in
[crates/wiretap-app/src/io/session.rs](../crates/wiretap-app/src/io/session.rs). It holds the
session's `IOSession` (the `Box<dyn IOSource>` plus its source names and configs) behind a
per-session lock, and beside it the session's synchronous state: the suspension stamp, the
playback position and the startup error. Forgetting a session is removing its entry; only the
profiles live elsewhere, in `sessions::tracking`. Its subscribers are **not** stored on it —
they live in the global `APP_REGISTRY` (see
[The open-app registry](#the-open-app-registry--subscribers--the-cross-window-roster)).

**Two locks.** `IO_SESSIONS` is a plain mutex held only to find a session or touch its
synchronous state, never across an await. Every operation takes the session's own lock
(`lock_session`) for its whole length, driver calls included, so operations on one session
run one at a time while other sessions, the roster and the watchdog carry on. A slow device
open stalls only the session it opens. The watchdog reads only sessions not mid-operation,
and pauses a suspended session off its own loop.

Every session eventually becomes a capture (or is torn down). Pause/Play control the
live view; the three **exit controls** in the session menu each end it differently:

```
  Leave session    one app detaches and reviews a frozen capture snapshot;
                   any other apps on the session keep streaming live
  Stop session     the shared source stops → every connected app reviews the
                   same capture
  Destroy session  the session is torn down → every connected app → No Source
```

### App cleanup on teardown — `onBeforeWatch`

`onBeforeWatch` is the app's "drop whatever is on screen" hook. Despite the
name it fires on **acquiring and releasing** a source — every path that changes
what the app is showing calls it, including `handleDestroy`, `skipReader`
("Continue without a source") and the `leave()`→disconnect branch.

Two rules, both learned from stale frames surviving a teardown:

- **Clear locally; don't wait for the round trip.** `handleDestroy` and
  `skipReader` invoke it directly rather than relying on the `destroyed`
  lifecycle event. That event only arrives while the listener for *that*
  session id is mounted, so anything changing the effective session id
  mid-teardown used to strand the view on a dead session's data. `stopWatch` is
  the deliberate exception — stop switches to capture replay, so the picker and
  selection must survive.
- **Drop callbacks before any `await`.** `useIOSession.leave()` calls
  `clearCallbacks` first, then marks the subscriber inactive in Rust. The
  reverse order leaves a window the width of an IPC round trip during which
  queued WS frames still reach the app and repopulate what it is clearing.

Apps should make their reset a single store write. Discovery's
`resetDiscoveryView` calls `clearAll()` for exactly this reason: clearing
frames and the frame picker separately produces a render in between where rows
exist but the picker already reads 0/0.

**A reset only ever applies to one session.** Registering on a new session makes
Rust tear the old one down (`teardown_session_if_empty(prev, true, Some(subscriber))`,
[io/session.rs](../crates/wiretap-app/src/io/session.rs)) and broadcast `destroyed`.
That event lands a few milliseconds *after* the switch returned and set the new
session id, while the departing session's listener is still live to receive it.
Left alone, the old session's teardown reset the one just joined: a Modbus sweep
used to land the app on "No source" with its results tab gone.

So `destroyed` carries `subscriber_id`, the subscriber whose own call caused the
teardown: a move to another session, a leave or a reinitialise.
`useIOSession` ignores a `destroyed` it caused (`isDestroyedUnderneath`), store
cleanup included, since a reinitialise brings the session straight back. A
teardown nobody on the session asked for (the Session Manager, the watchdog's
grace period) names no subscriber, and only that one can make an app adopt the
orphaned capture. Adopting opens a capture session, which owns no captures, so
its own teardown orphans none and the fallback cannot loop.

### Leave session — per-app detach to a snapshot

`handleLeave` ([useIOSessionManager.ts](../frontend/wiretap-ui/src/hooks/useIOSessionManager.ts)) calls the
Rust `session_leave_to_capture` command; the heavy lifting is in
`detach_subscriber_to_capture_copy` ([io/mod.rs](../crates/wiretap-app/src/io/mod.rs)):

```
App clicks Leave (realtime/recorded; other apps may share the session)
     │
     ▼
session_leave_to_capture(session_id, subscriber_id)      crates/wiretap-app/src/io/mod.rs
     ├─ copy_capture(frame capture) → orphaned snapshot "{capture}_{n}"
     ├─ unregister_subscriber(this subscriber only)
     │     └─ session stays alive if other subscribers remain;
     │        destroyed via the last-subscriber teardown if not
     └─ emit `subscriber-evicted { session_id, subscriber_id, capture_ids }`
                   │
                   ▼
        Only the leaving app's useIOSession receives the event →
        onDestroyed(capture_ids, /*userInitiated*/ false) →
        handleSessionDestroyed switches THIS app to the snapshot replay.
        Any other apps are untouched and keep streaming the live source.
```

The snapshot is a frozen copy — the live session keeps its own capture. Opening the
live capture directly as a replay is deliberately *not* used: `CaptureSource::new`
re-owns (steals) the capture, which would stop the remaining apps persisting frames.
The same `detach_subscriber_to_capture_copy` core backs the Session-Manager's forced
**evict** (it labels the copy `(evicted)` instead of `_{n}`). In capture-replay mode
there's nothing live to leave, so Leave is a plain `session.leave()` disconnect to No
Source. If there are no captured frames, the copy is empty and the app simply returns
to No Source.

### Stop session — stop the shared source for all apps

The **Stop session** control (`stopWatch` → `session_stop_to_capture`) switches the
*whole* session to capture replay in place, so every connected app reviews the same
capture. The realtime-vs-recorded decision and its fallbacks live in Rust: a
**realtime** source stops and switches all listeners to capture (falling back to a
plain `suspend` if no capture exists); a **recorded** source `suspend`s (preserving
position) then switches to capture replay. It emits a scoped `session-lifecycle` so
every subscribed app transitions together (`onSwitchedToCapture`); the frontend just
calls the one command.

A stream that ends by itself with reason `complete` (a Modbus device that went away, a
recording played to its end) goes the same way: the Decoder calls the command with its
playback speed. Every app keeps the session. A device is released but stays the session's
origin, so it can be resumed to live. A second Decoder's call finds the session on its
capture and puts it back at the start of the same one.

### Reopen — a new source under the same id

`open_session` with `sources` on a live session's id (**Reopen Session**, a Modbus
catalogue swap) changes what the session reads, not who is on it. `reopen_session`
([io/session.rs](../crates/wiretap-app/src/io/session.rs)) does it in one hold of the
session's lock, and no `destroyed` is sent:

1. The sources are resolved, admitted and built into a broker first. A refusal here
   leaves the old run streaming.
2. The caller is attached and the new devices are claimed, then the old source is
   stopped: a device that takes one connection must be let go before it is opened again.
3. The old run's captures are orphaned, and its framing follower, UDS requests, held
   reports, playback position and stored error are dropped. The subscribers (MCP agents and
   parked ones too), the attached catalogue, the Dashboard's ad-hoc signals and the WS
   channel stay; the frame offset restarts with the new capture.
4. `replace_session_source` sends `returned_to_live`, on which every app in every window
   clears as it does for a resume, then starts the source and sends the state it reached.

A start that fails leaves the session under its id in its error state, as a first open's
does. Every subscriber is sent that state and its message; the caller also gets
`start_error`. `created` is false.

An app that opened the session keeps the buses it was given, but the roster's
`broker_configs` win over them, so `outputBusToSource` follows a reopen made elsewhere.

### Destroy session (recovery)

The session menu also has a destructive **Destroy session** item for recovering
from a wedged session. It calls `destroy_reader_session(reset: true)`, tearing
down the backend session for *all* subscribers. The deliberate-destroy intent is
carried by Rust in the emitted `session-lifecycle "destroyed"` event (a `reset`
flag on `SessionLifecyclePayload`); the per-app cleanup (`handleSessionDestroyed`)
reads it and resets to **No source** instead of switching to the orphaned capture
(the external-destroy fallback, `reset: false`). Rust owns the intent — there is
no frontend shim.

### The open-app registry — subscribers & the cross-window roster

Subscribers are **not** stored on the `IOSession`. A single global `APP_REGISTRY`
([io/mod.rs](../crates/wiretap-app/src/io/mod.rs)) is the source of truth for every open
session-aware app instance across **all** windows. Each `AppInstance` carries its
`instance_id`, a cosmetic `display_id` (`appName_<rand>`, for the UI), its owning
`window_label`, and a single `session_id: Option<String>` — `None` = the panel is
open but not watching, `Some(sid)` = attached to that session. Because the
attachment is one `Option`, the **one-subscriber-one-session** invariant holds by
construction: attaching to a session simply overwrites the field.

The per-session subscriber list/count the rest of the system reads (e.g.
`ActiveSessionInfo.subscribers`, the wake-lock, the joiner count) is **derived**
from the registry via `subscribers_for_session` / `subscriber_count_for_session`.
The `IOSession` keeps no `subscribers`/`joiner_count` field.

Instance ids are deterministic — `${windowLabel}_${appName}` (one session-aware
app per window). The same id is the registry key, the session subscriber id, and
the value `useIOSession` registers, so an open panel and its session attachment
are the same entry.

**Registration is Dockview-driven, attachment is `useIOSession`-driven:**

- `MainLayout` registers/unregisters an open-app from Dockview's
  `onDidAddPanel`/`onDidRemovePanel` (`register_app` / `unregister_app`). This
  fires for **every** session-aware tab — including ones Dockview hasn't mounted
  yet — so a never-activated panel still shows in the graph.
- When the panel watches a source, `register_subscriber` → `attach_app` sets the
  entry's `session_id`; leaving (`unregister_subscriber` → `detach_app`) clears it
  back to `None` (the panel is still open). These run inside the existing join/leave
  commands — no new frontend calls.

**Teardown** still fires when a session's **last** subscriber leaves: every path
that can empty a session (`unregister_subscriber`, the attach-elsewhere move in
`register_subscriber`, panel unmount via `unregister_app`, and window close via
`prune_window_sessions`) calls the shared `teardown_session_if_empty`, which checks
`subscriber_count_for_session == 0` and runs `tear_down` (stop source, orphan
capture, clear the per-session state, `session-lifecycle "destroyed"`). The attach-elsewhere move
is the backstop for a frontend leave that loses a race when an app switches sources
— because the rule lives in Rust under the locks, no frontend timing can orphan a
session.

**No registry entry outlives its session.** Every teardown path calls
`detach_all_from_session`, which clears `session_id` on every instance pointing at
the session being destroyed (keeping the instances — their panels are still open).
`destroy_session` does this too, and unconditionally, since a stale attachment must
go even when the session had already been removed. This is load-bearing, not
hygiene: the subscriber count is *derived*, so a leftover entry reports a phantom
subscriber, and it becomes the `prev_session_id` that the next `register_subscriber`
evicts and tears down all over again.

**One teardown.** `destroy_session`, the last-subscriber path and
`reinitialize_session_if_safe` all end in `tear_down`: detach the subscribers,
stop the source, remove the session's entry and orphan its captures (a reinitialise keeps the first and last,
since the session comes straight back under the same id), then release the session's profiles and closing
flag, and only then emit `destroyed`. The session stays registered and locked until it is
stopped, so a same-id open waits for the teardown and then creates afresh, and the
creators register their profiles through `claim_session_profile`, which waits the same way,
so a teardown can no longer release a profile its successor has just claimed. The
profiles live in one registry (`sessions::tracking`), which the single-handle
admission check (`profile_tracker::can_use_profile`) and the picker's "(in use)"
both read, so a destroyed session can no longer hold a serial or slcan device.

**`reset` distinguishes a deliberate move from an external death.** It rides the
`destroyed` event: `reset: false` tells apps to fall back to the session's orphaned
capture, `reset: true` tells them to return to "No source". Teardown paths pass it
according to intent — the attach-elsewhere eviction and a reinitialise pass `true`
(the subscriber chose a different session, or the session is about to come straight
back), while a plain leave, a panel unmount and a window close pass `false`. Getting this wrong is what turned one teardown into
a loop: adopting the orphaned capture makes that capture id the app's *next session
id* (`effectiveSessionId = multiSessionId ?? ioProfile`), which re-enters the same
teardown and mints a fresh capture every hop.

**Cross-window roster.** Any registry mutation calls `emit_open_apps_changed`,
which broadcasts exactly like `session-lifecycle`: a Tauri `app.emit("open-apps-changed", …)`
**and** a WS channel-0 `OpenAppsChanged` (0x17). Each window reconciles its
`openAppsStore` from `list_open_apps()` on that broadcast (and on WS reconnect) via
`useOpenAppsSync` — mirroring how `useSessionRosterSync` reconciles sessions. The
Session Manager "Visual" graph sources its app nodes from this store, so it shows
apps from every window (connected nodes where `session_id` is set, unconnected where
it is `null`). When a window closes, `on_window_event`'s `Destroyed` handler calls
`prune_window_sessions(label)` to drop that window's instances and cascade any
last-subscriber teardown.

Windows are surfaced to the user by `formatWindowName`
([src/utils/windowName.ts](../frontend/wiretap-ui/src/utils/windowName.ts)): the primary window
(internally labelled `dashboard`) shows as `main`, and dynamic `main-N` windows
show as `N` (in App Details and the OS title bar).

### Play / Pause

Play and Pause are items in the session menu (opened by clicking the session chip).
- **Realtime running** → Pause calls `session.pause()`.
- **Realtime paused** → Play calls `session.resume()`.
- **Capture paused** → Play starts forward playback.
- **Capture running** → Pause pauses playback.

### RESUME to live

`resume_session_to_live` rebuilds the original `IOBroker` from the
stored `source_configs`, calls `profile_tracker::can_use_profile()` for each,
and then uses `replace_session_source(..., auto_start=true)` to swap in the
live reader.

### Capture labelling during streaming

Rename and Pin are session-menu items available whenever capture metadata exists —
including during realtime streaming. Renaming a capture automatically pins
it (marks it persistent). The Speed item is always present but disabled
(greyed) for realtime sessions where speed control is not supported.

### `replace_session_source` — the shared primitive

All three transitions (stop→capture, capture→live, recorded→capture replay) go
through [`replace_session_source`](../crates/wiretap-app/src/io/session.rs):

1. Stop old device (idempotent — no-op if already stopped).
2. Record old device type.
3. Swap `session.source = new_device`.
4. Update `source_names` / `source_configs` if provided.
5. Clear `suspended_at`.
6. Optionally `start()` the new device.
7. Emit a `session-lifecycle` scoped message containing the new state and
   capabilities so all subscribers pick up the change.

It takes the session already locked, so a caller's checks and the swap are one
operation on that session, and no other session waits on it.

---

## 5. WebSocket transport

Frame delivery and most session events flow over a local WebSocket, not
Tauri events. The server is started during Tauri `setup()` in `boot_desktop` ([boot.rs](../crates/wiretap-app/src/boot.rs))
and binds to `127.0.0.1:0` (ephemeral port). The frontend fetches the port
and auth token via the Tauri command `get_ws_config` and connects once at
startup through [src/services/wsTransport.ts](../frontend/wiretap-ui/src/services/wsTransport.ts).

### Binary protocol

Each message is a 4-byte header + payload ([ws/protocol.rs](../crates/wiretap-app/src/ws/protocol.rs)):

```
┌──────────┬──────────┬──────────┬──────────┬─────────────────┐
│ version+ │ msg_type │ channel  │ reserved │    payload      │
│  flags   │          │ (1 byte) │          │                 │
└──────────┴──────────┴──────────┴──────────┴─────────────────┘
  1 byte     1 byte     1 byte     1 byte       variable
```

Channels 1–254 are allocated per subscribed session (one channel per
`sessionId`). Channel 0 is the global broadcast channel for app-wide events.

### Message types

Per-session (channel 1..254):

| MsgType | Value | Purpose |
|---------|-------|---------|
| `FrameData`         | 0x01 | Binary batch of `FrameEnvelope` records |
| `SessionState`      | 0x02 | IO state change (stopped/starting/running/paused/error) |
| `StreamEnded`       | 0x03 | Stream finished with reason + finalised capture info |
| `SessionError`      | 0x04 | Error string |
| `PlaybackPosition`  | 0x05 | timestamp_us / frame_index / frame_count |
| `DeviceConnected`   | 0x06 | A source inside a multi-source session connected |
| `CaptureChanged`    | 0x07 | Capture created/orphaned; frontend re-fetches |
| `SessionLifecycle`  | 0x08 | The transition Rust made (`SESSION_TRANSITIONS`: suspended, switched_to_capture, resuming, returned_to_live, capabilities_changed), with the state, `SessionMode`, capabilities and the capture id + count it finished with |
| `SessionInfo`       | 0x09 | Speed, subscriber count |
| `Reconfigured`      | 0x0A | Session was reconfigured (time range, event jump) |
| `DecodedSignals`    | 0x14 | JSON batch of decoded signals, pushed alongside `FrameData` when a catalogue is attached (see [§ Decoded-signal stream](#decoded-signal-stream)) |
| `FrameCounts`       | 0x16 | Live total + distinct-(bus,frame_id) unique counts, pushed on the frame cadence (see [§ Frame counts](#frame-counts)) |
| `ByteCounts`        | 0x19 | Live raw-byte total + the session's byte-capture id, pushed on the byte cadence (see [§ Raw serial bytes](#raw-serial-bytes--counted-not-streamed)) |
| `ModbusScanState`   | 0x1A | Discovery sweep progress + device identification, throttled to 2 Hz (see [§ Modbus discovery](#modbus-discovery)) |
| `BusStatus`         | 0x1F | JSON `BusStatusMsg`: every bus in trouble (after bus mapping) and the sends a transmit timeout lost. The whole list each time; a source's buses drop on its `Connected` or end, all of them when the session stops. The roster carries the same list as `bus_statuses` |
| `FrameInventory`    | 0x22 | JSON `FrameInventoryMsg`: the capture's per-identity rollup — whole (`reset`) on subscribe and clear, then only changed rows on the frame cadence (see [§ Frame inventory](#frame-inventory)) |

JSON-payload session messages go out through
[`send_session_json`](../crates/wiretap-app/src/ws/dispatch.rs), which resolves the
channel, serialises only once a subscriber is known to exist, and drops silently
otherwise — the same contract as every other session sender.

Global (channel 0):

| MsgType | Value | Purpose |
|---------|-------|---------|
| `SessionLifecycle`  | 0x08 | Created / destroyed (broadcast to all clients) |
| `TransmitUpdated`   | 0x0B | Transmit queue changes |
| `ReplayState`       | 0x0C | Replay controller state |
| `TestPatternState`  | 0x0D | Test Pattern run state (counters, sweep rows, peer) — payload is the whole `IOTestState` |
| `OpenAppsChanged`   | 0x17 | Open-app roster changed; clients re-fetch `list_open_apps` (see [§ The open-app registry](#the-open-app-registry--subscribers--the-cross-window-roster)) |
| `CatalogListChanged`| 0x18 | Decoder-catalogue list changed (mutation, decoder-dir change, or filesystem watcher); clients re-fetch `list_catalogs` from the warm backend cache (see [§ Catalogue list cache](#catalogue-list-cache)) |
| `CatalogChanged`    | 0x26 | JSON `CatalogChanged` `{ path, error }`: a catalogue file's contents changed, and why they will not load (`null` when they do); each app on that file reloads it (see [§ A saved file reaches every app using it](#a-saved-file-reaches-every-app-using-it)) |
| `SessionLogAppended`| 0x1E | One `SessionLogEntry` (JSON) appended to the session log ring; clients catch up with `get_session_log(after_id)` (see [§ Session log](#session-log)) |

Control frames: `Subscribe` / `Unsubscribe` / `SubscribeAck` / `SubscribeNack`,
plus `Heartbeat` and `Auth`. Request/response RPC uses `Command` (0x20) /
`CommandResponse` (0x21) with a correlation id — the `catalog.*` ops below ride
this.

### Decoded-signal stream

Catalogue decoding is done **once, in Rust**, by the shared
`wslib-wiretap-catalogue` crate — the frontend no longer
re-decodes every frame. Two surfaces, both over this WebSocket:

- **`catalog.*` commands** (request/response via `Command`/`CommandResponse`,
  dispatched in [catalog.rs](../crates/wiretap-app/src/catalog.rs) `dispatch_catalog_command`):
  - `catalog.parse` — TOML → resolved `Catalog` model (CAN/Serial/Modbus;
    shorthands + mirror/copy resolved)
  - `catalog.validate` — TOML → `{ valid, errors[] }` (field-path + message)
  - `catalog.import_dbc` / `catalog.export_dbc` — DBC ↔ catalogue TOML
  - `catalog.attach` `{ session_id, content, path? }` — parse + bind a catalogue to
    a session, **returning the resolved `Catalog`** so the caller builds its UI
    model from that one parse; the optional `path` is recorded as the session's
    authoritative decoder path (see below). `catalog.detach` `{ session_id }` — unbind
  - `catalog.fileError` `{ path }` — why that file will not load; `null` when it does,
    or is gone
- **`DecodedSignals` push** (0x14): while a catalogue is attached, every
  `FrameData` batch — live via `send_new_frames`, capture playback via
  `send_frames`, both through `frame_batch_messages` — is decoded via
  `decode_by_id` (applying `frame_id_mask`) and pushed as a parallel JSON
  message with **one entry per frame** (a tunnel's part-message aside), routed by the catalogue. A playback
  seek or direction change resets the mirror and tunnel state, as
  `reset_frame_offset` does:
  - decoded — `{ frameId, maskedFrameId, bus, t, bytes[], signals[], selectors[], headerFields[], sourceAddress, mirror?, tunnel?, uds?, checksum? }`,
    with no `kind`;
  - `kind: "unmatched"` — no catalogue frame decoded it and it completed no
    tunnel or UDS message. A CAN frame carrying part of a Modbus RTU or UDS
    tunnel's message is sent no entry; a remote request on a tunnel id is unmatched;
  - `kind: "short"` — under the serial catalogue's `min_frame_length`, so not
    decoded at all.

  The two unrouted kinds carry only `{ kind, frameId, bus, t, bytes[], protocol, sourceAddress? }`.
  `kind` is additive: absent means decoded. `checksum` (`{ extracted, calculated, valid }`) is the serial
  catalogue's `[meta.serial.checksum]` over `bytes`, through the same
  `wiretap-checksum::validate_checksum` the `validate_checksum_cmd` IPC uses.
  The **Decoder reads only this stream** — it no longer subscribes to
  `FrameData`, so it holds no id mask, no catalogue membership test and no
  length rule of its own. What stays in TypeScript is the view's own filters:
  a minimum length or a frame id typed into the Filter dialog moves matching
  entries to Filtered in that panel only, since two panels on one session share
  the stream. The
  Decoder batches entries into the store every `UI_UPDATE_INTERVAL_MS`, and a
  signal's timestamp is its entry's `t`, so "last updated" follows the capture
  clock under replay. A session with no catalogue sends no `DecodedSignals`,
  so its Unmatched tab stays empty.
  Each decoded entry carries `bytes` — the raw payload decode ran on — so the
  Decoder can render a hex/ASCII byte row **per mux value** (stored as
  `rawBytesByMux`); a single frame-level payload is last-writer-wins, so a
  multiplexed frame would otherwise show one mux occurrence's payload under every
  group.
  `sessionStore` routes it to an `onDecoded` callback (threaded through
  `useIOSession`/`useIOSessionManager`); an app calls `catalog.attach` when it
  loads a catalogue. Because `send_new_frames` only decodes frames *past* a
  forward-only per-session send offset, `catalog.attach` also re-decodes the frames
  already delivered to the client (`redecode_delivered`) and pushes their signals —
  decoded entries only, since no tab shows unmatched history, read and sent a page at a
  time: a `DecodedBacklog` the subscriber replaces what it holds with, then a
  `DecodedBacklogMore` (0x24) per further page, all before any newer batch —
  otherwise a catalogue bound *after* a capture replay had already streamed its
  frames (e.g. the per-app Leave switching the decoder to a fresh replay session)
  would leave them showing "No signals decoded". Raw `FrameData` keeps flowing for
  Discovery/Analysis/raw-hex/Calculator. **Decoder and Graph** both
  consume the decoded stream — there is no longer a TypeScript decode engine.
  Attachments auto-detach on final unsubscribe.
  The decode forks by register bank: a Modbus coil or discrete frame's block
  is packed bits, so the catalogue's byte and word order do not apply to it
  and neither does a signal's override of them.

### Tunnelled protocols

Some devices carry a whole other protocol inside one CAN id. A Sungrow SBR's
`0x1E0` is a **Modbus RTU byte stream**: payloads concatenate, a message longer
than 8 bytes is split across consecutive frames (a 17-byte response arrives as
8+8+1), and the inverter's request and the BMS's reply share the id. There is no
transport header — no sequence number, no length prefix, no first/consecutive
distinction — so boundaries come from the RTU length rules alone, gated by
CRC-16/Modbus.

A catalogue declares it on the frame:

```toml
[frame.can."0x1E0".tunnel]
protocol = "modbus_rtu"
device_address = 1                    # optional; absent = sync on any address 1..=247
vendor_functions = [0x20, 0x60, 0x65] # optional; codes the RTU length rules do not model
allow_broadcast = true                # optional; lets address 0 start a message
```

Reassembly is `wslib_modbus::ModbusRtuStream`, held in the session's `Decoder`
(`decoder/tunnels.rs`), which `catalog.attach` builds. The decoder owns the
catalogue and everything its frames leave behind, and knows no session; the
session's one entry in `ws/dispatch.rs` (`DECODING`) holds it. Only a Modbus RTU
tunnel gets a stream: an ISO-TP tunnel
(`protocol = "iso_tp"`) never reaches it, and is read as below.

**It is also the serial port's framer.** There used to be a second, weaker RTU
implementation in `io/serial/framer.rs`: it tried every length from 4 upwards and
took the first CRC hit, so a short prefix that coincidentally validated beat the
real message, and it dropped a byte whenever nothing validated, eating the head
of a split message before its tail arrived. `FramingEncoding::ModbusRtu` now
constructs a `ModbusRtuStream` (on a live line, inside the library's `RtuTap`,
which also stamps each message at its last byte), so a message framed off a serial port and one
recovered from a tunnelled CAN id are framed by identical rules. Three entry
points, one set of rules — `push` counts frames (a CAN payload is a slice of the
stream), `push_bytes` does not (a serial line has no frames to count), and
`interpret` takes a boundary somebody else already found.

The last copy of that brute-force scan lived on in the frontend, behind
Discovery's Serial Framing tool, until it too was replaced —
`framing_detect.rs` now scores every mode by running the framer that would
actually read it, off the capture store rather than a 100 KB copy shipped to the
frontend. It also reports what it could *not* frame — the function codes, and
how many address-0 messages — which is what makes the two opt-ins below usable
without knowing the answer first, and *Apply* on that result declares them. The
hint's gap search admits address 0 even when the framer does not: an undeclared
broadcast swallows the messages behind it, so a hint that could not see one
would tell you to declare the codes and leave you with half the line.

**A line is not obliged to be stock Modbus.** `ModbusRtuOptions`
(`io/types.rs`) carries the whole RTU configuration — device address, CRC
policy, vendor function codes, broadcast — and builds the stream from it. Vendor
codes and broadcast are opt-in from two independent places that **union**: the
catalogue's `[…tunnel]` table above says what the *device* carries, and the
picker's framing options say what *this session* wants framed. Both default off,
because guessing at either is how a framer invents messages out of noise.

A serial session publishes its resolved options to `ws/dispatch.rs` via
`set_serial_rtu_options`, kept on the session's entry, cleared in
`detach_catalog` and given to the decoder with each batch. That
is not optional: `interpret` rejects an unmodelled function code outright, so
without the same declaration a vendor message would be framed correctly on the
wire and then dropped before it reached the Modbus tab. The device-address
filter is *not* re-applied there — that one is subtractive and the framer has
already applied it, where the vendor list is additive.

**A serial port reaches the Modbus tab too**, through that third entry point.
The reader has already framed the port, so each frame is one whole message and
there is nothing to reassemble — `Tunnels::feed_rtu` calls `interpret` instead of
`push`, and everything downstream is shared with the tunnel path. What opens it
is the attached catalogue's protocol being `modbus`: a serial catalogue leaves
`Tunnels.serial` as `None`, so some other serial framing that happens to
parse as Modbus is never reported as a message. The stream is still kept per
session and per bus, because a read response carries no register address and
inherits it from the request before it. Two consequences worth knowing: the tab
needs a catalogue attached, like the tunnel path does, and because the verdict
is recomputed from the stored bytes it is the same live or replayed — which is
why the framer's `crc_valid` is not persisted.

`interpret` also gates on `is_plausible` when the CRC disagrees, the same bar
`CrcPolicy::Lenient` sets for a boundary it guessed. Without it any five bytes
opening like an address and a read function code would be reported as a response
carrying no registers.

Four things about it differ from every other decode:

- **It is order-dependent.** `Decoder::feed` feeds every tunnel frame
  in a pass of its own, before any frame is decoded — a skipped frame is a hole
  that desyncs every message after it. `reset_frame_offset` and
  `redecode_delivered` drop the buffers for the same reason `MirrorTracker`
  resets there: a stream fed the same bytes twice, or fed a rewind mid-message,
  desyncs.
- **One buffer per `(bus, frame id)`, not per id.** A multi-bus capture carries
  the same tunnel id on each bus and those are separate serial lines. On a
  two-bus SBR capture, sharing one buffer loses 3 of 499 responses; a buffer per
  bus recovers all 499 with no unconsumed bytes.
- **A message rides the frame that *completed* it**, so its timestamp is when
  the exchange became readable, and `tunnel[].frames` says how many frames it
  spanned. A response carries `latencyUs` back to the last request on the same
  (bus, masked id, device, function) — an exception response's function has the
  high bit set — kept beside the tunnels and cleared with them. An
  unanswered request is superseded by the next, not queued.
- **Rendering is capped** at `MAX_RENDERED_TUNNEL_MESSAGES` (500, mirroring the
  frontend's `MAX_TUNNEL_TRANSACTIONS`). The reassembler still sees every frame;
  only the newest messages are serialised. Without it `redecode_delivered` over
  a long capture builds a message nobody reads — one 1M-frame capture completes
  47,562 exchanges at roughly 1 KB of JSON each.

Interpretation is the decoder's, and `ws/tunnel_signals.rs` renders it. Each message yields:

- **Signals**, so a tunnelled register reaches the signal table, graphs and
  dashboards like any other. A register the catalogue describes decodes through
  the ordinary `decode::decode_frame` path — factor, offset, word order, enums —
  found by `Catalog::modbus_register_frame`, which filters on protocol (`frame()`
  matches on `frame_id` alone, so CAN `0x1E0` and Modbus register 480 are
  otherwise the same lookup) and resolves `register_base`. Uncatalogued registers
  fall back to `Modbus_{Request,Response}_Value_N`, so a tunnel is readable
  before anyone has mapped it.
- **A transaction record** (`tunnel[]` on the entry, `protocol: "modbusRtu"`) — direction, function,
  register, values, CRC verdict, the reassembled bytes — which drives the
  Decoder's **Modbus** tab. `applyDecodedBatch` also keeps the last complete
  message *per direction* on the decoded frame (`tunnelBytes`), because **Show
  raw bytes** would otherwise render the frame-level payload — one ≤8-byte slice
  of the stream, and for a response split across three frames whichever fragment
  arrived last (on `0x1E0` that is the single byte `8A`). The Signals tab shows
  those two messages instead, labelled by direction and uncoloured: the
  signal-to-byte colour map is index-aligned to the CAN payload and means
  nothing over a reassembled message. That tab exists because the catalogue declares a
  Modbus RTU tunnel, not because messages have arrived, so it is there on a quiet bus and
  survives *Clear decoded*.

Request and response share one id, so the synthesised signals carry the
direction in the name (`Modbus_Request_Register`, `Modbus_Response_Function`) —
in a store keyed by name the response would otherwise silently replace the
request. An earlier cut grouped them with a synthetic `muxValue` instead; the
signal table renders a mux group as **"Mux 9 (0x9)"** and swaps the frame-level
byte row for that group's payload, which for a message rebuilt from three frames
is simply the wrong bytes. **A frame that is not multiplexed must not claim to
be** — the MCP `get_decoded_signals` tool reports selectors too.

Registers are catalogued as ordinary `[frame.modbus.*]` entries in the same
file, `disabled = true` so the Modbus poller never drives what the tunnel only
observes.

#### ISO-TP tunnels carrying UDS

```toml
[frame.can."0x7E0".tunnel]
protocol = "iso_tp"
peer = "0x7E8"        # the ECU's answers and its flow control
carries = "uds"
node = "BMS"          # whose [frame.uds.*] frames decode it; absent = node-less frames only

[frame.uds.vin]
node = "BMS"
request = "22 F1 90"
length = 17
```

Each channel the catalogue resolves (`Catalogue::isotp_channels`, `carries =
"uds"` only) is read in `decoder/uds.rs` by
`wiretap_analysis::diagnostics::ConversationReader` — the tap and tracker
`uds_traffic` reads a capture with — one per bus and channel, fed the CAN frames
on its request and peer ids. It lives in the decoder
beside the RTU streams, so it is reset and capped with them. A finished exchange
(or an ECU message no open request was waiting for) rides the frame that
finished it as `uds[]`: the channel and its ids, Stage B's exchange record
(`UdsExchange`: name, safety, refusal, outcome), and `records[]`, what the
request and answer decoded to through `[frame.uds.<key>]`
(`Catalogue::uds_did_read` splits a read of several DIDs; otherwise
`uds_frame`). Those signals are **not** merged into the carrier's `signals`: a
UDS frame's `frame_id` is packed request bytes, so the Decoder keeps its values
by frame key (`getUdsFrames`) and the Dashboard never sees them. The Decoder's
**UDS** tab — latest values per UDS frame, then the exchanges — exists while the
catalogue declares such a tunnel; a frame that only finished a UDS message adds
no decoded row of its own. A timed-out request is reported when the channel's
next frame arrives, and functional request ids are not read yet.

### Mirror validation

`mirror` rides the same 0x14 entry, on mirror frames only —
`{ sourceFrameId, sourceIsExtended, isValid, timeDeltaMs, mismatchedByteIndices[] }`. Absent means
"not a mirror"; `isValid: null` means no comparison has run yet.

Each signal on a mirror entry carries `mirrorMismatch` once a comparison has
run: `true` when the frame has latched Mismatch and the bytes the signal covers
(its `start_bit` / `bit_length`) include a mismatched one, else `false`. It is
absent where the tracker did not compare the signal's bytes — a signal the
mirror declares itself, or a mux case signal whose bytes lie outside the
inherited plain signals' — so an inherited mux case shows no tick or cross for a
check that never ran.

State is a `wslib_wiretap_catalogue::mirror::MirrorTracker` in the session's
`Decoder`, **built at `catalog.attach`,
dropped at `catalog.detach`** — so a verdict, and the inherited byte set behind
it, can never outlive the catalogue that produced it. (It used to live in
`decoderStore` and was never cleared: a latched Mismatch survived catalogue
reload, session restart, replay and clear-frames until the window was reloaded.)
`reset_frame_offset` also calls `MirrorTracker::reset` — same moment, same
meaning: without it the retained samples re-assert a verdict the user just
cleared, and after a replay rewind the timestamps sit outside the fuzz window
so it could never be compared away.

The decoder is an `Arc<Mutex<_>>` in the map, so the per-batch work happens
outside the map's lock and one session's frames never block another's. The
catalogue has an `Arc` beside it, to read without waiting on a batch. The
tracker reads the frame-id mask once at construction, so the streaming path never touches the
catalogue and cannot be paired with the wrong one.

Three rules the comparison depends on:

- **Only inherited bytes are compared.** A signal the mirror declares at the
  same `start_bit:bit_length` as its source *overrides* the inherited one
  (`parse::resolve_mirror_inheritance`) and drops out of the comparison — that
  is how a catalogue says "this byte is legitimately different here", as
  `sbrxxx.toml` does for `0x504`'s sign-inverted current and `0x005`'s
  end-stop flag.
- **Every delivered frame is observed**, before the filter that skips frames
  with nothing decoded. A mirror can only be judged if its source is seen too,
  and the source may carry no signals the view asked for. This replaced a
  frontend force-include (`sourceIdsForValidation`) that pushed unselected
  mirror sources through the decode path just to keep the comparison fed.
- **A mirror with no inherited bytes is not tracked at all.** An inherited mux
  is copied wholesale and its case signals carry no per-signal inheritance flag,
  so a mirror of a mux-only frame (`sbrxxx.toml`'s `0x008`/`0x00a`) inherits an
  empty set. Since an empty mismatch set means "all compared bytes agree", such
  a frame would otherwise show an unconditional green **Match** for a check that
  never ran — `MirrorTracker::new` skips it so the badge shows nothing instead.

A comparison runs only when the two samples are within the source frame's
catalogue interval (else `[meta.can].default_interval`, else 1000 ms) **× 2**;
outside that the previous verdict stands. Three consecutive failing comparisons
latch invalid — one differing sample is usually skew on a moving signal.

The Query app's mirror validation (`query::run`, a capture or a backend) reads
the same inherited byte set from the request's `catalog_path`, so it agrees
with the Decoder's badge; a backend's whole-payload answer is narrowed, then
limited, on this side. Without a catalogue it compares the whole payload.

Decoding lives entirely in the crate, and so does parsing: the frontend's
`catalogParser.ts` no longer parses TOML — `loadCatalog` calls `catalog.parse`
(Rust) and *adapts* the resolved `Catalog` to the legacy `ParsedCatalog` shape
(camelCase → snake_case) for the Decoder/Graph/Query in-memory models. The
serial header byte-positions (`frame_id_*`, `source_address_*`, `header_fields`)
are derived in the crate at parse time (v0.6.0+), so the adapter just renames
them rather than re-deriving from masks. The Catalog Editor keeps its own TOML
parser ([apps/catalog/toml.ts](../frontend/wiretap-ui/src/apps/catalog/toml.ts)) for round-tripping edits.

For a session-bound app, loading a catalogue parses it **once**: the
[`useSessionCatalog`](../frontend/wiretap-ui/src/hooks/useSessionCatalog.ts) hook (used by Decoder and
Graph) mirrors the session's `catalogPath` into local state, then `attachAndResolve`
(`catalogParser.ts`) calls `catalog.attach` and adapts the returned `Catalog` — so
the same parse binds Rust decode *and* builds the UI model (it falls back to a
model-only `loadCatalog` if attach fails).

The session's `catalogPath` is **Rust-authoritative**: `attachAndResolve` passes the
file path to `catalog.attach`, which records it; `list_active_sessions` reports it as
`catalog_path` and `reconcileKnownSessions` adopts it one-way. Apps mirror it into
local state but must **never write it back** — the dashboard loader doing so (in
`applyParsedCatalog`) raced the mirror into a ~50 ms attach/reload loop.
`setSessionCatalogPath` remains an optimistic local echo that the next reconcile
confirms.

**Bind only what the session has settled on.** The attach effect keys off
`sessionId`, but on a source switch `catalogPath` still holds the *previous*
source's catalogue for the render or two before the new session's own is decided
(`sessionCatalogPath` is `undefined` until the session reaches the store and `null`
until auto-select resolves it). Attaching in that window binds a catalogue the
session immediately disowns — and because the attach writes Rust's authoritative
path, which returns through the roster into the mirror, the two values then chase
each other: the visible symptom is a decoder flickering between the old catalogue
and the right one, with the unmatched list filling from the mismatched protocol.
The effect therefore returns unless `sessionCatalogPath === catalogPath`, letting
the mirror bring them into agreement first. Note this is a narrowing, not a cure:
a session's catalogue path is still written from a dozen call sites *and* adopted
from Rust, so two writers can still disagree — the durable fix is a single writer.

Modbus is handled by the Decoder
itself (there is no separate Modbus app): when a Modbus catalogue is involved the
Decoder fetches its poll groups — built in Rust (`catalog.polls`, surfaced on the
resolved catalogue by `catalogParser.ts`; the single source of truth shared with
the MCP/headless open flow) — *before* the watch, via an awaited `onBeforeStart` in
the IO picker that pre-loads the catalogue so the session is created **with** polls in
a single connection (rather than starting pollless and reconnecting, which broke
single-connection devices). Swapping the catalogue mid-stream reopens the same
session id on the new polls; an edit to the same one does not (see
[§ A saved file reaches every app using it](#a-saved-file-reaches-every-app-using-it)).

**One-step decoder from the Data Source picker.** The picker
([IoSourcePickerDialog.tsx](../frontend/wiretap-ui/src/dialogs/IoSourcePickerDialog.tsx)) has a Decoder
footer that attaches a catalogue *as the session is created*: the chosen path rides
through `LoadOptions.catalogPath` and `useIOSessionManager` sets it on the new
session via `setSessionCatalogPath` (the cross-app channel), so a decode-aware app's
`useSessionCatalog` mirror then binds it — no second step. The footer is seeded
from the host app's currently loaded catalogue, but the selected source's
`preferred_catalog` **overrides that seed** rather than filling only an empty slot:
the seed is just the previous source's decoder, so the older rule showed a Modbus
decoder for a CAN source and never offered that source's own. A manual pick or
clear still wins (`decoderUserTouched`). When the chosen catalogue declares serial
framing the picker parses it (`loadCatalog`) and reflects that encoding in the
source's framing dropdown, so the framing is explicit before connecting.

**Auto-select from `preferred_catalog`.** When a session is created *without* a
catalogue, the decode-aware apps (Decoder, Dashboard, Query) auto-select one from
the source profile's `preferred_catalog` — building an absolute path with
`buildCatalogPath(preferred, decoderDir)` and setting it via `setSessionCatalogPath`.
The effect waits for `decoderDir` to resolve from settings before running: an empty
dir yields a bare filename, `open_catalog` reads the path verbatim (no dir
resolution) so the attach fails, and the effect's own "already set" guard would then
stop it ever re-running — leaving the session undecoded until a manual pick. Distinct
from the catalog *list* read (which `list_catalogs` resolves dir-side and so does not
gate on `decoderDir`).

**Live serial reframing.** Serial framing (SLIP/Modbus-RTU/delimiter) is applied
by the backend read loop ([io/serial/reader.rs](../crates/wiretap-app/src/io/serial/reader.rs)),
so a source connected *before* its catalogue starts in `Raw` mode — raw bytes, no
frames, nothing to decode. Selecting a serial catalogue mid-stream calls the
**`io_set_framing`** command ([transmit.rs](../crates/wiretap-app/src/transmit.rs)), which
swaps the running source's framer **in place** via a per-source control channel
(`SourceMessage::ControlReady`, mirroring the transmit path) — same session, no
device reopen, and the attached catalogue keeps decoding (no re-attach). The broker
records a framing override so `combined_capabilities` flips `rx_frames` true (pushed
as a `SessionLifecycle` update), and creates a frame capture on demand (a bytes-only
session has none) so the now-framed messages land, stream and decode. The Decoder
calls it from [`useSessionCatalog`](../frontend/wiretap-ui/src/hooks/useSessionCatalog.ts)'s sibling
serial-config effect when the encoding first appears, falling back to a full
re-watch if the live swap fails.

**Modbus RTU framing is CRC-gated, and `validate_crc: false` is a lenient mode,
not "no framing".** RTU has no delimiter — a message boundary is only knowable
from the per-function-code length rules plus the CRC that confirms them, so the
old "don't validate" path could not frame at all and emitted fixed four-byte
chunks. It now maps to `CrcPolicy::Lenient`: boundaries still come from the
length rules, and where strict framing would give up and drop a byte, lenient
emits the longest *structurally plausible* candidate flagged `crc_valid: false`.
Plausibility is what the wire format guarantees independently of the CRC — a
byte count that matches the quantity it claims, an exception code that exists —
so a real message is never rejected, and line noise cannot fabricate one from
every byte pair that looks like an address and a function code. On a stream whose
CRCs are correct the two policies are identical. The flag is the honest part: on
a noisy line with no declared `device_address`, lenient *will* invent messages.

### Catalogue list cache

The decoder-picker list (what `list_catalogs` returns — the `.toml` files in
`decoder_dir`, distinct from the *attached* catalogue above) is **owned by the
backend**, not re-scanned per call. A `CatalogCache` in managed state
([catalog.rs](../crates/wiretap-app/src/catalog.rs)) is **warmed once during `setup`**
(`start_catalog_cache`, right after settings resolve), so the frontend's first
`list_catalogs` is served from memory — no startup race where the picker shows
empty until settings resolve, and no re-walking the directory (or re-logging
the duplicate-display-name warning) once per consumer.

The cache is kept fresh by `refresh_catalog_cache`, called when a catalogue
mutation command runs (`save`/`duplicate`/`rename`/`delete_catalog`), when
`decoder_dir` changes in `save_settings`, and — on desktop — by a `notify`
filesystem watcher on the decoder dir (once it has been quiet for 250 ms) that catches
`.toml` files added or edited outside the app. iOS has no watcher: it warms once and
refreshes only via the explicit mutation/settings paths.

Each rebuild signals every WS client with a global `CatalogListChanged` (0x18)
on channel 0 ([ws/dispatch.rs](../crates/wiretap-app/src/ws/dispatch.rs)
`send_catalog_list_changed`). The frontend's
[`useCatalogList`](../frontend/wiretap-ui/src/hooks/useCatalogList.ts) hook (Decoder, Dashboard,
Query, Catalog Editor) treats the push as a re-sync trigger and reconciles via
`list_catalogs` — fetching on mount, on each push, and on WS reconnect — exactly
the `useOpenAppsSync` pattern, keeping Rust the single source of truth. (The
modal pickers — `SaveFramesDialog`, `IoSourcePickerDialog` — still read
imperatively on open; they get the warm-cache benefit but not live updates.)

### A saved file reaches every app using it

[catalog_follow.rs](../crates/wiretap-app/src/catalog_follow.rs) remembers each catalogue
file's contents. It reads them again after `save_catalog`, which may write outside the
decoder directory, and for every file `refresh_catalog_cache` lists. Only different
contents count, so the save and the watcher firing for one save, a touch, or a sync-status
refresh tell nobody twice. The first listing of a file is its baseline.

On a change that parses, each session attached to that path gets a new decoder first, with
or without a window on it, then every window gets `CatalogChanged` (0x26). Contents that
do not parse change no session; the message carries the library's reason. A deleted or
renamed file is not a change, and its sessions keep what they had.

In the frontend [`useCatalogReload`](../frontend/wiretap-ui/src/hooks/useCatalogReload.ts)
is the one consumer: `useSessionCatalog` (Decoder, Dashboard) and Query call it with how
they load a file. A reload re-attaches through `catalog.attach`, which sends that app its
own backlog, and a `DecodedBacklog` replaces the Decoder's rows, so a renamed signal does not
linger. It asks `catalog.fileError` on mount and on reconnect, as a push may have been
missed. Nothing on this path refreshes the list or writes a file: that would loop.

**A Modbus session keeps the reads it was opened with.** A poll group built from a
catalogue says so (`from_catalogue`), and the roster's `reads_outdated` compares a running
session's groups with the ones its catalogue's last good contents give. The roster is read
again on `CatalogChanged`. `OldReadsNotice` then offers to
[reopen](#reopen--a-new-source-under-the-same-id) the session under its own id,
on every device in its `originProfileIds`, so an app that only joined drops none;
`useModbusPolling` reconnects by itself only for a swap to another catalogue. A session on
a register range never qualifies.

### Dispatch path

```
IOSource reader task
      │  SourceMessage::Frames
      ▼
IOBroker merge task
      │  sorts by timestamp, batches, writes to capture_store
      ▼
capture_store::append_frames_to_session(session_id, frames)
      │
      │  (reader also calls signal_frames_ready(session_id))
      ▼
signal_throttle.rs — SignalThrottle::should_signal()
      │  SIGNAL_INTERVAL_MS = 500  (2 Hz)
      ▼
ws::dispatch::send_new_frames(session_id)
      ├─ look up WS channel for session_id
      ├─ read new frames from capture_store since last offset
      ├─ encode_frame_batch → binary FrameEnvelope stream → FrameData (0x01)
      ├─ if catalogue attached: decode_frame batch → DecodedSignals (0x14)
      ├─ push live total + unique counts → FrameCounts (0x16)
      ├─ push changed inventory rows → FrameInventory (0x22)
      └─ send_to_channel
                    │
        ┌───────────┼────────────┬─────────────┐
        ▼           ▼            ▼             ▼
   Discovery    Calculator   (FrameData)   Decoder/Graph
   onFrames     raw bytes      raw          DecodedSignals (decoded in Rust)
```

The 2 Hz throttle lives in [io/signal_throttle.rs](../crates/wiretap-app/src/io/signal_throttle.rs).
Readers write frames into the capture as fast as they arrive; `send_new_frames`
pulls from the capture and pushes to the WS channel at most twice per second.
`SignalThrottle::flush()` is called on stream stop so the final batch is
delivered immediately.

#### Raw serial bytes — counted, not streamed

A serial source in `Raw` mode (`emit_raw: true`, no framing encoding) fills a
`Bytes` capture instead of a `Frames` one. Its bytes take a deliberately
different path from the frame batches above:

```
IOBroker merge task
      │  capture_store::append_raw_bytes_to_session(session_id, bytes)
      │  signal_bytes_ready(session_id)   ← same SignalThrottle, key "bytes-ready"
      ▼
ws::dispatch::send_new_bytes(session_id)
      ├─ look up WS channel + the session's Bytes capture
      ├─ read the capture's O(1) total
      └─ encode_byte_counts → ByteCounts (0x19): total u64 + capture id
                    │
                    ▼
   sessionStore stores byteCount + bytesCaptureId on the session
                    │
                    ▼
   ByteView refetches rows from that capture — get_capture_bytes_tail while
   streaming, get_capture_bytes_paginated when stopped
```

`send_new_bytes` also runs on WS subscribe and when `ingest_bytes` appends under
a watching session — a capture that already holds its bytes never signals, so
without the subscribe push a session opened on one reported zero forever.

**Only the count crosses the wire.** One small message twice a second, whatever
the baud rate; the rows are read from the capture on demand. Streaming the bytes
themselves would tie WS traffic to link speed (a `FrameEnvelope` puts a
15-byte header on every chunk) and would keep a second copy of data
the capture already holds durably. This is the same "capture is the display
source" contract the frames table follows — see
[capture-flow.md § The capture is the display source](capture-flow.md#the-capture-is-the-display-source).

Two consequences worth knowing:

- **`get_capture_bytes_tail` must not scan.** It is called on every count push,
  so it is `ORDER BY rowid DESC LIMIT n` with the total taken from the registry.
  Reinstating an `OFFSET total - n` there makes it quadratic over a session.
- **Readers coalesce their own fetches.** A fetch can outlast the 500 ms signal,
  so the byte view skips while one is in flight and runs once more on completion
  rather than queuing on the DB mutex ([ByteView.tsx](../frontend/wiretap-ui/src/apps/discovery/views/serial/ByteView.tsx),
  mirroring `useCaptureFrameView`).
- **The session is the only copy.** Discovery reads `byteCount` and
  `bytesCaptureId` off the session through `useIOSessionManager` and passes them
  down as props. `discoverySerialStore` used to mirror them and its own
  serial-mode reset wiped the mirror after the session had been written — a
  byte capture opened as a source showed "Waiting for serial data…" with the
  count sitting in the session store. Don't reintroduce a copy.

### Frame counts

Frame counts are **Rust-authoritative** — the frontend does not count. Each
capture maintains a running total (`metadata.count`) and an in-memory set of
distinct `(bus, frame_id)` keys ([capture_store.rs](../crates/wiretap-app/src/capture_store.rs)),
so total and unique counts are both O(1). `send_new_frames` pushes them on the
2 Hz frame cadence as `FrameCounts` (0x16); they are also surfaced on
`list_active_sessions` (`capture_frame_count` / `capture_unique_frame_count`).
`sessionStore` writes them onto the `Session` (`frameCount` / `uniqueFrameCount`),
and `useIOSessionManager` exposes them for rendering — replacing the old
frontend counting + `isWatching` latch that could stick at 0 after a restart. The
shared session-picker dot (`SessionButton`'s `ActivityDot`) derives a frames/sec rate
from `frameCount` to pulse a sonar ripple in step with bus activity — the dashboard's
old numeric "N frames" readout was dropped in favour of it.

### Frame inventory

Each capture also keeps its per-identity rollup in memory — max length, length
mismatch, lowest bus, extended — by the same rules as `get_capture_frame_info`
reads back from SQLite ([capture_inventory.rs](../crates/wiretap-app/src/capture_inventory.rs)).
A row is marked unsent when an append changes it, and `send_new_frames` pushes the
unsent rows as `FrameInventory` (0x22); in steady state nothing changes and nothing
is sent. `reset_frame_offset` on subscribe and `restart_frame_offset` on
`clear_capture` send every row with `reset`, so a reader never needs a snapshot of
its own. Only the restart moves an offset a subscriber already holds, back to the
cleared capture's length, and it pushes the cleared `FrameCounts` too. `sessionStore`
holds the result as `Session.frameInventory`, dropped when the session's capture
changes; Discovery's frame picker merges it.

### Subscription lifecycle

1. Frontend sends `Subscribe(sessionId)`.
2. Server's connection manager task allocates a free channel (1..254) and
   records `sessionId → channel` in a shared `CHANNEL_MAP` for non-blocking
   lookup from `dispatch.rs`.
3. Server sends `SubscribeAck{channel}`; frontend wires pending handlers.
   A handler registered before the ack is queued in `pendingHandlers` and
   *migrated* into the channel's map here — and re-staged into a fresh map on
   reconnect. So `onSessionMessage`'s unlisten looks the handler up on removal
   rather than closing over the map it was first put in; capturing that map
   makes the unlisten a silent no-op for any subscriber that registers before
   its session is joined, which is the normal case.
4. [`reset_frame_offset`](../crates/wiretap-app/src/ws/dispatch.rs#L74) is called so
   the client only receives frames that arrive after subscription.
5. On `Unsubscribe` (or disconnect), the channel refcount drops; if it hits
   zero the channel is released, the frame offset cleared, and any attached
   catalogue detached.

`sessionStore` owns the subscription for the built-in session message types and
tears them down wholesale via `wsTransport.unsubscribe`. A feature that owns its
own session-scoped subscription — `useModbusScanSync` is the one so far — relies
on the per-handler unlisten above, so its lifetime must be bounded by something
that actually changes: keying the effect on a session id the store clears when
the work ends, rather than on a value only written at the start.

### Reconnect resync

If the WebSocket drops, the transport reconnects with exponential backoff
([wsTransport.ts](../frontend/wiretap-ui/src/services/wsTransport.ts) `scheduleReconnect`). Channel
numbers are invalid after a reconnect, so the server reassigns them via fresh
`SubscribeAck`s. The transport **re-stages the existing per-session handlers**
(keyed by sessionId) before re-subscribing, so they are re-wired to the new
channels — without this the frontend would go deaf to a session the backend still
has alive and the UI would appear frozen. After re-subscribing, the transport
fires `onReconnect` listeners; [`useSessionRosterSync`](../frontend/wiretap-ui/src/hooks/useSessionRosterSync.ts)
uses this (and the global `SessionLifecycle` broadcast) to reconcile against the
backend roster (`list_active_sessions`). Reconciliation refreshes the
authoritative state (`ioState`, capabilities, subscriber count, capture, attached
catalogue path) of sessions the UI already owns — Rust is the source of truth — as
well as adopting
new backend sessions and dropping vanished adopted ones
([sessionRoster.ts](../frontend/wiretap-ui/src/stores/sessionRoster.ts)).

### What still uses Tauri events

Not everything is on WS. These remain Tauri-emitted:

- `session-lifecycle` broadcast of created/destroyed (also mirrored on WS
  global channel).
- `subscriber-evicted` — when the watchdog kicks a stale subscriber.
- `store:changed` — settings changes.
- `menu-*` — native menu actions.

### Session log

The Session Manager's Log tab reads a process-wide ring in
[io/session_log.rs](../crates/wiretap-app/src/io/session_log.rs) (500 entries).
The emit helpers append to it where each thing happens — created, joined/left
(only when the count moves), state, transition, speed, reconfigured, capture
changed, stream ended, fault errors, device connected, destroyed — as do the
device probe, the MCP transport's connect/disconnect, and a stats sampler on the
Session Manager interval setting. Entries are typed with codes; the view words
them. Every window and the MCP (`get_session_log`) see the same log, and a
reload reads it back. A clear empties the ring for everyone and leaves a
`cleared` entry, which tells each window to drop what it holds.

### post_session cache

When a session ends, its `StreamEndedInfo`, errors, and orphaned-capture IDs
are written to [io/post_session.rs](../crates/wiretap-app/src/io/post_session.rs)
with a 10-second TTL. This exists so a client that unsubscribes in the same
tick a stream ends can still fetch the orphaned-capture IDs via command.

---

## 6. Watch vs Load (ingest)

Recorded sources (WireTAP backend, capture) offer two modes. Realtime sources only
support Watch.

```
                    User picks a source
                            │
            ┌───────────────┴───────────────┐
            ▼                               ▼
      [Connect] Watch                 [Load] Ingest
                                      (recorded only)
            │                               │
            ▼                               ▼
   Frames flow via WS to              Frames counted into capture
   app onFrames callbacks.            (no UI rendering, fast ingest).
   Dialog closes immediately.         Dialog stays open showing progress.
                                      On StreamEnded, auto-switch to
                                      capture replay and close dialog.
```

After a Load the session transitions into capture replay; both paths end with
apps receiving frames through the same `onFrames` callback chain.

---

## 7. Multi-app session sharing

```
┌──────────────┐   watchSource(["gs_usb_1"])
│  Discovery   │──────────────────────┐
└──────────────┘                      │
                                      ▼
                             Session "f_abc123"
                             subscribers: [Discovery]
                                      │
        ┌─────────────────────────────┼─────────────────────────────┐
        ▼                             ▼                             ▼
┌──────────────┐              ┌──────────────┐              ┌──────────────┐
│  Decoder     │              │    Graph     │              │  Transmit    │
│ joinSession  │              │ joinSession  │              │ joinSession  │
│ ("f_abc123") │              │ ("f_abc123") │              │ ("f_abc123") │
└──────────────┘              └──────────────┘              └──────────────┘
                                      │
                             Session "f_abc123"
                             subscribers: [Discovery, Decoder, Graph, Transmit]
                             Frames → all four apps via the same WS channel.
                             Playback position, speed, and state are shared.
                                      │
                         Last subscriber leaves → destroy_session
```

Each app registers a unique `subscriberId`. The Rust side tracks them in
`SessionSubscriber` records and destroys the session when the last one leaves.

---

## 8. Heartbeats, suspension, eviction

Defined in [io/mod.rs:627-633](../crates/wiretap-app/src/io/mod.rs#L627-L633):

```
HEARTBEAT_TIMEOUT_SECS          = 30   // subscriber is stale after 30s silence
HEARTBEAT_CHECK_INTERVAL_SECS   = 5    // watchdog runs every 5s
SUSPENSION_GRACE_PERIOD_SECS    = 300  // session survives 5 min with no subscribers
```

Watchdog loop:

```
every 5s:
  for each session:
    for each subscriber:
      if now - last_heartbeat > 30s: park subscriber (detach, remember the session)
    if session has no subscribers:
      if not yet suspended: pause device, set suspended_at = now
      else if now - suspended_at > 5 min: destroy_session
on a WS heartbeat for the session:
  re-attach its parked subscribers, clear suspended_at, device.resume()
```

The 30-second stale threshold (up from 10s) is tuned for WKWebView timer
throttling during display sleep. Frontend heartbeats ride the WebSocket as
`Heartbeat` (0xFE) control frames, which touch every subscriber on the
connection's channels. The watchdog parks a stale subscriber rather than removing
it, so the first heartbeat of a woken webview re-attaches it and resumes a
suspended session (`touch_subscriber_heartbeats`). The transport sends that
heartbeat as soon as the page turns visible rather than at its next tick. A subscriber that leaves while
parked is forgotten, so a later heartbeat does not bring it back.

The WebSocket *connection* itself times out separately, at
`2 × HEARTBEAT_TIMEOUT_SECS` ([ws/server.rs](../crates/wiretap-app/src/ws/server.rs)) —
deliberately longer than the subscriber timeout, so the socket outlives a
suspended session and a display-sleep wake resumes on the same connection
without re-subscribing.

Each connection has its own writer task and a bounded queue (`QUEUE_CAPACITY`,
512 messages), so a socket that stops reading holds up no other. A connection
whose queue fills is closed, not dropped from: what it had queued goes with it,
the transport reconnects and re-subscribes as above, and the frame views read the
capture by page. A stream to one connection (an
attach's backlog) holds one place in its queue and waits for the socket a chunk at
a time; one that waits 10 s closes the connection the same way.

### Wake lock

The same watchdog tick runs `update_wake_lock`. The machine is kept awake while
**either** a `Running` session has a live subscriber **or** any capture is
actively recording (`capture_store::has_streaming_captures()` — true while a
capture is in `streaming_ids`). The capture clause matters: closing the last
panel drops the subscribers but the source keeps recording, so the lock must
stay held independent of UI subscribers, otherwise the display sleeps mid-capture
(see WebView recovery below). The lock is released when neither holds, or when
both wake settings (`prevent_idle_sleep`, `keep_display_awake`) are off.

### WebView health probe & recovery (macOS)

While a session has been suspended longer than `PROBE_START_DELAY_SECS`, the
watchdog pings the dashboard webview each tick and expects a `webview_health_pong`
invoke back. After `PROBE_MAX_MISSES` (6) consecutive misses it concludes macOS
has jettisoned the WKWebView content process and triggers recovery: it navigates
the window to the **root URL captured at startup** (`DASHBOARD_ROOT_URL`). It must
*not* read the live `window.url()` here — wry's getter unwraps `URL()` (now
`None`) and panics on the Cocoa main thread, uncatchable from the watchdog task
and fatal to the app; `navigate()` to a known URL string is panic-free and is
what relaunches the content process. Keeping the wake lock held during an active
capture (above) prevents the display sleep that triggers the jettison in the
first place.

---

## 9. Transmit

Both `CanFrame` and `RawBytes` go through the unified `IOSource::transmit`
method using a `TransmitPayload` enum. The Transmit app chooses its view from
`InterfaceTraits.protocols` (frame protocols → `CanTransmitView`, byte
protocols → `SerialTransmitView`) and gates the send itself on
`tx_frames` / `tx_bytes`.

**The Transmit queue is process state.** Its rows (session, frame or serial
bytes, interval, enabled, group, origin) live in
[transmit_queue.rs](../crates/wiretap-app/src/transmit_queue.rs), not in a
webview: every window and the MCP read and edit one queue through the
`transmit_queue_*` commands, and each change pushes the whole queue as
`TransmitQueue` (0x0F) on the global channel, so a reload or a second window
reads it back with `transmit_queue_get`. A repeat — one row or a group's
enabled CAN rows in queue order — runs as one task that sends each row in turn,
then waits the interval; a row it sends refuses edits until it stops, and a
permanent failure stops it and leaves the reason on its rows. The timing triad
(fire immediately, then once per interval, stopping on a cancel flag) lives in
`Cadence` ([io/periodic.rs](../crates/wiretap-app/src/io/periodic.rs)):
callers write `while cadence.next().await.is_some() { … }`. Modbus TCP register
polling no longer uses it: each source's groups are scheduled by `wslib-modbus`'s
`PollTask` ([io/modbus_tcp/poll.rs](../crates/wiretap-app/src/io/modbus_tcp/poll.rs)).

---

## 10. Key files

### Frontend

| File | Role |
|------|------|
| [src/components/SessionControls.tsx](../frontend/wiretap-ui/src/components/SessionControls.tsx) | Session chip + click-to-open session menu (details, change source, playback, capture actions, disconnect, destroy) |
| [src/dialogs/IoSourcePickerDialog.tsx](../frontend/wiretap-ui/src/dialogs/IoSourcePickerDialog.tsx) | Unified source selection dialog |
| [src/dialogs/DeviceSettingsDialog.tsx](../frontend/wiretap-ui/src/dialogs/DeviceSettingsDialog.tsx) | Change a device's connection parameters, live or not (see [Reconfiguring a device](#reconfiguring-a-device)) |
| [src/dialogs/io-source-picker/DeviceEditor.tsx](../frontend/wiretap-ui/src/dialogs/io-source-picker/DeviceEditor.tsx) | Create a device from the picker (creation only) |
| [src/components/io/IOConnectionFields.tsx](../frontend/wiretap-ui/src/components/io/IOConnectionFields.tsx) | Per-kind connection fields, shared by every device form |
| [src/components/io/useConnectionProbe.ts](../frontend/wiretap-ui/src/components/io/useConnectionProbe.ts) | Debounced device probing while a form is edited |
| [src/hooks/useAllIOProfiles.ts](../frontend/wiretap-ui/src/hooks/useAllIOProfiles.ts) | Saved profiles + ad-hoc devices — the list that feeds session start |
| [src/stores/adHocProfileStore.ts](../frontend/wiretap-ui/src/stores/adHocProfileStore.ts) | Mirror of the Rust ephemeral registry |
| [src/stores/deviceEditorStore.ts](../frontend/wiretap-ui/src/stores/deviceEditorStore.ts) | Which device the device-settings dialog is open on |
| [src/dialogs/io-source-picker/ActionButtons.tsx](../frontend/wiretap-ui/src/dialogs/io-source-picker/ActionButtons.tsx) | Trait-driven action buttons |
| [src/dialogs/io-source-picker/LoadOptions.tsx](../frontend/wiretap-ui/src/dialogs/io-source-picker/LoadOptions.tsx) | Recorded source options (time bounds, speed) |
| [src/dialogs/io-source-picker/FramingOptions.tsx](../frontend/wiretap-ui/src/dialogs/io-source-picker/FramingOptions.tsx) | Serial framing options |
| [src/hooks/useIOSourcePickerHandlers.ts](../frontend/wiretap-ui/src/hooks/useIOSourcePickerHandlers.ts) | Dialog → session manager bridge |
| [src/hooks/useIOSessionManager.ts](../frontend/wiretap-ui/src/hooks/useIOSessionManager.ts) | `watchSource` / `loadSource` / `joinSession` orchestration |
| [src/hooks/useIOSession.ts](../frontend/wiretap-ui/src/hooks/useIOSession.ts) | Per-subscriber session hook |
| [src/hooks/useCaptureSession.ts](../frontend/wiretap-ui/src/hooks/useCaptureSession.ts) | Capture switching helper |
| [src/stores/sessionStore.ts](../frontend/wiretap-ui/src/stores/sessionStore.ts) | Zustand store, `openSession`, WS routing to callbacks |
| [src/services/wsTransport.ts](../frontend/wiretap-ui/src/services/wsTransport.ts) | WebSocket client, subscribe/unsubscribe, message decode |
| [src/api/io.ts](../frontend/wiretap-ui/src/api/io.ts) | `IOCapabilities`, `InterfaceTraits`, `SessionDataStreams` types, Tauri command wrappers |

### Backend

| File | Role |
|------|------|
| [crates/wiretap-app/src/io/mod.rs](../crates/wiretap-app/src/io/mod.rs) | `IOSource` trait and the emit surface the drivers call |
| [crates/wiretap-app/src/io/session.rs](../crates/wiretap-app/src/io/session.rs) | `IOSession`, `SessionState`, the session locks, lifecycle, `replace_session_source`, `tear_down` |
| [crates/wiretap-app/src/io/webview_health.rs](../crates/wiretap-app/src/io/webview_health.rs) | Heartbeat watchdog and WebView recovery |
| [crates/wiretap-app/src/io/traits.rs](../crates/wiretap-app/src/io/traits.rs) | `InterfaceTraits`, `SessionDataStreams`, validation/merge |
| [crates/wiretap-app/src/io/ephemeral.rs](../crates/wiretap-app/src/io/ephemeral.rs) | Ad-hoc device registry, overlaid onto `io_profiles` (see [Where a device lives](#where-a-device-lives--saved-and-ad-hoc-profiles)) |
| [crates/wiretap-app/src/io/profiles.rs](../crates/wiretap-app/src/io/profiles.rs) | `reconfigure_device` — write a device's settings and reconnect it |
| [crates/wiretap-app/src/io/device_kinds.rs](../crates/wiretap-app/src/io/device_kinds.rs) | Per-kind connection defaults and required fields (see [Connection defaults](#connection-defaults--one-table)) |
| [crates/wiretap-app/src/io/broker/](../crates/wiretap-app/src/io/broker/) | `IOBroker` — source aggregator / merge task |
| [crates/wiretap-app/src/io/can_task.rs](../crates/wiretap-app/src/io/can_task.rs) | The desktop side of a `wslib_can` task (GVRET, slcan, SocketCAN): reads to `FrameMessage`, `serve`, how a lost link ends the source |
| [crates/wiretap-app/src/io/signal_throttle.rs](../crates/wiretap-app/src/io/signal_throttle.rs) | 2 Hz per-signal rate limiter |
| [crates/wiretap-app/src/io/periodic.rs](../crates/wiretap-app/src/io/periodic.rs) | `Cadence` — shared interval/cancel/pause primitive for repeat-transmit |
| [crates/wiretap-app/src/io/post_session.rs](../crates/wiretap-app/src/io/post_session.rs) | 10 s TTL cache for post-session fetches |
| [crates/wiretap-app/src/ws/server.rs](../crates/wiretap-app/src/ws/server.rs) | WS server, channel allocation, auth |
| [crates/wiretap-app/src/ws/protocol.rs](../crates/wiretap-app/src/ws/protocol.rs) | Binary message format, `MsgType`, `encode_frame_batch` |
| [crates/wiretap-app/src/ws/dispatch.rs](../crates/wiretap-app/src/ws/dispatch.rs) | `send_new_frames`, `send_session_state`, `send_stream_ended`, etc. |
| [crates/wiretap-app/src/decoder/](../crates/wiretap-app/src/decoder/) | `Decoder` — a catalogue and its mirror, tunnel and UDS state: raw frames in, values out |
| [crates/wiretap-app/src/capture_store.rs](../crates/wiretap-app/src/capture_store.rs) | Session-scoped capture registry (see [capture-flow.md](capture-flow.md)) |
| [crates/wiretap-app/src/credentials.rs](../crates/wiretap-app/src/credentials.rs) | Keyring namespaces, `resolve_secret`, `split_secrets`, legacy-namespace drain (see [IO-profile secrets](#io-profile-secrets)) |
