//! The pads, as they arrive on `0x84`.
//!
//! **This endpoint has no report id.** `0x84` is the endpoint, and what comes back is the pad
//! state itself: 64 bytes, sixteen entries, twice over. Each entry is two bytes, little-endian,
//! with the pad's position in the top nibble and its pressure in the low twelve bits.
//!
//! Measured on the unit: untouched, the stream cycles every position at pressure 0
//! (`00 00 00 10 00 20 … 00 f0`, twice), and a hard hit on pad 13 arrives as position 0 at
//! `0x0c1c` — 3100 — decaying across transfers, which is what the earlier probe saw as
//! "index 0 at ~3100–3200".
//!
//! The positions are a **scan order, not pad numbers**, and the scan runs from the *top* row:
//! all sixteen pads pressed in turn (`mk1-pads`, one run) named
//! [`PAD_OF_POSITION`] — pad 13 is position 0, pad 1 is position 12.
//!
//! A press shows up in the transfer's **second copy**, at the entry whose index is its position;
//! in that run every one of the sixteen read `entry = position + 16`. Which copy carries a live
//! pressure is not worth relying on, so [`state`] folds both.

/// One entry of a transfer: where the pad sits in the scan, and how hard it is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pad {
    /// The entry's position in the scan, 0–15.
    pub position: u8,
    /// Its pressure, 0–4095.
    pub pressure: u16,
}

/// The pad a scan position is, numbered as Maschine numbers them: 1 is the bottom row's left,
/// 4 its right, 5 the row above it, and 16 the top right.
///
/// Measured on the unit, one press a time: `position = (4 - row) * 4 + column`, rows counted up
/// from the bottom, so the scan starts at the top left and walks down.
pub const PAD_OF_POSITION: [u8; 16] = [13, 14, 15, 16, 9, 10, 11, 12, 5, 6, 7, 8, 1, 2, 3, 4];

/// Bytes per entry.
pub const ENTRY: usize = 2;

/// The pressure at which a pad counts as pressed, out of [`PRESSURE`].
///
/// **The last unmeasured number in the MK1's input path.** The bench saw a hard hit at 3100 and the
/// lightest touches not at all, and the resting scan reports zeros, so this only has to sit above
/// silence and below a real tap. It belongs here rather than in a driver because both the learning
/// tools and the live loop must agree on what "pressed" means.
pub const TOUCH: u16 = 40;

// The threshold sits above silence and below the lightest hit the bench has recorded: a tap that
// does not register is worse than one that registers a little early.
const _: () = assert!(TOUCH > 0 && TOUCH < 3100);

/// The light inside each pad, by pad number (`LED_PAD_1` for pad 1), as the scripts name them.
pub const LEDS: [&str; 16] = [
    "LED_PAD_1",
    "LED_PAD_2",
    "LED_PAD_3",
    "LED_PAD_4",
    "LED_PAD_5",
    "LED_PAD_6",
    "LED_PAD_7",
    "LED_PAD_8",
    "LED_PAD_9",
    "LED_PAD_10",
    "LED_PAD_11",
    "LED_PAD_12",
    "LED_PAD_13",
    "LED_PAD_14",
    "LED_PAD_15",
    "LED_PAD_16",
];

/// The light in a pad, by the pad's number as the panel prints it (1–16).
pub fn led_name(pad: u8) -> Option<&'static str> {
    LEDS.get(usize::from(pad).checked_sub(1)?).copied()
}

/// The top of an entry's pressure field: the low twelve bits, so 0..4095.
pub const PRESSURE: u16 = 0x0fff;

/// How many entries a transfer holds (its 64 bytes are sixteen entries twice).
pub const ENTRIES: usize = 32;

/// Decode a transfer into its entries, in order.
///
/// A 63-byte transfer (or any odd length) is truncated to whole entries rather than refused:
/// the driver only ever compares pressures, so a short read should not lose every pad in it.
pub fn scan(transfer: &[u8]) -> Vec<Pad> {
    transfer
        .chunks_exact(ENTRY)
        .map(|pair| {
            let value = u16::from_le_bytes([pair[0], pair[1]]);
            Pad { position: (value >> 12) as u8, pressure: value & 0x0fff }
        })
        .collect()
}

/// The pressure at each scan position, folding the transfer's two copies so a press is read the
/// same way whichever of them carries it.
pub fn state(transfer: &[u8]) -> [u16; 16] {
    let mut out = [0u16; 16];
    for pad in scan(transfer) {
        let slot = &mut out[usize::from(pad.position) & 0x0f];
        *slot = (*slot).max(pad.pressure);
    }
    out
}

/// The pads that are down, as `(pad, pressure)` in pad order, for a driver that wants the panel's
/// numbering rather than the scan's.
pub fn pressed(transfer: &[u8]) -> Vec<(u8, u16)> {
    PAD_OF_POSITION.iter().zip(state(transfer)).filter(|(_, pressure)| *pressure > 0).map(|(pad, pressure)| (*pad, pressure)).collect()
}

/// The highest pressure in a transfer, and where it is (the pad a hit put first).
pub fn hardest(transfer: &[u8]) -> Option<Pad> {
    scan(transfer).into_iter().max_by_key(|pad| pad.pressure)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit, untouched: sixteen positions at pressure 0, twice.
    const IDLE: [u8; 64] = [
        0x00, 0x00, 0x00, 0x10, 0x00, 0x20, 0x00, 0x30, 0x00, 0x40, 0x00, 0x50, 0x00, 0x60, 0x00, 0x70, 0x00, 0x80, 0x00, 0x90, 0x00, 0xa0,
        0x00, 0xb0, 0x00, 0xc0, 0x00, 0xd0, 0x00, 0xe0, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x10, 0x00, 0x20, 0x00, 0x30, 0x00, 0x40, 0x00, 0x50,
        0x00, 0x60, 0x00, 0x70, 0x00, 0x80, 0x00, 0x90, 0x00, 0xa0, 0x00, 0xb0, 0x00, 0xc0, 0x00, 0xd0, 0x00, 0xe0, 0x00, 0xf0,
    ];

    #[test]
    fn an_untouched_transfer_is_a_scan_at_rest() {
        let pads = scan(&IDLE);
        assert_eq!(pads.len(), ENTRIES, "64 bytes, two bytes an entry");
        assert!(pads.iter().all(|pad| pad.pressure == 0), "nothing is pressed");
        let positions: Vec<u8> = pads.iter().map(|pad| pad.position).collect();
        let cycle = (0..16).collect::<Vec<u8>>();
        assert_eq!(positions, [cycle.clone(), cycle].concat(), "the same scan twice");
        assert_eq!(hardest(&IDLE).map(|pad| pad.pressure), Some(0));
    }

    /// The reading that pins the packing down: a hard hit on pad 13, which the earlier probe
    /// recorded as "index 0 at ~3100–3200".
    #[test]
    fn a_hard_hit_is_twelve_bits_of_pressure_under_the_position() {
        let mut pressed = IDLE;
        pressed[0] = 0x1c; // 0x0c1c: position 0, pressure 3100
        pressed[1] = 0x0c;
        let pads = scan(&pressed);
        assert_eq!(pads[0], Pad { position: 0, pressure: 3100 });
        assert_eq!(hardest(&pressed), Some(Pad { position: 0, pressure: 3100 }));
        assert!(pads[2..].iter().all(|pad| pad.pressure == 0), "one pad, one entry");
    }

    /// The sixteen presses, in pad order, exactly as `mk1-pads` read them off the unit.
    const POSITION_OF_PAD: [u8; 16] = [12, 13, 14, 15, 8, 9, 10, 11, 4, 5, 6, 7, 0, 1, 2, 3];

    #[test]
    fn the_scan_starts_at_the_top_row() {
        for (index, position) in POSITION_OF_PAD.iter().enumerate() {
            let pad = index as u8 + 1;
            assert_eq!(PAD_OF_POSITION[usize::from(*position)], pad, "pad {pad} at position {position}");
        }
        let mut seen = PAD_OF_POSITION;
        seen.sort_unstable();
        assert_eq!(seen, std::array::from_fn(|i| i as u8 + 1), "every pad once, none twice");
        assert_eq!(POSITION_OF_PAD[0], 12, "pad 1 is position 12, not 0: the scan starts at the top");
    }

    #[test]
    fn a_press_names_its_pad_whichever_copy_carries_it() {
        // Pad 13 is position 0: the measured hit, at 0x0c1c.
        for entry in [0usize, 16] {
            let mut pressed = IDLE;
            pressed[entry * ENTRY] = 0x1c;
            pressed[entry * ENTRY + 1] = 0x0c;
            assert_eq!(pressed_hardness(&pressed), Some((13, 3100)), "in copy {}", entry / 16);
            assert_eq!(state(&pressed)[0], 3100, "position 0 holds it");
        }
        assert!(pressed_hardness(&IDLE).is_none(), "nothing down, nothing reported");
    }

    fn pressed_hardness(transfer: &[u8]) -> Option<(u8, u16)> {
        pressed(transfer).into_iter().max_by_key(|(_, pressure)| *pressure)
    }

    #[test]
    fn a_pads_light_is_named_by_the_panel_number() {
        assert_eq!(led_name(1), Some("LED_PAD_1"), "pad 1 is the bottom left, and LED_PAD_1");
        assert_eq!(led_name(16), Some("LED_PAD_16"));
        assert_eq!(led_name(0), None, "pads count from 1");
        assert_eq!(led_name(17), None);
    }

    #[test]
    fn an_odd_length_still_yields_whole_entries() {
        assert_eq!(scan(&IDLE[..63]).len(), 31, "a byte short, one entry short");
        assert!(scan(&[0x00]).is_empty(), "half an entry is no entry");
        assert_eq!(hardest(&[]), None);
    }
}
