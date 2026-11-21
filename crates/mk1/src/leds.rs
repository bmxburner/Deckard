//! The MK1's lights: two banks of 31 brightness bytes, and the byte inside bank B that is the
//! screens' backlight rather than an LED.
//!
//! Measured (`docs/mk1-usb.md`): a bank is written as `0c <bank>` followed by 31 levels —
//! `0c 00` for bank A, `0c 1e` for bank B — and both acknowledge on `0x81`. The LEDs are
//! single colour, so a level is all a light has: **no colour channel exists in this
//! protocol**, and the group tints Maschine's software shows cannot be reproduced here.
//!
//! **Bank B's byte 27 is the LCD backlight.** "All LEDs off" written as 62 zeros blinds both
//! screens, so that byte is kept out of reach here and restored with every frame.
//!
//! ## Which byte is which light
//!
//! Learned on the panel (`mk1-leds`: light one byte, press the control that lit), because NI keeps
//! this table in its driver rather than its scripts — the Controller Editor's `.ncs` is a MIDI map,
//! not a light layout, so there is no file to read it from.
//!
//! **The panel has 57 lights in 60 light bytes**: 16 pads, then 25 of bank A's last bytes for the
//! transport and the column beside the pads, and 26 of bank B's for the rest. Three bytes light
//! nothing (bank A's 30th, bank B's 28th and 29th) and are left out rather than guessed at.
//!
//! **The byte order is the layout, not the button report's order.** Bank A's pads run *backwards*
//! through the scan — byte 0 is pad 4, byte 15 is pad 13, so `byte = 15 − position` — and the mode
//! column beside them goes up the panel (MUTE lowest) where the button report's byte 0 goes down.
//! Bank B is the whole top row, the master and the screen keys, again bottom-up and right-to-left.
//! So a driver must never derive one order from the other: the two tables disagree by design.
//!
//! The map is [`SLOTS`], and a test holds it against the controls and pads the panel prints, so a
//! light cannot go missing without failing the build.

/// Bytes per bank.
pub const LEDS: usize = 31;

/// Bank B's backlight byte, inside the bank's 31 — not an LED.
pub const BACKLIGHT: usize = 27;

/// The backlight's value at boot, as the unit reports it.
pub const BACKLIGHT_DEFAULT: u8 = 92;

/// A level that is visibly dim on the panel.
pub const DIM: u8 = 0x30;

/// The brightest level written so far (the top of the curve is unmeasured).
pub const ON: u8 = 0xff;

/// Off.
pub const OFF: u8 = 0x00;

/// Which of the two banks a light is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    A,
    B,
}

impl Bank {
    /// The bank's id in a write: `0c 00` for A, `0c 1e` for B. It is not an offset — `0x1e`
    /// is 30, one short of the 31 levels that follow it.
    pub fn id(self) -> u8 {
        match self {
            Bank::A => 0x00,
            Bank::B => 0x1e,
        }
    }

    /// How many of the 31 bytes are LEDs: bank B gives one up to the backlight.
    pub fn leds(self) -> usize {
        match self {
            Bank::A => LEDS,
            Bank::B => LEDS - 1,
        }
    }
}

/// The MK1's lights as DECKARD holds them, the backlight owned separately from the LEDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leds {
    a: [u8; LEDS],
    b: [u8; LEDS],
    backlight: u8,
}

impl Default for Leds {
    fn default() -> Self {
        Leds::new()
    }
}

impl Leds {
    /// Every LED off, the screens lit as the unit boots them.
    pub fn new() -> Self {
        Leds { a: [OFF; LEDS], b: [OFF; LEDS], backlight: BACKLIGHT_DEFAULT }
    }

    /// Set one LED's level. `false` for an index past the bank, and for bank B's byte 27,
    /// which is the screens' backlight and not a light.
    ///
    /// Only 27 is the backlight: 28 and 29 are ordinary light bytes after it, and the first version
    /// of this guard refused **everything** from 27 up, which made those two lights unreachable —
    /// a driver that cannot set a byte never finds out it exists.
    pub fn set(&mut self, bank: Bank, index: usize, level: u8) -> bool {
        if index >= bank.leds() || (bank == Bank::B && index == BACKLIGHT) {
            return false;
        }
        match bank {
            Bank::A => self.a[index] = level,
            Bank::B => self.b[index] = level,
        }
        true
    }

    /// One LED's level (`None` where there is no LED: see [`Leds::set`]).
    pub fn get(&self, bank: Bank, index: usize) -> Option<u8> {
        if index >= bank.leds() || (bank == Bank::B && index == BACKLIGHT) {
            return None;
        }
        Some(match bank {
            Bank::A => self.a[index],
            Bank::B => self.b[index],
        })
    }

    /// Turn every light off, leaving the screens lit: the backlight is not an LED, and
    /// writing it as zero blinds both displays.
    pub fn all_off(&mut self) {
        self.a = [OFF; LEDS];
        self.b = [OFF; LEDS];
    }

    pub fn backlight(&self) -> u8 {
        self.backlight
    }

    /// Set the screens' brightness. The unit boots at 92; the driver owns this byte, so
    /// every frame carries it rather than the bank's own contents.
    pub fn set_backlight(&mut self, level: u8) {
        self.backlight = level;
    }

    /// Set a light by the scripts' name for it (`LED_PLAY`), where [`SLOTS`] knows where it is.
    /// `false` for a name with no measured slot: the light stays as it was.
    pub fn set_named(&mut self, name: &str, level: u8) -> bool {
        match slot(name) {
            Some((bank, index)) => self.set(bank, index, level),
            None => false,
        }
    }

    /// One light's level by name (`None` where the name has no measured slot).
    pub fn get_named(&self, name: &str) -> Option<u8> {
        let (bank, index) = slot(name)?;
        self.get(bank, index)
    }

    /// The two writes that show this state: `0c 00` and bank A, `0c 1e` and bank B, with the
    /// backlight placed in bank B's 27th byte.
    pub fn frames(&self) -> [[u8; LEDS + 2]; 2] {
        let mut a = [OFF; LEDS + 2];
        let mut b = [OFF; LEDS + 2];
        a[0] = 0x0c;
        a[1] = Bank::A.id();
        a[2..].copy_from_slice(&self.a);
        b[0] = 0x0c;
        b[1] = Bank::B.id();
        b[2..].copy_from_slice(&self.b);
        b[2 + BACKLIGHT] = self.backlight;
        [a, b]
    }
}

/// One light on the panel: the bank byte the firmware lights, and the name the scripts know it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub bank: Bank,
    /// Index within the bank (bank B has no LED at [`BACKLIGHT`]).
    pub index: usize,
    /// The `NI.HW` constant, without the namespace.
    pub name: &'static str,
}

/// Every light on the panel, learned byte by byte (`mk1-leds`): the pads, then bank A's transport
/// and pad column, then bank B's top row and screen keys.
///
/// Three of the 60 light bytes light nothing — bank A's 30th, bank B's 28th and 29th — and are
/// absent here on purpose: a byte that lit no control is not a control.
pub const SLOTS: &[Slot] = &[
    Slot { bank: Bank::A, index: 0, name: "LED_PAD_4" },
    Slot { bank: Bank::A, index: 1, name: "LED_PAD_3" },
    Slot { bank: Bank::A, index: 2, name: "LED_PAD_2" },
    Slot { bank: Bank::A, index: 3, name: "LED_PAD_1" },
    Slot { bank: Bank::A, index: 4, name: "LED_PAD_8" },
    Slot { bank: Bank::A, index: 5, name: "LED_PAD_7" },
    Slot { bank: Bank::A, index: 6, name: "LED_PAD_6" },
    Slot { bank: Bank::A, index: 7, name: "LED_PAD_5" },
    Slot { bank: Bank::A, index: 8, name: "LED_PAD_12" },
    Slot { bank: Bank::A, index: 9, name: "LED_PAD_11" },
    Slot { bank: Bank::A, index: 10, name: "LED_PAD_10" },
    Slot { bank: Bank::A, index: 11, name: "LED_PAD_9" },
    Slot { bank: Bank::A, index: 12, name: "LED_PAD_16" },
    Slot { bank: Bank::A, index: 13, name: "LED_PAD_15" },
    Slot { bank: Bank::A, index: 14, name: "LED_PAD_14" },
    Slot { bank: Bank::A, index: 15, name: "LED_PAD_13" },
    Slot { bank: Bank::A, index: 16, name: "LED_MUTE" },
    Slot { bank: Bank::A, index: 17, name: "LED_SOLO" },
    Slot { bank: Bank::A, index: 18, name: "LED_SELECT" },
    Slot { bank: Bank::A, index: 19, name: "LED_DUPLICATE" },
    Slot { bank: Bank::A, index: 20, name: "LED_NAVIGATE" },
    Slot { bank: Bank::A, index: 21, name: "LED_PAD_MODE" },
    Slot { bank: Bank::A, index: 22, name: "LED_PATTERN" },
    Slot { bank: Bank::A, index: 23, name: "LED_SCENE" },
    Slot { bank: Bank::A, index: 24, name: "LED_SHIFT" },
    Slot { bank: Bank::A, index: 25, name: "LED_TRANSPORT_ERASE" },
    Slot { bank: Bank::A, index: 26, name: "LED_TRANSPORT_GRID" },
    Slot { bank: Bank::A, index: 27, name: "LED_TRANSPORT_NEXT" },
    Slot { bank: Bank::A, index: 28, name: "LED_TRANSPORT_RECORD" },
    Slot { bank: Bank::A, index: 29, name: "LED_TRANSPORT_PLAY" },
    Slot { bank: Bank::B, index: 0, name: "LED_TRANSPORT_PREV" },
    Slot { bank: Bank::B, index: 1, name: "LED_TRANSPORT_STOP" },
    Slot { bank: Bank::B, index: 2, name: "LED_GROUP_H" },
    Slot { bank: Bank::B, index: 3, name: "LED_GROUP_G" },
    Slot { bank: Bank::B, index: 4, name: "LED_GROUP_D" },
    Slot { bank: Bank::B, index: 5, name: "LED_GROUP_C" },
    Slot { bank: Bank::B, index: 6, name: "LED_GROUP_F" },
    Slot { bank: Bank::B, index: 7, name: "LED_GROUP_E" },
    Slot { bank: Bank::B, index: 8, name: "LED_GROUP_B" },
    Slot { bank: Bank::B, index: 9, name: "LED_GROUP_A" },
    Slot { bank: Bank::B, index: 10, name: "LED_AUTO_WRITE" },
    Slot { bank: Bank::B, index: 11, name: "LED_SNAP" },
    Slot { bank: Bank::B, index: 12, name: "LED_RIGHT" },
    Slot { bank: Bank::B, index: 13, name: "LED_LEFT" },
    Slot { bank: Bank::B, index: 14, name: "LED_SAMPLE" },
    Slot { bank: Bank::B, index: 15, name: "LED_BROWSE" },
    Slot { bank: Bank::B, index: 16, name: "LED_STEP" },
    Slot { bank: Bank::B, index: 17, name: "LED_CONTROL" },
    Slot { bank: Bank::B, index: 18, name: "LED_SCREEN_BUTTON_8" },
    Slot { bank: Bank::B, index: 19, name: "LED_SCREEN_BUTTON_7" },
    Slot { bank: Bank::B, index: 20, name: "LED_SCREEN_BUTTON_6" },
    Slot { bank: Bank::B, index: 21, name: "LED_SCREEN_BUTTON_5" },
    Slot { bank: Bank::B, index: 22, name: "LED_SCREEN_BUTTON_4" },
    Slot { bank: Bank::B, index: 23, name: "LED_SCREEN_BUTTON_3" },
    Slot { bank: Bank::B, index: 24, name: "LED_SCREEN_BUTTON_2" },
    Slot { bank: Bank::B, index: 25, name: "LED_SCREEN_BUTTON_1" },
    Slot { bank: Bank::B, index: 26, name: "LED_NOTE_REPEAT" },
];

/// Where a light is, by the scripts' name for it.
pub fn slot(name: &str) -> Option<(Bank, usize)> {
    SLOTS.iter().find(|slot| slot.name == name).map(|slot| (slot.bank, slot.index))
}

/// A script's brightness (0..1, `setLEDLevel`) as the byte the bank takes: nothing at all stays
/// nothing (a level of 0.001 must not light an LED), the top of the range is [`ON`].
pub fn brightness(level: f64) -> u8 {
    if level <= 0.0 {
        return OFF;
    }
    ((level.min(1.0) * f64::from(ON)).round() as u8).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one that is easy to get wrong and expensive on the bench: a full sweep of zeros
    /// must not take the screens with it.
    #[test]
    fn turning_everything_off_leaves_the_screens_lit() {
        let mut leds = Leds::new();
        for index in 0..BACKLIGHT {
            assert!(leds.set(Bank::B, index, ON), "every byte before the backlight is a light");
        }
        leds.set_backlight(64);
        leds.all_off();

        let [a, b] = leds.frames();
        assert!(a[2..].iter().all(|l| *l == OFF), "no light in bank A");
        assert!(b[2..2 + BACKLIGHT].iter().chain(b[2 + BACKLIGHT + 1..].iter()).all(|l| *l == OFF), "no light in bank B");
        assert_eq!(b[2 + BACKLIGHT], 64, "the backlight is not a light: it keeps its own level");
    }

    #[test]
    fn the_backlight_byte_is_not_an_led() {
        let mut leds = Leds::new();
        assert!(!leds.set(Bank::B, BACKLIGHT, ON), "byte 27 of bank B is the backlight");
        assert_eq!(leds.get(Bank::B, BACKLIGHT), None);
        assert!(leds.set(Bank::B, BACKLIGHT - 1, ON), "the byte before it is a light");
        assert!(leds.set(Bank::B, BACKLIGHT + 1, ON), "and so are the two after it");
        assert!(leds.set(Bank::B, Bank::B.leds() - 1, ON), "the bank's last light byte is its 30th");
        assert!(!leds.set(Bank::B, Bank::B.leds(), ON), "its 31st is not one");
        assert!(leds.set(Bank::A, LEDS - 1, ON), "bank A's last byte is a light");
    }

    #[test]
    fn a_frame_starts_with_the_banks_own_id() {
        let mut leds = Leds::new();
        assert!(leds.set(Bank::A, 28, ON));
        let [a, b] = leds.frames();
        assert_eq!((a[0], a[1]), (0x0c, 0x00), "bank A");
        assert_eq!((b[0], b[1]), (0x0c, 0x1e), "bank B, whose id is not an offset");
        assert_eq!(a[2 + 28], ON, "REC on bank A, as measured");
        assert_eq!(a.len(), 33, "0c, the bank id, and 31 levels");
    }

    #[test]
    fn the_boot_backlight_is_the_units_own() {
        assert_eq!(Leds::new().backlight(), BACKLIGHT_DEFAULT);
        assert_eq!(Leds::new().frames()[1][2 + BACKLIGHT], BACKLIGHT_DEFAULT);
    }

    /// The panel prints 41 switches and 16 pads, and every one of them lights — 57 lights, learned
    /// one byte at a time. So the map is complete when those two lists and this one agree, which is
    /// a stronger claim than any count: a light cannot go missing without failing the build.
    #[test]
    fn every_control_and_pad_on_the_panel_has_a_light() {
        use crate::{controls, pads};
        assert_eq!(SLOTS.len(), 57, "41 switches and 16 pads");

        let mut mapped: Vec<&str> = SLOTS.iter().map(|slot| slot.name).collect();
        mapped.sort_unstable();

        let mut expected: Vec<&str> = controls::CONTROLS.iter().map(|control| control.led).chain(pads::LEDS).collect();
        expected.sort_unstable();

        assert_eq!(mapped, expected, "the lights are the controls' and the pads', each once");
        assert_eq!(slot("LED_TRANSPORT_PLAY"), Some((Bank::A, 29)), "PLAY, where the bench first saw it");
        assert_eq!(slot("LED_GROUP_A"), Some((Bank::B, 9)), "and GROUP A, likewise");
        assert_eq!(slot("LED_PAD_4"), Some((Bank::A, 0)), "the pads run backwards through their scan");
    }

    /// Three bytes light nothing: bank A's 30th, and bank B's 28th and 29th. Named here so the gap in
    /// the map is a measured finding rather than a row somebody forgot.
    #[test]
    fn the_three_dark_bytes_are_the_measured_ones() {
        for (bank, index) in [(Bank::A, 30), (Bank::B, 28), (Bank::B, 29)] {
            assert!(!SLOTS.iter().any(|slot| slot.bank == bank && slot.index == index), "{bank:?} byte {index} lit nothing");
            assert!(Leds::new().get(bank, index).is_some(), "but it is a real light byte, not the backlight");
        }
        assert_eq!(SLOTS.len() + 3, 60, "and the rest of the panel's light bytes are mapped");
    }

    #[test]
    fn no_slot_is_claimed_twice_and_every_one_is_a_light() {
        for (index, slot) in SLOTS.iter().enumerate() {
            assert!(
                !SLOTS[index + 1..].iter().any(|other| other.bank == slot.bank && other.index == slot.index),
                "{} is on a byte another light claims",
                slot.name
            );
            assert!(!SLOTS[index + 1..].iter().any(|other| other.name == slot.name), "{} is named twice", slot.name);
            // A slot that lands on the backlight, or past the bank, would never light.
            assert!(Leds::new().get(slot.bank, slot.index).is_some(), "{} is on a real light", slot.name);
        }
    }

    #[test]
    fn a_name_is_set_where_it_has_a_byte_and_ignored_where_it_has_not() {
        let mut leds = Leds::new();
        assert!(leds.set_named("LED_TRANSPORT_PLAY", ON));
        assert_eq!(leds.get_named("LED_TRANSPORT_PLAY"), Some(ON));
        assert_eq!(leds.frames()[0][2 + 29], ON, "bank A, byte 29, as measured");
        assert!(!leds.set_named("LED_WHEEL_BUTTON_UP", ON), "a light an MK1 does not have");
        assert_eq!(leds.get_named("LED_WHEEL_BUTTON_UP"), None);
    }

    #[test]
    fn a_level_is_a_brightness_and_zero_is_dark() {
        assert_eq!(brightness(0.0), OFF);
        assert_eq!(brightness(-1.0), OFF, "a negative level is not a light");
        assert_eq!(brightness(1.0), ON);
        assert_eq!(brightness(2.0), ON, "and above the top is the top");
        assert_eq!(brightness(0.001), 1, "a level that is not zero still lights, faintly");
        assert_eq!(brightness(0.5), 0x80);
    }
}
