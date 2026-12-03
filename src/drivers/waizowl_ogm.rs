//! WAIZOWL OGM mice on the Nordic-based receiver (VID 1915, PID 0728: OGM PRO V2 and its colour
//! variants). The Owlnest web driver lists more 1915 ids of the OGM / Cloud family with the same
//! frames; only 0728 was checked on hardware here, so only it is asked.
//!
//! Protocol read from the public Owlnest web configurator (owlnest.waizowl.com) and checked on an
//! OGM PRO V2 on its receiver. Vendor collection FF0A:0001, no report ID,
//! 64-byte payload: the command, zero padding to 63 bytes and a checksum byte at index 63,
//! `(0xA1 - sum(bytes 0..63)) mod 256`. A frame without the checksum is answered with
//! `1F 00 81 01 ...` and ignored.
//!
//!   host  41 00 81 01 00 ...  CK   battery      reply  41 00 8C 01 00 00 LL 00 00 ...
//!   host  01 00 81 01 00 ...  CK   link status  reply  01 00 8C 01 ... (bytes 11..14 = device id)
//!         LL = level in percent (byte 6). Nothing else is written.
//!
//! The receiver answers from its cache, so a sleeping mouse still gives its last level; the card
//! dims it after `grace_sec`. The charging state is not known for this mouse, so it is not shown.
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use crate::hid::{HidColl, HidDev};
use crate::util::Deadline;

const VID: u16 = 0x1915;
const PID: u16 = 0x0728;
const BATTERY: [u8; 4] = [0x41, 0x00, 0x81, 0x01];

/// The 64-byte payload for `cmd`, preceded by the report ID 0 that Windows needs.
pub fn request(cmd: &[u8]) -> [u8; 65] {
    let mut r = [0u8; 65];
    r[1..1 + cmd.len()].copy_from_slice(cmd);
    let sum: u32 = r[1..64].iter().map(|&b| u32::from(b)).sum();
    r[64] = (0xA1u32.wrapping_sub(sum) & 0xFF) as u8;
    r
}

/// Battery level of one input report (report ID already stripped): a reply to the battery request.
pub fn decode(r: &[u8]) -> Option<i32> {
    if r.len() < 7 || r[..2] != [0x41, 0x00] || r[2] != 0x8C {
        return None;
    }
    let level = i32::from(r[6]);
    (1..=100).contains(&level).then_some(level)
}

fn read(c: &HidColl) -> Option<i32> {
    let d = HidDev::open(c)?;
    d.flush();
    for _ in 0..2 {
        if !d.write_timeout(&request(&BATTERY), 150) {
            continue;
        }
        let end = Deadline::in_ms(500);
        while !end.passed() {
            if let Some(level) = d.read(end.left_ms().min(100)).and_then(|r| decode(&r)) {
                return Some(level);
            }
        }
    }
    None
}

pub fn poll(ctx: &mut PollContext) {
    if ctx.is_claimed(VID, PID) {
        return;
    }
    let colls = ctx.find(VID, PID, |c| c.page() == 0xFF0A && c.usage() == 1);
    let Some(c) = colls.first() else { return };
    let base = DeviceStatus {
        key: format!("waizowl_ogm:{VID:04x}:{PID:04x}"),
        name: "WAIZOWL OGM mouse".into(),
        kind: DeviceKind::Mouse,
        via: "2.4 GHz receiver".into(),
        hw: Some((VID, PID)),
        grace_sec: 1800,
        ..Default::default()
    };
    let s = match read(c) {
        Some(level) => DeviceStatus { percent: level, ..base },
        None => DeviceStatus { connected: false, ..base },
    };
    ctx.add(s, VID, PID);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_checksummed() {
        let r = request(&BATTERY);
        assert_eq!(r[0], 0);
        assert_eq!(r[1..5], BATTERY);
        let sum: u32 = r[1..64].iter().map(|&b| u32::from(b)).sum();
        assert_eq!((sum + u32::from(r[64])) % 256, 0xA1);
        // Measured on the mouse: 41 00 81 01 -> checksum 0xDE.
        assert_eq!(r[64], 0xDE);
    }

    #[test]
    fn decodes_the_measured_reply() {
        let reply = [0x41, 0x00, 0x8C, 0x01, 0x00, 0x00, 0x64, 0x00, 0x00, 0x04, 0x06];
        assert_eq!(decode(&reply), Some(100));
        assert_eq!(decode(&[0x1F, 0x00, 0x81, 0x01, 0, 0, 0]), None);
        assert_eq!(decode(&[0x41, 0x00, 0x8C, 0x01, 0, 0, 0x00]), None);
    }
}
