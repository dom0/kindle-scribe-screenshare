//! Wire format between the Kindle side (daemon, fake Kindle) and the PC viewer.
//!
//! Every message is framed as `len: u32` (bytes that follow), `type: u8`, body.
//! All integers are little-endian. Tile pixels are 8-bit grey, row by row,
//! without stride; they travel lz4-compressed when that is smaller than raw.

use std::fmt;
use std::io::{self, Read, Write};

/// 2: adds `Pen` (laser pointer). 3: adds `Ping` (client keepalive).
/// 4: adds `Battery`. 5: adds `Stats` and `WantStats`, numbers `Ping`.
pub const VERSION: u16 = 5;
pub const MAX_MESSAGE_LEN: u32 = 16 * 1024 * 1024;

const TYPE_HELLO: u8 = 0x01;
const TYPE_GEOMETRY: u8 = 0x02;
const TYPE_TILE: u8 = 0x03;
const TYPE_FRAME_END: u8 = 0x04;
const TYPE_PEN: u8 = 0x05;
const TYPE_BATTERY: u8 = 0x06;
const TYPE_STATS: u8 = 0x07;
const TYPE_REQUEST_KEYFRAME: u8 = 0x10;
const TYPE_PING: u8 = 0x11;
const TYPE_WANT_STATS: u8 = 0x12;

const CODEC_RAW: u8 = 0;
const CODEC_LZ4: u8 = 1;

/// Quarter turns clockwise the viewer applies to show the image upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub fn from_u8(v: u8) -> Option<Rotation> {
        match v {
            0 => Some(Rotation::R0),
            1 => Some(Rotation::R90),
            2 => Some(Rotation::R180),
            3 => Some(Rotation::R270),
            _ => None,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Where the pen is relative to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenPhase {
    Far,
    Hover,
    Touching,
}

impl PenPhase {
    pub fn from_u8(v: u8) -> Option<PenPhase> {
        match v {
            0 => Some(PenPhase::Far),
            1 => Some(PenPhase::Hover),
            2 => Some(PenPhase::Touching),
            _ => None,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Charge of the Kindle's battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// 0–100.
    pub percent: u8,
    /// On external power (charging or already full).
    pub charging: bool,
}

/// The daemon's answer to the last `Ping`: its number, and how long the
/// daemon held it before this `Stats` went out. The client subtracts the
/// hold from the time since it sent the ping: that is the round trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PingEcho {
    pub seq: u32,
    pub hold_us: u32,
}

/// What the Kindle measures for the diagnostic HUD; `None`: not available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// All cores together, ‰.
    pub cpu_total_permille: Option<u16>,
    /// The daemon, ‰ of one core (like `top`).
    pub cpu_daemon_permille: Option<u16>,
    pub cpu_temp_decicelsius: Option<i16>,
    pub mem_available_kb: Option<u32>,
    pub wifi_dbm: Option<i8>,
    /// Battery current, negative while discharging.
    pub battery_ma: Option<i32>,
    pub battery_avg_ma: Option<i32>,
    pub battery_mv: Option<u32>,
    /// Charge left.
    pub charge_mah: Option<u32>,
    /// Duration of the last framebuffer copy of a pen window / of the page.
    pub copy_window_us: Option<u32>,
    pub copy_full_us: Option<u32>,
    /// Pen movement → ink found by a scan, average since the last `Stats`.
    pub ink_latency_ms: Option<u16>,
    pub ping_echo: Option<PingEcho>,
}

/// A rectangle of the screen; `pixels` holds `w * h` grey bytes, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Hello { version: u16 },
    Geometry { width: u16, height: u16, rotation: Rotation },
    Tile(Tile),
    FrameEnd { seq: u32 },
    RequestKeyframe,
    /// Pen position in screen pixels (laser pointer while hovering).
    Pen { x: u16, y: u16, phase: PenPhase },
    /// Client → daemon: "still here"; a daemon that hears nothing quits.
    /// Numbered so that the echo in `Stats` measures the round trip.
    Ping { seq: u32 },
    /// Client → daemon: send `Stats` (about once a second) or stop.
    WantStats(bool),
    /// Daemon → client, only while asked for.
    Stats(Stats),
    /// Battery charge, sent after `Hello` and whenever it changes.
    Battery(Battery),
}

#[derive(Debug)]
pub enum ProtocolError {
    /// The stream ended cleanly, between two messages.
    Eof,
    Io(io::Error),
    TooLarge(u32),
    UnknownType(u8),
    Malformed(&'static str),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::Eof => write!(f, "end of stream"),
            ProtocolError::Io(e) => write!(f, "i/o error: {e}"),
            ProtocolError::TooLarge(len) => write!(f, "message too large: {len} bytes"),
            ProtocolError::UnknownType(t) => write!(f, "unknown message type 0x{t:02x}"),
            ProtocolError::Malformed(what) => write!(f, "malformed message: {what}"),
        }
    }
}

impl std::error::Error for ProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ProtocolError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ProtocolError {
    fn from(e: io::Error) -> Self {
        ProtocolError::Io(e)
    }
}

/// Writes one framed message. Does not flush.
pub fn write_message<W: Write>(w: &mut W, msg: &Message) -> io::Result<()> {
    let mut body = Vec::new();
    let kind = match msg {
        Message::Hello { version } => {
            body.extend(version.to_le_bytes());
            TYPE_HELLO
        }
        Message::Geometry { width, height, rotation } => {
            body.extend(width.to_le_bytes());
            body.extend(height.to_le_bytes());
            body.push(rotation.as_u8());
            TYPE_GEOMETRY
        }
        Message::Tile(tile) => {
            if tile.pixels.len() != tile.w as usize * tile.h as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "tile pixel count does not match w * h",
                ));
            }
            for v in [tile.x, tile.y, tile.w, tile.h] {
                body.extend(v.to_le_bytes());
            }
            let compressed = lz4_flex::compress_prepend_size(&tile.pixels);
            if compressed.len() < tile.pixels.len() {
                body.push(CODEC_LZ4);
                body.extend(compressed);
            } else {
                body.push(CODEC_RAW);
                body.extend(&tile.pixels);
            }
            TYPE_TILE
        }
        Message::FrameEnd { seq } => {
            body.extend(seq.to_le_bytes());
            TYPE_FRAME_END
        }
        Message::RequestKeyframe => TYPE_REQUEST_KEYFRAME,
        Message::Ping { seq } => {
            body.extend(seq.to_le_bytes());
            TYPE_PING
        }
        Message::WantStats(on) => {
            body.push(u8::from(*on));
            TYPE_WANT_STATS
        }
        Message::Stats(stats) => {
            write_stats(&mut body, stats);
            TYPE_STATS
        }
        Message::Pen { x, y, phase } => {
            body.extend(x.to_le_bytes());
            body.extend(y.to_le_bytes());
            body.push(phase.as_u8());
            TYPE_PEN
        }
        Message::Battery(Battery { percent, charging }) => {
            if *percent > 100 {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "battery percent above 100"));
            }
            body.push(*percent);
            body.push(u8::from(*charging));
            TYPE_BATTERY
        }
    };
    let len = u32::try_from(body.len() + 1)
        .ok()
        .filter(|&len| len <= MAX_MESSAGE_LEN)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "message too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(&[kind])?;
    w.write_all(&body)
}

/// Reads one framed message.
pub fn read_message<R: Read>(r: &mut R) -> Result<Message, ProtocolError> {
    let mut len_bytes = [0u8; 4];
    let first = loop {
        match r.read(&mut len_bytes) {
            Ok(n) => break n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    };
    if first == 0 {
        return Err(ProtocolError::Eof);
    }
    r.read_exact(&mut len_bytes[first..])?;
    let len = u32::from_le_bytes(len_bytes);
    if len > MAX_MESSAGE_LEN {
        return Err(ProtocolError::TooLarge(len));
    }
    if len == 0 {
        return Err(ProtocolError::Malformed("empty frame"));
    }
    let mut frame = vec![0u8; len as usize];
    r.read_exact(&mut frame)?;
    let (kind, body) = (frame[0], &frame[1..]);
    let mut body = Body(body);
    let msg = match kind {
        TYPE_HELLO => Message::Hello { version: body.u16()? },
        TYPE_GEOMETRY => Message::Geometry {
            width: body.u16()?,
            height: body.u16()?,
            rotation: Rotation::from_u8(body.u8()?)
                .ok_or(ProtocolError::Malformed("rotation out of range"))?,
        },
        TYPE_TILE => {
            let (x, y, w, h) = (body.u16()?, body.u16()?, body.u16()?, body.u16()?);
            let size = w as usize * h as usize;
            let pixels = match body.u8()? {
                CODEC_RAW => body.0.to_vec(),
                CODEC_LZ4 => {
                    // Check the declared size before lz4 allocates it.
                    let declared = Body(body.0).u32()? as usize;
                    if declared != size {
                        return Err(ProtocolError::Malformed("lz4 size does not match w * h"));
                    }
                    lz4_flex::decompress_size_prepended(body.0)
                        .map_err(|_| ProtocolError::Malformed("bad lz4 data"))?
                }
                _ => return Err(ProtocolError::Malformed("unknown codec")),
            };
            if pixels.len() != size {
                return Err(ProtocolError::Malformed("tile pixel count does not match w * h"));
            }
            return Ok(Message::Tile(Tile { x, y, w, h, pixels }));
        }
        TYPE_FRAME_END => Message::FrameEnd { seq: body.u32()? },
        TYPE_REQUEST_KEYFRAME => Message::RequestKeyframe,
        TYPE_PING => Message::Ping { seq: body.u32()? },
        TYPE_WANT_STATS => Message::WantStats(body.flag()?),
        TYPE_STATS => Message::Stats(read_stats(&mut body)?),
        TYPE_PEN => Message::Pen {
            x: body.u16()?,
            y: body.u16()?,
            phase: PenPhase::from_u8(body.u8()?).ok_or(ProtocolError::Malformed("pen phase out of range"))?,
        },
        TYPE_BATTERY => {
            let percent = body.u8()?;
            if percent > 100 {
                return Err(ProtocolError::Malformed("battery percent above 100"));
            }
            let charging = match body.u8()? {
                0 => false,
                1 => true,
                _ => return Err(ProtocolError::Malformed("battery charging flag not 0 or 1")),
            };
            Message::Battery(Battery { percent, charging })
        }
        other => return Err(ProtocolError::UnknownType(other)),
    };
    if !body.0.is_empty() {
        return Err(ProtocolError::Malformed("trailing bytes"));
    }
    Ok(msg)
}

/// Each field: presence byte (0/1), then the value if present.
fn write_stats(body: &mut Vec<u8>, s: &Stats) {
    fn opt<const N: usize>(body: &mut Vec<u8>, value: Option<[u8; N]>) {
        match value {
            Some(bytes) => {
                body.push(1);
                body.extend(bytes);
            }
            None => body.push(0),
        }
    }
    opt(body, s.cpu_total_permille.map(u16::to_le_bytes));
    opt(body, s.cpu_daemon_permille.map(u16::to_le_bytes));
    opt(body, s.cpu_temp_decicelsius.map(i16::to_le_bytes));
    opt(body, s.mem_available_kb.map(u32::to_le_bytes));
    opt(body, s.wifi_dbm.map(i8::to_le_bytes));
    opt(body, s.battery_ma.map(i32::to_le_bytes));
    opt(body, s.battery_avg_ma.map(i32::to_le_bytes));
    opt(body, s.battery_mv.map(u32::to_le_bytes));
    opt(body, s.charge_mah.map(u32::to_le_bytes));
    opt(body, s.copy_window_us.map(u32::to_le_bytes));
    opt(body, s.copy_full_us.map(u32::to_le_bytes));
    opt(body, s.ink_latency_ms.map(u16::to_le_bytes));
    let echo = s.ping_echo.map(|e| {
        let mut bytes = [0u8; 8];
        bytes[..4].copy_from_slice(&e.seq.to_le_bytes());
        bytes[4..].copy_from_slice(&e.hold_us.to_le_bytes());
        bytes
    });
    opt(body, echo);
}

fn read_stats(body: &mut Body<'_>) -> Result<Stats, ProtocolError> {
    Ok(Stats {
        cpu_total_permille: body.opt(Body::u16)?,
        cpu_daemon_permille: body.opt(Body::u16)?,
        cpu_temp_decicelsius: body.opt(|b| Ok(i16::from_le_bytes(b.take()?)))?,
        mem_available_kb: body.opt(Body::u32)?,
        wifi_dbm: body.opt(|b| Ok(i8::from_le_bytes(b.take()?)))?,
        battery_ma: body.opt(|b| Ok(i32::from_le_bytes(b.take()?)))?,
        battery_avg_ma: body.opt(|b| Ok(i32::from_le_bytes(b.take()?)))?,
        battery_mv: body.opt(Body::u32)?,
        charge_mah: body.opt(Body::u32)?,
        copy_window_us: body.opt(Body::u32)?,
        copy_full_us: body.opt(Body::u32)?,
        ink_latency_ms: body.opt(Body::u16)?,
        ping_echo: body.opt(|b| Ok(PingEcho { seq: b.u32()?, hold_us: b.u32()? }))?,
    })
}

/// Cursor over a message body that reports short bodies as `Malformed`.
struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(ProtocolError::Malformed("body too short"))?;
        self.0 = rest;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    fn flag(&mut self) -> Result<bool, ProtocolError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ProtocolError::Malformed("flag not 0 or 1")),
        }
    }

    /// A presence flag, then the value read by `read` if present.
    fn opt<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, ProtocolError>) -> Result<Option<T>, ProtocolError> {
        if self.flag()? { read(self).map(Some) } else { Ok(None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode(msg: &Message) -> Vec<u8> {
        let mut buf = Vec::new();
        write_message(&mut buf, msg).unwrap();
        buf
    }

    fn decode(bytes: &[u8]) -> Result<Message, ProtocolError> {
        read_message(&mut Cursor::new(bytes))
    }

    fn tile(w: u16, h: u16, pixels: Vec<u8>) -> Message {
        Message::Tile(Tile { x: 64, y: 128, w, h, pixels })
    }

    fn noise(len: usize) -> Vec<u8> {
        let mut x: u32 = 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    #[test]
    fn roundtrip_all_messages() {
        let msgs = [
            Message::Hello { version: 1 },
            Message::Geometry { width: 1860, height: 2480, rotation: Rotation::R270 },
            tile(4, 2, vec![0, 1, 2, 3, 4, 5, 6, 7]),
            Message::FrameEnd { seq: 42 },
            Message::RequestKeyframe,
            Message::Pen { x: 500, y: 600, phase: PenPhase::Hover },
            Message::Pen { x: 0, y: 0, phase: PenPhase::Far },
            Message::Pen { x: 2479, y: 1859, phase: PenPhase::Touching },
            Message::Ping { seq: 7 },
            Message::WantStats(true),
            Message::WantStats(false),
            Message::Stats(Stats::default()),
            Message::Stats(kindle_stats()),
            Message::Battery(Battery { percent: 80, charging: false }),
            Message::Battery(Battery { percent: 100, charging: true }),
        ];
        for msg in msgs {
            assert_eq!(decode(&encode(&msg)).unwrap(), msg);
        }
    }

    #[test]
    fn white_tile_uses_lz4_and_is_small() {
        let bytes = encode(&tile(64, 64, vec![255; 64 * 64]));
        assert!(bytes.len() < 100, "encoded {} bytes", bytes.len());
        assert_eq!(bytes[13], 1);
    }

    #[test]
    fn noise_tile_falls_back_to_raw() {
        let msg = tile(64, 64, noise(64 * 64));
        let bytes = encode(&msg);
        assert_eq!(bytes[13], 0);
        assert_eq!(decode(&bytes).unwrap(), msg);
    }

    #[test]
    fn clean_eof_at_boundary() {
        assert!(matches!(decode(&[]), Err(ProtocolError::Eof)));
    }

    #[test]
    fn truncated_message_is_io_error() {
        let bytes = encode(&tile(4, 2, vec![0, 1, 2, 3, 4, 5, 6, 7]));
        match decode(&bytes[..bytes.len() - 10]) {
            Err(ProtocolError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof),
            other => panic!("expected Io(UnexpectedEof), got {other:?}"),
        }
    }

    #[test]
    fn oversized_length_rejected() {
        assert!(matches!(decode(&[0xFF, 0xFF, 0xFF, 0x7F]), Err(ProtocolError::TooLarge(_))));
    }

    #[test]
    fn unknown_type_rejected() {
        assert!(matches!(decode(&[1, 0, 0, 0, 0x7E]), Err(ProtocolError::UnknownType(0x7E))));
    }

    #[test]
    fn tile_size_mismatch_rejected() {
        // len = type + x,y,w,h + codec + 15 data bytes (a 4x4 tile needs 16)
        let mut bytes = vec![25, 0, 0, 0, 0x03, 0, 0, 0, 0, 4, 0, 4, 0, 0];
        bytes.extend([7u8; 15]);
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn lz4_size_prefix_mismatch_rejected() {
        // A corrupt lz4 size prefix must not make the reader allocate it.
        let mut bytes = encode(&tile(64, 64, vec![255; 64 * 64]));
        assert_eq!(bytes[13], 1);
        bytes[14..18].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn bad_pen_phase_rejected() {
        let bytes = [6, 0, 0, 0, 0x05, 0xF4, 0x01, 0x58, 0x02, 9];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    /// Every field set, with the values read on the Kindle (22/11/2026).
    fn kindle_stats() -> Stats {
        Stats {
            cpu_total_permille: Some(120),
            cpu_daemon_permille: Some(42),
            cpu_temp_decicelsius: Some(244),
            mem_available_kb: Some(493568),
            wifi_dbm: Some(-66),
            battery_ma: Some(-161),
            battery_avg_ma: Some(-144),
            battery_mv: Some(4110),
            charge_mah: Some(2388),
            copy_window_us: Some(3000),
            copy_full_us: Some(45000),
            ink_latency_ms: Some(45),
            ping_echo: Some(PingEcho { seq: 9, hold_us: 1500 }),
        }
    }

    #[test]
    fn stats_bad_presence_byte_rejected() {
        let bytes = [2, 0, 0, 0, 0x07, 2];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn want_stats_bad_flag_rejected() {
        let bytes = [2, 0, 0, 0, 0x12, 2];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn battery_percent_above_100_rejected() {
        let bytes = [3, 0, 0, 0, 0x06, 101, 0];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn battery_bad_charging_flag_rejected() {
        let bytes = [3, 0, 0, 0, 0x06, 50, 2];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }

    #[test]
    fn bad_rotation_rejected() {
        let bytes = [6, 0, 0, 0, 0x02, 0x44, 0x07, 0xB0, 0x09, 7];
        assert!(matches!(decode(&bytes), Err(ProtocolError::Malformed(_))));
    }
}
