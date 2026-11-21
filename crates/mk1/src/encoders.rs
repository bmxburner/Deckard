//! Which byte pair of the `0x02` report each knob turns, and how a turn is counted out of it.
//!
//! Learned on the unit, one knob at a time (`mk1-encoders`): the panel's eleven encoders are
//! `(pair, label)`, with the pair counting two-byte pairs in the report's body (the body starts at
//! the byte after the report id, so pair `n` is body bytes `2n` and `2n + 1`).
//!
//! **The order is interleaved, and not worth guessing at.** Reading the pairs in order gives
//! SCREEN 8, SCREEN 4, SWING, SCREEN 7, SCREEN 3, TEMPO, SCREEN 6, SCREEN 2, VOLUME, SCREEN 5,
//! SCREEN 1 — the knob ribbon carries a column at a time, not a row. Pair 11 answered nothing (the
//! body has sixteen pairs and eleven knobs), which is the check that the map is complete.
//!
//! ## A turn is one digit, not a position
//!
//! The pair is a **multi-digit counter**, and a click lives in a single **four-bit digit** of it:
//! the low nibble of the pair's high byte. Maschine's own driver reads exactly that, and nothing
//! else — `NIHardwareAgent`'s `NI::NHL2::SERVER::ControllerBase::processEncoders` takes
//! `raw[index >> 1]`, keeps the low nibble for an even index and the high nibble for an odd one,
//! subtracts the previous report's digit, wraps the difference into `[-7, +8]` and emits it. There
//! is no position, no end, no direction latch and no reversal handling anywhere in it.
//!
//! That is not a shortcut, it is the whole trick: **the difference of two digits, taken modulo 16,
//! discards every carry.** So the reading stays correct across a nibble boundary, across the
//! counter's 16-bit wrap, and across the knob's own dither — none of which touch the digit's value,
//! and a carry only ever returns it to where it was. A decoder that instead reconstructs a position
//! has to decide what a large jump meant, and that is where every failure in this module's history
//! came from: the "reversal at 121 and 63 609" was a carry crossing a nibble boundary, read by a
//! 16-bit subtraction as the knob turning round.
//!
//! The one rule a caller must keep is [`clicks`]'s partner: the first report of a knob is a
//! **baseline**. It says where the digit already is, so there is nothing to have moved from.

use crate::reports;

/// One encoder: the pair of body bytes it moves, the label beside the knob, and the name the
/// controller scripts answer to for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoder {
    /// Pair index into the `0x02` body.
    pub pair: usize,
    /// The label beside the knob.
    pub label: &'static str,
    /// The `NI.HW` constant the scripts key their handler by, without the namespace.
    pub name: &'static str,
}

const fn e(pair: usize, label: &'static str, name: &'static str) -> Encoder {
    Encoder { pair, label, name }
}

/// Every encoder the panel has, in pair order.
pub const ENCODERS: &[Encoder] = &[
    e(0, "SCREEN 8", "ENCODER_SCREEN_8"),
    e(1, "SCREEN 4", "ENCODER_SCREEN_4"),
    e(2, "SWING", "ENCODER_SWING"),
    e(3, "SCREEN 7", "ENCODER_SCREEN_7"),
    e(4, "SCREEN 3", "ENCODER_SCREEN_3"),
    e(5, "TEMPO", "ENCODER_TEMPO"),
    e(6, "SCREEN 6", "ENCODER_SCREEN_6"),
    e(7, "SCREEN 2", "ENCODER_SCREEN_2"),
    e(8, "VOLUME", "ENCODER_VOLUME"),
    e(9, "SCREEN 5", "ENCODER_SCREEN_5"),
    e(10, "SCREEN 1", "ENCODER_SCREEN_1"),
];

/// The label a pair belongs to, if any.
pub fn label(pair: usize) -> Option<&'static str> {
    ENCODERS.iter().find(|encoder| encoder.pair == pair).map(|encoder| encoder.label)
}

/// The name a knob answers to (`NI.HW.<name>`), by the label beside it.
pub fn name(label: &str) -> Option<&'static str> {
    ENCODERS.iter().find(|encoder| encoder.label == label).map(|encoder| encoder.name)
}

/// A pair's two bytes, as the report carries them.
///
/// `None` when the body is too short for that pair, so a caller never reads past a short report.
pub fn raw(body: &[u8], pair: usize) -> Option<[u8; 2]> {
    Some([*body.get(pair * 2)?, *body.get(pair * 2 + 1)?])
}

/// A pair's position, **little-endian**: `body[2n + 1] << 8 | body[2n]`.
///
/// For a log or a tool that shows the counter whole — the click itself is [`digit`], and the low
/// byte under it is the encoder's dither, which no part of the movement is taken from.
pub fn position(body: &[u8], pair: usize) -> Option<u16> {
    raw(body, pair).map(|[low, high]| u16::from(high) << 8 | u16::from(low))
}

/// The two digits this knob's clicks are counted in: the low nibble of **each** of the pair's two
/// bytes.
///
/// One knob reports itself twice — measured on the unit, turning TEMPO steadily moves both digits
/// together (`+3, +3`), while a hand off the knob leaves them moving in *opposite* directions
/// (`-3, +4`, with the pair's 16-bit value still climbing by ~1021 a report). That agreement is what
/// separates a turn from the knob's own drift, which is why both digits are read and [`clicks`]
/// compares them; a single digit ticks continuously on an idle knob.
pub fn digits(body: &[u8], pair: usize) -> Option<[u8; 2]> {
    Some([*body.get(pair * 2)? & 0x0f, *body.get(pair * 2 + 1)? & 0x0f])
}

/// The clicks between two knob reports: the two digits' differences, folded into `[-7, +8]`, kept
/// only where they agree.
///
/// * both agree in sign — a turn: the larger of the two goes out, the other lags a report behind;
/// * one is unmoved — that one is the turn;
/// * they disagree — the knob's own drift, which moves the digits apart while the hand is still:
///   nothing goes out.
///
/// The fold is why a carry cannot be mistaken for a turn: a click is one unit and the digit wraps
/// every sixteen, so `15 -> 0` is *plus one*, not minus fifteen, and `0 -> 15` is minus one. Eight,
/// the one ambiguous step, is `+8`, which is what `processEncoders` does with it.
pub fn clicks(before: [u8; 2], now: [u8; 2]) -> i16 {
    let fold = |before: u8, now: u8| {
        let mut delta = i32::from(now) - i32::from(before);
        if delta > 7 {
            delta -= 16;
        }
        if delta < -7 {
            delta += 16;
        }
        delta as i16
    };
    let (left, right) = (fold(before[0], now[0]), fold(before[1], now[1]));
    match (left, right) {
        (0, _) => right,
        (_, 0) => left,
        _ if (left > 0) != (right > 0) => 0,
        _ if left.abs() >= right.abs() => left,
        _ => right,
    }
}

/// How much of a parameter one click asks for, in **parameter units**.
///
/// Not a fraction of a revolution. The shared host adds an encoder's increment straight onto the
/// value (`turn_param`: `Prop::Num(n + inc)`), which is what the MK3 and the Jam send — parameter
/// units — so a fraction of a revolution reaching that function is a fraction of a *unit*, and a
/// tempo knob sending `0.0625` moves 0.06 BPM a report. A quarter of a unit per click gives a
/// revolution of the knob about 60 units: audible on TEMPO, fine on a 0..1 parameter.
///
/// The knobs are continuous with no detents, so this is a comfort constant, and it is the MK1's
/// own — nothing here is read by another controller.
pub const UNITS_PER_CLICK: f64 = 0.25;

/// `clicks` (signed) as the parameter increment this controller sends: clicks × units per click.
pub fn units_from_clicks(clicks: i32) -> f64 {
    f64::from(clicks) * UNITS_PER_CLICK
}

/// The knob report's body starts after its id.
pub fn body(packet: &[u8]) -> Option<&[u8]> {
    match reports::classify(packet)? {
        reports::Report::Knobs(body) => Some(body),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A knob report body with `pair`'s high byte set to `high` and its low byte to `low`.
    fn pair_at(pair: usize, low: u8, high: u8) -> Vec<u8> {
        let mut body = vec![0u8; 32];
        body[pair * 2] = low;
        body[pair * 2 + 1] = high;
        body
    }

    #[test]
    fn every_knob_has_its_own_pair_and_its_own_name() {
        assert_eq!(ENCODERS.len(), 11);
        for (index, encoder) in ENCODERS.iter().enumerate() {
            assert_eq!(label(encoder.pair), Some(encoder.label));
            assert_eq!(name(encoder.label), Some(encoder.name));
            assert!(encoder.name.starts_with("ENCODER_"), "{}", encoder.name);
            for other in &ENCODERS[index + 1..] {
                assert_ne!(other.pair, encoder.pair, "{} shares a pair", encoder.label);
                assert_ne!(other.label, encoder.label);
                assert_ne!(other.name, encoder.name);
            }
        }
        assert_eq!(label(11), None, "pair 11 answers nothing");
    }

    #[test]
    fn the_digits_are_the_low_nibbles_of_both_bytes() {
        // A report from the unit: the pair carries the same knob twice, one digit per byte.
        let body = pair_at(6, 0x52, 0xd7);
        assert_eq!(digits(&body, 6), Some([2, 7]));
        assert_eq!(position(&body, 6), Some(0xd752));
        assert_eq!(digits(&[0u8; 13], 6), None, "a short body has no such pair");
    }

    #[test]
    fn a_click_is_one_and_the_carry_is_not_a_turn() {
        assert_eq!(clicks([3, 3], [4, 4]), 1);
        assert_eq!(clicks([15, 15], [0, 0]), 1, "fifteen to zero is one click on, not fifteen back");
        assert_eq!(clicks([0, 0], [15, 15]), -1);
        assert_eq!(clicks([7, 7], [7, 7]), 0, "standing still is standing still");
    }

    #[test]
    fn digits_that_disagree_are_the_knobs_own_drift_and_send_nothing() {
        // Measured at rest on the unit: one digit down three, the other up four, every report.
        assert_eq!(clicks([0, 0], [13, 4]), 0);
        assert_eq!(clicks([4, 4], [1, 8]), 0);
        // One digit unmoved is a turn by the other.
        assert_eq!(clicks([3, 7], [7, 7]), 4);
        assert_eq!(clicks([7, 3], [7, 6]), 3);
    }

    #[test]
    fn a_turn_is_read_back_the_same_distance() {
        for before in 0..16u8 {
            for after in 0..16u8 {
                let forward = clicks([before, before], [after, after]);
                assert!((-7..=8).contains(&forward), "{before} -> {after} is {forward}");
                // Eight is the one step a four-bit difference cannot sign: `processEncoders` makes it
                // +8 either way, so the pair only mirrors when the step is unambiguous.
                if forward.abs() != 8 {
                    let back = clicks([after, after], [before, before]);
                    assert_eq!(i32::from(forward) + i32::from(back), 0, "{before} and {after}");
                }
            }
        }
    }

    #[test]
    fn the_sixteen_bit_wrap_is_one_click() {
        // The counter wrapping 0xFFFF -> 0x0000 moves both digits 0xF -> 0x0: plus one.
        let before = pair_at(8, 0xff, 0xff);
        let after = pair_at(8, 0x00, 0x00);
        assert_eq!(clicks(digits(&before, 8).unwrap(), digits(&after, 8).unwrap()), 1);
    }

    #[test]
    fn a_report_asks_for_its_clicks_in_parameter_units() {
        assert_eq!(units_from_clicks(0), 0.0);
        assert_eq!(units_from_clicks(4), 1.0, "four clicks are one parameter unit");
        assert_eq!(units_from_clicks(-8), -2.0);
    }
}
