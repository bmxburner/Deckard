//! The MK1's two displays: ST7529 panels, 10880 bytes each, on the `0x08` endpoint.
//!
//! Framing measured with the throwaway probe (`docs/mk1-usb.md`): an init of 22 transfers per
//! display, then per frame a `LASET`, a `CASET`, and the pixels in 502-byte chunks — 24
//! transfers for a full frame. Each transfer is
//! `display << 1`, a two-byte big-endian length, then its payload; later chunks set the low bit
//! of that first byte.
//!
//! The panel is 64 rows by 85 **three-pixel groups**, two bytes a group: 64 × 85 × 2 = 10880.
//!
//! Levels are five bits per pixel: [`DARK`] is 0 and [`LIGHT`] is 31, which settle the panel's
//! two extremes and nothing about which way round a page goes on it. Maschine's MK1 sheet
//! decides that and says **positive** — its ink is black, its spacers white, and both are meant
//! to be seen — so a page's paper is what lights up. `~/encdr`'s driver for these same 255-wide
//! panels packs three pixels a group, two bytes: `[p0:5 p1_hi:3] [p1_lo:2 _:1 p2:5]`.

/// The two extremes of a five-bit pixel: [`DARK`] and [`LIGHT`]. Which of them a page's paper
/// takes is the sheet's business, not the panel's.
pub const DARK: u8 = 0;

/// The lit level.
pub const LIGHT: u8 = 31;

/// Display ids as they appear in a transfer's first byte.
pub const LEFT: u8 = 0;
pub const RIGHT: u8 = 1;

/// Rows, and three-pixel groups across.
pub const ROWS: usize = 64;
pub const GROUPS: usize = 85;

/// Bytes of pixel data one display takes.
pub const BYTES: usize = ROWS * GROUPS * 2;

/// The largest payload the display endpoint takes in one transfer.
pub const CHUNK: usize = 502;

/// Rows 0–63 and groups 0–84, as the panel's own command range.
const LAST_ROW: u8 = (ROWS - 1) as u8;
const LAST_GROUP: u8 = (GROUPS - 1) as u8;

/// One display transfer: `display << 1`, a big-endian length, the payload.
pub fn command(display: u8, payload: &[u8]) -> Vec<u8> {
    let mut transfer = Vec::with_capacity(3 + payload.len());
    transfer.push(display << 1);
    transfer.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    transfer.extend_from_slice(payload);
    transfer
}

/// The panel's power-up sequence, in order, with the settle time each step needs.
///
/// Twenty-two steps: extension sets, display and power control, the scan directions, the
/// window, then display on and the final contrast. The settles are not optional — the power
/// control steps need them, and the panel ignores the rest of the sequence without them.
pub const INIT: &[(&[u8], u64)] = &[
    (&[0x30], 0),                    // EXT_IN: extension set 0
    (&[0xCA, 0x04, 0x0F, 0x00], 20), // DISCTRL
    (&[0xBB, 0x00], 0),              // COMSCN
    (&[0xD1], 0),                    // OSC_ON
    (&[0x94], 0),                    // SLEEP_OUT
    (&[0x81, 0x1E, 0x02], 20),       // VOLCTRL: contrast
    (&[0x20, 0x08], 20),             // PWRCTRL: booster
    (&[0x20, 0x0B], 20),             // PWRCTRL: booster, regulator, follower
    (&[0xA6], 0),                    // normal display
    (&[0x31], 0),                    // EXT_OUT: extension set 1
    (&[0x32, 0x00, 0x00, 0x05], 0),  // ANASET
    (&[0x34], 0),                    // SWINT
    (&[0x30], 0),                    // EXT_IN
    (&[0xBC, 0x00, 0x01, 0x02], 0),  // DATSDR
    (&[0x75, 0x00, LAST_ROW], 0),    // LASET: rows 0–63
    (&[0x15, 0x00, LAST_GROUP], 0),  // CASET: groups 0–84
    (&[0x5C], 0),                    // RAMWR
    (&[0x25], 20),                   // NOP
    (&[0xAF], 20),                   // DISPLAY_ON
    (&[0xBC, 0x02, 0x01, 0x01], 0),  // DATSDR: three pixels in two bytes
    (&[0xA6], 0),                    // normal display
    (&[0x81, 0x25, 0x02], 0),        // VOLCTRL: final contrast
];

/// The measured bring-up, both displays: [`INIT`]'s 22 steps each, and the settle after every
/// transfer that asks for one. Both panels need their own sequence — the steps address a display,
/// not the pair — so this is 44 transfers, in the order the glass takes them.
///
/// The caller sleeps each settle: a panel that is not given them ignores the rest of the sequence,
/// which reads as a dead display rather than a fast one.
pub fn bring_up() -> impl Iterator<Item = (Vec<u8>, u64)> {
    [LEFT, RIGHT].into_iter().flat_map(|display| INIT.iter().map(move |(payload, settle)| (command(display, payload), *settle)))
}

/// The transfers that show `pixels` on `display`: the window, then the data in chunks.
pub fn frame(display: u8, pixels: &[u8]) -> Vec<Vec<u8>> {
    let mut transfers = vec![command(display, &[0x75, 0x00, LAST_ROW]), command(display, &[0x15, 0x00, LAST_GROUP])];
    for (index, chunk) in pixels.chunks(CHUNK).enumerate() {
        let mut transfer = Vec::with_capacity(4 + chunk.len());
        // The first chunk carries the RAMWR that starts the write; the rest continue it.
        transfer.push(if index == 0 { display << 1 } else { display << 1 | 1 });
        let length = if index == 0 { chunk.len() as u16 + 1 } else { chunk.len() as u16 };
        transfer.extend_from_slice(&length.to_be_bytes());
        if index == 0 {
            transfer.push(0x5C);
        }
        transfer.extend_from_slice(chunk);
        transfers.push(transfer);
    }
    transfers
}

/// Three five-bit levels into their two bytes: `[p0:5 p1_hi:3] [p1_lo:2 _:1 p2:5]`.
pub fn pack_group(levels: [u8; 3]) -> [u8; 2] {
    let [a, b, c] = levels.map(|level| level & 0x1f);
    [a << 3 | b >> 2, (b & 0x03) << 6 | c]
}

/// A display's worth of five-bit levels, packed into the bytes the panel takes.
pub fn pack(levels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(levels.len().div_ceil(3) * 2);
    for group in levels.chunks(3) {
        // A short last group pads as black, which is what the panel shows for it anyway.
        let mut three = [DARK; 3];
        three[..group.len()].copy_from_slice(group);
        bytes.extend_from_slice(&pack_group(three));
    }
    bytes
}

/// A full panel of one level.
pub fn fill(level: u8) -> Vec<u8> {
    pack(&vec![level; ROWS * GROUPS * 3])
}

/// A one-bit-per-pixel bitmap (row-major, most significant bit first, `width` pixels a row) as
/// the bytes the panel takes: a set bit is a [`LIGHT`] pixel. Which of a page's two extremes
/// that is comes from the sheet — the MK1's is drawn for a light field, so its paper is set.
///
/// This is the shape DECKARD's renderer already produces, so it is the function the app will
/// use: render the page into a 510 × 64 canvas, split it into the two 255-wide halves, and send
/// each through here.
pub fn pack_mono(bits: &[u8], width: usize, height: usize) -> Vec<u8> {
    let stride = width.div_ceil(8);
    let groups = width.div_ceil(3);
    let mut bytes = Vec::with_capacity(groups * 2 * height);
    for row in 0..height {
        for group in 0..groups {
            let mut levels = [DARK; 3];
            for (i, level) in levels.iter_mut().enumerate() {
                let x = group * 3 + i;
                if x < width {
                    let byte = row * stride + x / 8;
                    let mask = 0x80 >> (x % 8);
                    if bits.get(byte).is_some_and(|b| b & mask != 0) {
                        *level = LIGHT;
                    }
                }
            }
            bytes.extend_from_slice(&pack_group(levels));
        }
    }
    bytes
}

/// A page's two panels from one 510 × 64 bitmap, ready for [`frame`]: each 255-wide half
/// packed on its own display. A set bit is a lit pixel, which for a page drawn on a white
/// canvas is its paper.
pub fn halves(bits: &[u8], height: usize) -> [Vec<u8>; 2] {
    const PAGE: usize = 255 * 2;
    const HALF_STRIDE: usize = 255usize.div_ceil(8);
    let stride = PAGE.div_ceil(8);
    let mut out: [Vec<u8>; 2] = Default::default();
    for (half, packed) in out.iter_mut().enumerate() {
        let mut half_bits = vec![0u8; height * HALF_STRIDE];
        for row in 0..height {
            for x in 0..255 {
                let sx = half * 255 + x;
                let lit = bits.get(row * stride + sx / 8).is_some_and(|b| b & (0x80 >> (sx % 8)) != 0);
                if lit {
                    half_bits[row * HALF_STRIDE + x / 8] |= 0x80 >> (x % 8);
                }
            }
        }
        *packed = pack_mono(&half_bits, 255, height);
    }
    out
}
/// Vertical bars: every third three-pixel group lit, the other two black.
///
/// This was the frame that answered the two open questions — the bars came out at the spacing
/// asked for, two groups of white to one group of black, and a `0x00` fill on the other panel
/// came out white, which is the polarity the levels above record.
pub fn pattern() -> Vec<u8> {
    let mut levels = Vec::with_capacity(ROWS * GROUPS * 3);
    for _row in 0..ROWS {
        for group in 0..GROUPS {
            let level = if group % 3 == 0 { LIGHT } else { DARK };
            levels.extend_from_slice(&[level; 3]);
        }
    }
    pack(&levels)
}

/// One-pixel-wide lines: the pattern that shows whether single pixels are addressable at all.
///
/// `phase` picks which pixel of each three-pixel group is lit (0, 1 or 2), so two panels drawn
/// with different phases say whether the packing above is the right way round.
pub fn lines(phase: usize) -> Vec<u8> {
    let mut levels = Vec::with_capacity(ROWS * GROUPS * 3);
    for _row in 0..ROWS {
        for _group in 0..GROUPS {
            for i in 0..3 {
                levels.push(if i == phase % 3 { LIGHT } else { DARK });
            }
        }
    }
    pack(&levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bring-up is both displays or neither: each needs its own sequence, because the steps
    /// address a display rather than the pair. Half of them, and a display with no page, is a panel
    /// that lit up once and then ignores everything.
    #[test]
    fn the_bring_up_is_every_step_on_each_display_in_order() {
        let transfers: Vec<(Vec<u8>, u64)> = bring_up().collect();
        assert_eq!(transfers.len(), 2 * INIT.len(), "22 steps, both displays");
        for (n, (transfer, settle)) in transfers.iter().enumerate() {
            let (display, step) = (n / INIT.len(), n % INIT.len());
            let (payload, wanted) = INIT[step];
            assert_eq!(*settle, wanted, "step {step}'s settle");
            assert_eq!(transfer, &command(display as u8, payload), "display {display}, step {step}");
        }
        assert_eq!(transfers[INIT.len()].0[0], RIGHT << 1, "the second display starts halfway");
    }

    #[test]
    fn a_display_takes_ten_thousand_eighty_bytes() {
        assert_eq!(BYTES, 10_880);
        assert_eq!(fill(0).len(), BYTES);
        assert_eq!(pattern().len(), BYTES);
    }

    #[test]
    fn a_full_frame_is_twenty_four_transfers() {
        let transfers = frame(LEFT, &fill(0xFF));
        assert_eq!(transfers.len(), 24, "LASET, CASET, then 22 chunks of 502");
        assert_eq!(transfers[0], command(LEFT, &[0x75, 0x00, 0x3F]), "rows 0 to 63");
        assert_eq!(transfers[1], command(LEFT, &[0x15, 0x00, 0x54]), "groups 0 to 84");
        assert_eq!(transfers[2][0], LEFT << 1, "the first chunk opens the write");
        assert_eq!(transfers[3][0], LEFT << 1 | 1, "later chunks continue it");
        assert!(transfers[2][3] == 0x5C, "the first chunk carries RAMWR");
    }

    #[test]
    fn every_chunk_stays_inside_the_endpoint() {
        for transfer in frame(RIGHT, &fill(0x00)) {
            assert!(transfer.len() <= 4 + CHUNK, "a transfer of {} bytes", transfer.len());
            let length = u16::from_be_bytes([transfer[1], transfer[2]]) as usize;
            assert_eq!(length + 3, transfer.len(), "the header's length matches the payload");
        }
    }

    #[test]
    fn the_init_is_the_measured_sequence() {
        assert_eq!(INIT.len(), 22, "22 steps, every one acknowledged on the unit");
        assert_eq!(INIT[0].0, &[0x30], "extension set 0 first");
        assert_eq!(INIT[21].0, &[0x81, 0x25, 0x02], "final contrast last");
        assert!(INIT.iter().any(|(payload, settle)| *payload == [0xAF] && *settle > 0), "display on, then settle");
    }

    #[test]
    fn three_levels_pack_into_two_bytes() {
        assert_eq!(pack_group([DARK, DARK, DARK]), [0x00, 0x00], "paper is 0, whatever it is called");
        assert_eq!(pack_group([LIGHT, LIGHT, LIGHT]), [0xFF, 0xDF], "ink is 31 << 3 | 7");
        assert_eq!(pack_group([DARK, LIGHT, LIGHT]), [0x07, 0xDF], "only the group's first pixel is paper");
        assert_eq!(pack_group([LIGHT, DARK, LIGHT]), [0xF8, 0x1F], "only the middle pixel is paper");
        assert_eq!(pack_group([LIGHT, LIGHT, DARK]), [0xFF, 0xC0], "only the last pixel is paper");
    }

    /// The unit's answer: a fill of `0x00` came out white. Levels are inverted, so lit is 0.
    #[test]
    fn lit_is_zero_and_black_is_thirty_one() {
        assert_eq!(fill(DARK), vec![0x00; BYTES], "an all-paper panel is zero bytes");
        assert_eq!(fill(LIGHT), pack(&vec![LIGHT; ROWS * GROUPS * 3]));
        assert_ne!(fill(DARK), fill(LIGHT), "the two fills differ, which is why the bench needed a pattern");
    }

    #[test]
    fn a_bitmap_packs_a_set_bit_as_a_lit_pixel() {
        // 255 wide, one row, and only pixel 0 set: the first group is ink-then-paper twice.
        let mut bits = vec![0u8; 255usize.div_ceil(8)];
        bits[0] = 0b1000_0000;
        assert_eq!(&pack_mono(&bits, 255, 1)[..2], &[0xF8, 0x00], "x = 0 is lit");
        assert_eq!(&pack_mono(&bits, 255, 1)[2..4], &[0x00, 0x00], "x = 3 is paper");
        // Every bit set in the first group: three lit pixels.
        bits[0] = 0b1110_0000;
        assert_eq!(&pack_mono(&bits, 255, 1)[..2], &[0xFF, 0xDF]);
    }

    #[test]
    fn the_page_splits_into_the_two_panels() {
        // One row, 510 wide: the left half's first pixel and the right half's last are lit.
        let stride = (255 * 2usize).div_ceil(8);
        let mut bits = vec![0u8; stride];
        let (first, last) = (0usize, 255 + 254);
        for x in [first, last] {
            bits[x / 8] |= 0x80 >> (x % 8);
        }
        let [left, right] = halves(&bits, 1);
        assert_eq!((left.len(), right.len()), (BYTES / ROWS, BYTES / ROWS), "one row each");
        assert_eq!(&left[..2], &[0xF8, 0x00], "x = 0, the left panel's first pixel, is lit");
        assert_eq!(&left[2..4], &[0x00, 0x00], "its second group is paper");
        assert_eq!(&right[..2], &[0x00, 0x00], "the right panel's first group is paper");
        let tail = (255 - 1) / 3 * 2;
        assert_eq!(&right[tail..tail + 2], &[0x00, 0x1F], "x = 509, its last pixel, is lit");
        assert_eq!(&left[tail..tail + 2], &[0x00, 0x00], "and it is not on the left panel");
    }

    #[test]
    fn a_page_is_packed_a_half_at_a_time() {
        // A full-height page, lit everywhere: each panel is a lit fill, so the halves agree
        // with packing each 255-wide half on its own.
        let page = vec![0xFF; ROWS * (255 * 2usize).div_ceil(8)];
        let [left, right] = halves(&page, ROWS);
        // Lit everywhere in the bitmap is ink everywhere: each panel is a LIGHT fill.
        assert_eq!(left, fill(LIGHT));
        assert_eq!(right, fill(LIGHT));
    }
    #[test]
    fn a_pattern_is_not_a_fill() {
        let bars = pattern();
        assert_ne!(bars, fill(DARK), "a fill of every pixel is a different frame");
        assert_ne!(bars, fill(LIGHT));
        assert_eq!(bars.len(), BYTES);
    }

    #[test]
    fn line_phases_differ() {
        assert_ne!(lines(0), lines(1), "which pixel of the group is lit changes the bytes");
        assert_ne!(lines(1), lines(2));
        assert_eq!(lines(0), lines(3), "the phase wraps at three");
    }
}
