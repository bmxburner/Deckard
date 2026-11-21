//! What the MK1 sends back on `0x81`: reports led by an id.
//!
//! Bulk transfers, 512-byte packets, each led by a report id (measured — `docs/mk1-usb.md`).
//! Only two ids were seen on the unit, and only some of their bytes were pinned down, so this
//! module names what is known and leaves the rest to the caller rather than guessing a control
//! map.
//!
//! **The pads are not here.** `0x84` is an endpoint, not a report id: its transfers are the pad
//! state itself, which [`crate::pads`] decodes.
//!
//! The controller speaks only after `AUTO_MSG` (`0b 01 0a 05`) is answered with `0b`, so
//! [`Report::Other`] is not an error: unknown ids arrive too.

/// Buttons: 8 bytes, idle `04 00 00 00 00 00 40 40`.
pub const BUTTONS: u8 = 0x04;

/// An encoder, 33 bytes.
pub const KNOBS: u8 = 0x02;

/// A packet, by the report id that leads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report<'a> {
    Buttons(&'a [u8]),
    Knobs(&'a [u8]),
    Other(&'a [u8]),
}

/// The report a packet holds. `None` for an empty packet.
pub fn classify(packet: &[u8]) -> Option<Report<'_>> {
    let (id, body) = packet.split_first()?;
    Some(match *id {
        BUTTONS => Report::Buttons(body),
        KNOBS => Report::Knobs(body),
        _ => Report::Other(body),
    })
}

/// What an idle button report holds: six payload bytes at zero, then two at `0x40`.
///
/// Those two `0x40`s are **not** noise, which is what an earlier reading assumed when it zeroed
/// the first of them: `NOTE REPEAT` is `0x41` and `PLAY` is `0x42` in that byte, so clearing it
/// deleted both controls. The bit is a floor — a bit to be measured against, not thrown away.
pub const AT_REST: [u8; 7] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40];

/// A button report's seven payload bytes (the doc's bytes 2 to 8), exactly as they came.
pub fn buttons(packet: &[u8]) -> Option<[u8; 7]> {
    buttons_raw(packet)
}

/// The controls a state holds down, as `(payload byte, bit)` — every bit above [`AT_REST`].
pub fn pressed(state: &[u8; 7]) -> Vec<(usize, usize)> {
    (0..7)
        .flat_map(|byte| {
            let down = state[byte] & !AT_REST[byte];
            (0..8).filter(move |bit| down & (1 << bit) != 0).map(move |bit| (byte, bit))
        })
        .collect()
}

/// The button report's seven payload bytes, with nothing cleared.
///
/// Kept separate so a learning tool can say plainly which reading it used: nothing here is
/// filtered, because a filter is a claim about the hardware and a wrong one hides a control.
pub fn buttons_raw(packet: &[u8]) -> Option<[u8; 7]> {
    let Report::Buttons(body) = classify(packet)? else { return None };
    if body.len() < 7 {
        return None;
    }
    let mut state = [0u8; 7];
    state.copy_from_slice(&body[..7]);
    Some(state)
}

/// The payload byte `PLAY` sets to `0x42` (`NOTE REPEAT` sets `0x41`), as an index into
/// [`buttons`]' seven bytes.
pub const BYTE_PLAY: usize = 5;

/// The report byte `GROUP A` sets to `0x80`, as an index into [`buttons`]' seven bytes.
pub const BYTE_GROUP: usize = 2;

/// The bytes that changed between two button states, as `(index, now)`.
///
/// The caller maps them: the MK1's own button table lives in its controller scripts, not here.
pub fn changes(before: &[u8; 7], now: &[u8; 7]) -> Vec<(usize, u8)> {
    now.iter().enumerate().filter(|(i, b)| **b != before[*i]).map(|(i, b)| (i, *b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The idle report, and `PLAY` down, both taken from the unit.
    const IDLE: [u8; 8] = [0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40];
    /// `PLAY` is `0x42` in payload byte 5 — the byte an earlier reading zeroed as unstable.
    const PLAY: [u8; 8] = [0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x42, 0x40];

    #[test]
    fn a_packet_is_named_by_its_report_id() {
        assert!(matches!(classify(&IDLE), Some(Report::Buttons(_))));
        assert!(matches!(classify(&[0x02]), Some(Report::Knobs(_))), "an encoder");
        assert!(matches!(classify(&[0x0b, 0x01]), Some(Report::Other(_))), "the AUTO_MSG ack, and other ids");
        assert!(classify(&[]).is_none(), "an empty packet holds no report");
    }

    /// The `0x40`s at the end of an idle report are a floor, not noise: `NOTE REPEAT` and `PLAY`
    /// sit on top of them, so a parser that clears the byte deletes both controls.
    #[test]
    fn the_floor_is_read_not_cleared() {
        let idle = buttons(&IDLE).expect("an idle button report");
        assert_eq!(idle, AT_REST, "an idle report *is* the floor");
        assert!(pressed(&idle).is_empty(), "nothing is down at rest");

        let mut repeat = IDLE;
        repeat[6] = 0x41;
        assert_eq!(pressed(&buttons(&repeat).unwrap()), vec![(5, 0)], "NOTE REPEAT is bit 0");
    }

    #[test]
    fn play_moves_its_own_byte_and_nothing_else() {
        let idle = buttons(&IDLE).expect("idle");
        let play = buttons(&PLAY).expect("PLAY");
        assert_eq!(changes(&idle, &play), vec![(BYTE_PLAY, 0x42)], "PLAY is payload byte 5");
        assert_eq!(play[BYTE_PLAY], 0x42);
        assert_eq!(pressed(&play), vec![(BYTE_PLAY, 1)], "bit 1, over the 0x40 floor");
        assert!(changes(&play, &idle).iter().all(|(i, _)| *i == BYTE_PLAY), "release is the same byte");
    }

    #[test]
    fn a_group_press_is_byte_four() {
        let mut group = IDLE;
        group[3] = 0x80; // byte 4, numbered from 1
        let state = buttons(&group).expect("GROUP A");
        assert_eq!(changes(&buttons(&IDLE).unwrap(), &state), vec![(BYTE_GROUP, 0x80)]);
    }

    #[test]
    fn a_short_button_report_is_refused() {
        assert_eq!(buttons(&[0x04, 0x00, 0x00]), None, "seven payload bytes, no fewer");
        assert_eq!(buttons(&PLAY[..5]), None);
        assert_eq!(buttons(&[0x02, 0, 0, 0]), None, "not a button report at all");
    }
}
