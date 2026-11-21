//! Which control each bit of the button report is, and the edges a report holds.
//!
//! Learned on the unit, one press per control (`mk1-buttons`), and printed here as `(byte, bit,
//! label)` with the byte counting payload bytes — the report's own numbering is two higher.
//!
//! The map is regular where it matters: payload byte 0 is the column beside the pads, byte 1 the
//! transport, byte 4 the eight screen keys **reversed** (SCREEN 1 at bit 7), and the groups split
//! A–D across bits 7–4 with E–H on bits 3–0. Payload bytes 5 and 6 sit on a `0x40` floor
//! ([`reports::AT_REST`]); `NOTE REPEAT` and `PLAY` live on top of it, so a decoder must read
//! above the floor rather than clear the byte.

use crate::reports;

/// One control on the panel: the bit that reports it, the label printed on it, and the name the
/// controller scripts answer to for it.
///
/// Those are three separate facts, each with its own arbiter. The **bit** only the unit can say (the
/// learning pass). The **label** is the silkscreen. The **name** is NI's, and the MK1's pages spell
/// it — the transport's play is `BUTTON_TRANSPORT_PLAY` while the panel prints `PLAY`. One row keeps
/// a wrong name a compile-time neighbour of the right bit, instead of a string in another file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    /// Payload byte of the `0x04` report (the report's own byte is this plus two).
    pub byte: usize,
    /// Bit within that byte.
    pub bit: u8,
    /// The label on the panel.
    pub label: &'static str,
    /// The `NI.HW` constant the scripts key their handler by, without the namespace.
    pub name: &'static str,
    /// The light inside the control: the `NI.HW.LED_*` constant the scripts set for it. It is not
    /// always the button's name with a different prefix — the screen keys are `BUTTON_SCREEN_n` and
    /// `LED_SCREEN_BUTTON_n` — which is why it is a column of its own rather than a derivation.
    pub led: &'static str,
}

const fn c(byte: usize, bit: u8, label: &'static str, name: &'static str, led: &'static str) -> Control {
    Control { byte, bit, label, name, led }
}

/// Every control the button report carries, learned press by press.
///
/// Three of the names are **inferred, not read**: the MK1's scripts register no handler for
/// `RESTART` or the two step arrows, so there is no spelling to copy. The reasoning is beside them,
/// and each is settled the first time the unit is pressed — a stop while playing, a step back, a
/// step forward — rather than by any file.
pub const CONTROLS: &[Control] = &[
    // Byte 0: the column beside the pads, top to bottom.
    c(0, 7, "SCENE", "BUTTON_SCENE", "LED_SCENE"),
    c(0, 6, "PATTERN", "BUTTON_PATTERN", "LED_PATTERN"),
    c(0, 5, "PAD MODE", "BUTTON_PAD_MODE", "LED_PAD_MODE"),
    c(0, 4, "NAVIGATE", "BUTTON_NAVIGATE", "LED_NAVIGATE"),
    c(0, 3, "DUPLICATE", "BUTTON_DUPLICATE", "LED_DUPLICATE"),
    c(0, 2, "SELECT", "BUTTON_SELECT", "LED_SELECT"),
    c(0, 1, "SOLO", "BUTTON_SOLO", "LED_SOLO"),
    c(0, 0, "MUTE", "BUTTON_MUTE", "LED_MUTE"),
    // Byte 1: transport. Bit 0 is free.
    //
    // `RESTART` is the one transport name the shared base class leaves unclaimed: it registers PLAY,
    // RECORD, ERASE, a PREV/NEXT **pair** — which is what the two step arrows are, a pair of handlers
    // needing two switches — and a LOOP/METRO no MK1 panel prints. `BUTTON_TRANSPORT_STOP` is what is
    // left over, and it is what the MK3's own stop button is called.
    c(1, 7, "RESTART", "BUTTON_TRANSPORT_STOP", "LED_TRANSPORT_STOP"),
    c(1, 6, "STEP LEFT", "BUTTON_TRANSPORT_PREV", "LED_TRANSPORT_PREV"),
    c(1, 5, "STEP RIGHT", "BUTTON_TRANSPORT_NEXT", "LED_TRANSPORT_NEXT"),
    c(1, 4, "GRID", "BUTTON_TRANSPORT_GRID", "LED_TRANSPORT_GRID"),
    c(1, 3, "SHIFT", "BUTTON_SHIFT", "LED_SHIFT"),
    c(1, 2, "ERASE", "BUTTON_TRANSPORT_ERASE", "LED_TRANSPORT_ERASE"),
    c(1, 1, "REC", "BUTTON_TRANSPORT_RECORD", "LED_TRANSPORT_RECORD"),
    // Byte 2: groups — A–D on the high nibble, E–H on the low one.
    c(2, 7, "GROUP A", "BUTTON_GROUP_A", "LED_GROUP_A"),
    c(2, 6, "GROUP B", "BUTTON_GROUP_B", "LED_GROUP_B"),
    c(2, 5, "GROUP C", "BUTTON_GROUP_C", "LED_GROUP_C"),
    c(2, 4, "GROUP D", "BUTTON_GROUP_D", "LED_GROUP_D"),
    c(2, 0, "GROUP E", "BUTTON_GROUP_E", "LED_GROUP_E"),
    c(2, 1, "GROUP F", "BUTTON_GROUP_F", "LED_GROUP_F"),
    c(2, 2, "GROUP G", "BUTTON_GROUP_G", "LED_GROUP_G"),
    c(2, 3, "GROUP H", "BUTTON_GROUP_H", "LED_GROUP_H"),
    // Byte 3: the row above the screens. Bit 0 is `CONTROL`.
    //
    // `SAMPLING` and both arrows are spelled differently from the panel: the constant is
    // `BUTTON_SAMPLE` (the page it opens is `PAGE_SAMPLING`), and the two page arrows are
    // `BUTTON_LEFT`/`BUTTON_RIGHT` — not `ARROW_LEFT`, which is an LED.
    c(3, 7, "STEP", "BUTTON_STEP", "LED_STEP"),
    c(3, 6, "SAMPLING", "BUTTON_SAMPLE", "LED_SAMPLE"),
    c(3, 5, "RIGHT ARROW", "BUTTON_RIGHT", "LED_RIGHT"),
    c(3, 4, "AUTO WRITE", "BUTTON_AUTO_WRITE", "LED_AUTO_WRITE"),
    c(3, 3, "SNAP", "BUTTON_SNAP", "LED_SNAP"),
    c(3, 2, "LEFT ARROW", "BUTTON_LEFT", "LED_LEFT"),
    c(3, 1, "BROWSE", "BUTTON_BROWSE", "LED_BROWSE"),
    c(3, 0, "CONTROL", "BUTTON_CONTROL", "LED_CONTROL"),
    // Byte 4: the eight soft keys, right to left (SCREEN 1 is bit 7).
    c(4, 7, "SCREEN 1", "BUTTON_SCREEN_1", "LED_SCREEN_BUTTON_1"),
    c(4, 6, "SCREEN 2", "BUTTON_SCREEN_2", "LED_SCREEN_BUTTON_2"),
    c(4, 5, "SCREEN 3", "BUTTON_SCREEN_3", "LED_SCREEN_BUTTON_3"),
    c(4, 4, "SCREEN 4", "BUTTON_SCREEN_4", "LED_SCREEN_BUTTON_4"),
    c(4, 3, "SCREEN 5", "BUTTON_SCREEN_5", "LED_SCREEN_BUTTON_5"),
    c(4, 2, "SCREEN 6", "BUTTON_SCREEN_6", "LED_SCREEN_BUTTON_6"),
    c(4, 1, "SCREEN 7", "BUTTON_SCREEN_7", "LED_SCREEN_BUTTON_7"),
    c(4, 0, "SCREEN 8", "BUTTON_SCREEN_8", "LED_SCREEN_BUTTON_8"),
    // Byte 5: the two that sit on the 0x40 floor.
    c(5, 0, "NOTE REPEAT", "BUTTON_NOTE_REPEAT", "LED_NOTE_REPEAT"),
    c(5, 1, "PLAY", "BUTTON_TRANSPORT_PLAY", "LED_TRANSPORT_PLAY"),
];

/// The control a bit belongs to, if any.
pub fn label(byte: usize, bit: u8) -> Option<&'static str> {
    CONTROLS.iter().find(|control| control.byte == byte && control.bit == bit).map(|control| control.label)
}

/// The light in a control (`NI.HW.<led>`), by the label on it.
pub fn led_name(label: &str) -> Option<&'static str> {
    CONTROLS.iter().find(|control| control.label == label).map(|control| control.led)
}

/// The name a control answers to (`NI.HW.<name>`), by the label on it.
pub fn name(label: &str) -> Option<&'static str> {
    CONTROLS.iter().find(|control| control.label == label).map(|control| control.name)
}

/// The controls a button state holds down, in the table's order.
pub fn down(state: &[u8; 7]) -> Vec<&'static str> {
    CONTROLS.iter().filter(|control| state[control.byte] & (1 << control.bit) != 0).map(|control| control.label).collect()
}

/// A control changing state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down(&'static str),
    Up(&'static str),
}

impl Event {
    /// The panel label this edge is about.
    pub fn label(self) -> &'static str {
        match self {
            Event::Down(label) | Event::Up(label) => label,
        }
    }

    /// The `NI.HW` name a driver hands the scripts for this edge (`None` for a label that is not a
    /// control, which no decoder produces).
    pub fn name(self) -> Option<&'static str> {
        name(self.label())
    }
}

/// Turns button states into edges: a control is `Down`/`Up` only on the report where it changes,
/// so a held button does not repeat and a release is not mistaken for the next press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoder {
    /// The last state, floor already removed.
    previous: [u8; 7],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder starting from the panel at rest.
    pub fn new() -> Self {
        Self { previous: [0; 7] }
    }

    /// The next edges, from a button report's payload (see [`reports::buttons`]).
    pub fn decode(&mut self, state: &[u8; 7], out: &mut Vec<Event>) {
        let now = floored(state);
        for control in CONTROLS {
            let mask = 1u8 << control.bit;
            let down = now[control.byte] & mask != 0;
            let was = self.previous[control.byte] & mask != 0;
            match (down, was) {
                (true, false) => out.push(Event::Down(control.label)),
                (false, true) => out.push(Event::Up(control.label)),
                _ => {}
            }
        }
        self.previous = now;
    }
}

/// The state with the `0x40` rest value removed: what is a press rather than a floor.
pub fn floored(state: &[u8; 7]) -> [u8; 7] {
    let mut out = [0u8; 7];
    for (index, byte) in state.iter().enumerate() {
        out[index] = byte & !reports::AT_REST[index];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel;

    #[test]
    fn the_table_is_the_panel() {
        assert_eq!(CONTROLS.len(), 41, "41 switches on the panel");
        let mut learned: Vec<&str> = CONTROLS.iter().map(|c| c.label).collect();
        learned.sort_unstable();
        let mut printed: Vec<&str> = panel::SWITCHES.iter().map(|s| s.label).collect();
        printed.sort_unstable();
        assert_eq!(learned, printed, "every control learned is printed on the panel, and each once");
    }

    /// The names come from the scripts, so the scripts are the arbiter: every name is one the MK1's
    /// own handler table registers. Recorded from `Maschine/HardwareControllerBase.lua`'s
    /// `setupButtonHandler`, which the MK1's pages inherit — a superset, because the MK2 and the
    /// Studio share it, and short by the one name no MK1 page registers a handler for.
    const REGISTERED: &[&str] = &[
        "BUTTON_ARRANGE",
        "BUTTON_AUTO_WRITE",
        "BUTTON_BROWSE",
        "BUTTON_CONTROL",
        "BUTTON_DUPLICATE",
        "BUTTON_GROUP_A",
        "BUTTON_GROUP_B",
        "BUTTON_GROUP_C",
        "BUTTON_GROUP_D",
        "BUTTON_GROUP_E",
        "BUTTON_GROUP_F",
        "BUTTON_GROUP_G",
        "BUTTON_GROUP_H",
        "BUTTON_LEFT",
        "BUTTON_MUTE",
        "BUTTON_NAVIGATE",
        "BUTTON_NOTE_REPEAT",
        "BUTTON_PAD_MODE",
        "BUTTON_PATTERN",
        "BUTTON_RIGHT",
        "BUTTON_SAMPLE",
        "BUTTON_SCENE",
        "BUTTON_SCREEN_1",
        "BUTTON_SCREEN_2",
        "BUTTON_SCREEN_3",
        "BUTTON_SCREEN_4",
        "BUTTON_SCREEN_5",
        "BUTTON_SCREEN_6",
        "BUTTON_SCREEN_7",
        "BUTTON_SCREEN_8",
        "BUTTON_SELECT",
        "BUTTON_SHIFT",
        "BUTTON_SNAP",
        "BUTTON_SOLO",
        "BUTTON_STEP",
        "BUTTON_TRANSPORT_ERASE",
        "BUTTON_TRANSPORT_GRID",
        "BUTTON_TRANSPORT_NEXT",
        "BUTTON_TRANSPORT_PLAY",
        "BUTTON_TRANSPORT_PREV",
        "BUTTON_TRANSPORT_RECORD",
    ];

    #[test]
    fn every_name_is_one_the_scripts_register() {
        for control in CONTROLS {
            // The one inferred name: no MK1 page registers a handler for STOP, so there is no
            // spelling to copy and the fit comes from what is left over (see the table).
            if control.name == "BUTTON_TRANSPORT_STOP" {
                assert_eq!(control.label, "RESTART", "the stop is the panel's restart");
                continue;
            }
            assert!(REGISTERED.contains(&control.name), "{} is {}", control.name, control.label);
        }
    }

    /// What the shared base class registers for the MK2 and the Studio, which this panel does not
    /// print. Named rather than ignored, so an entry growing here has to be justified.
    const OTHER_MODELS: &[&str] = &["BUTTON_ARRANGE"];

    #[test]
    fn every_registration_is_claimed_or_another_models() {
        let ours: Vec<&str> = CONTROLS.iter().map(|c| c.name).collect();
        for registered in REGISTERED {
            assert!(ours.contains(registered) || OTHER_MODELS.contains(registered), "{registered} is registered and unaccounted for");
        }
        for other in OTHER_MODELS {
            assert!(!ours.contains(other), "{other} is not on an MK1");
        }
    }

    /// The lights the MK1's own pages set, recorded from `Maschine/HardwareControllerBase.lua`,
    /// `Maschine/Maschine/` and `Shared/Components/` — 41 of them, one per control here. The two
    /// namespaces are not parallel: a screen key's light is `LED_SCREEN_BUTTON_n`.
    const LEDS: &[&str] = &[
        "LED_AUTO_WRITE",
        "LED_BROWSE",
        "LED_CONTROL",
        "LED_DUPLICATE",
        "LED_GROUP_A",
        "LED_GROUP_B",
        "LED_GROUP_C",
        "LED_GROUP_D",
        "LED_GROUP_E",
        "LED_GROUP_F",
        "LED_GROUP_G",
        "LED_GROUP_H",
        "LED_LEFT",
        "LED_MUTE",
        "LED_NAVIGATE",
        "LED_NOTE_REPEAT",
        "LED_PAD_MODE",
        "LED_PATTERN",
        "LED_RIGHT",
        "LED_SAMPLE",
        "LED_SCENE",
        "LED_SCREEN_BUTTON_1",
        "LED_SCREEN_BUTTON_2",
        "LED_SCREEN_BUTTON_3",
        "LED_SCREEN_BUTTON_4",
        "LED_SCREEN_BUTTON_5",
        "LED_SCREEN_BUTTON_6",
        "LED_SCREEN_BUTTON_7",
        "LED_SCREEN_BUTTON_8",
        "LED_SELECT",
        "LED_SHIFT",
        "LED_SNAP",
        "LED_SOLO",
        "LED_STEP",
        "LED_TRANSPORT_ERASE",
        "LED_TRANSPORT_GRID",
        "LED_TRANSPORT_NEXT",
        "LED_TRANSPORT_PLAY",
        "LED_TRANSPORT_PREV",
        "LED_TRANSPORT_RECORD",
        "LED_TRANSPORT_STOP",
    ];

    /// `LED_TRANSPORT_STOP` in that list is the second half of the RESTART inference, and the
    /// stronger half: the base class writes `updateButtonLED(…, LED_TRANSPORT_STOP,
    /// BUTTON_TRANSPORT_STOP, IsPlaying)`, so the MK1 has a stop light and a stop button — and the
    /// panel's own name for it is RESTART.
    #[test]
    fn every_light_is_one_the_scripts_set() {
        let mut ours: Vec<&str> = CONTROLS.iter().map(|c| c.led).collect();
        ours.sort_unstable();
        let mut theirs: Vec<&str> = LEDS.to_vec();
        theirs.sort_unstable();
        assert_eq!(ours, theirs, "one light per control, and each one the scripts actually set");
        assert_eq!(led_name("SCREEN 1"), Some("LED_SCREEN_BUTTON_1"), "the namespaces differ here");
        assert_eq!(led_name("RESTART"), Some("LED_TRANSPORT_STOP"));
        assert_eq!(led_name("PAD MODE"), Some("LED_PAD_MODE"), "and a pad's light is not a button's");
    }

    #[test]
    fn a_control_answers_to_exactly_one_name() {
        for (index, control) in CONTROLS.iter().enumerate() {
            for other in &CONTROLS[index + 1..] {
                assert_ne!(control.name, other.name, "{} and {} share a name", control.label, other.label);
            }
        }
        assert_eq!(name("PLAY"), Some("BUTTON_TRANSPORT_PLAY"), "the panel prints PLAY, the scripts say TRANSPORT");
        assert_eq!(name("SAMPLING"), Some("BUTTON_SAMPLE"), "the page it opens is PAGE_SAMPLING");
        assert_eq!(name("KEYBOARD"), None, "and no invented label answers");
        assert_eq!(Event::Down("SHIFT").name(), Some("BUTTON_SHIFT"), "an edge carries its name");
    }

    #[test]
    fn no_bit_belongs_to_two_controls() {
        for (index, control) in CONTROLS.iter().enumerate() {
            for other in &CONTROLS[index + 1..] {
                assert!(
                    control.byte != other.byte || control.bit != other.bit,
                    "{} and {} share byte {} bit {}",
                    control.label,
                    other.label,
                    control.byte,
                    control.bit
                );
            }
        }
    }

    #[test]
    fn a_press_and_its_release_are_each_one_edge() {
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        let idle = reports::AT_REST;
        decoder.decode(&idle, &mut out);
        assert!(out.is_empty(), "the panel at rest reports no edges");

        let mut play = reports::AT_REST;
        play[5] = 0x42;
        decoder.decode(&play, &mut out);
        decoder.decode(&play, &mut out);
        assert_eq!(out, vec![Event::Down("PLAY")], "held is one edge, not two");

        decoder.decode(&idle, &mut out);
        assert_eq!(out, vec![Event::Down("PLAY"), Event::Up("PLAY")], "and one release");
    }

    #[test]
    fn the_floor_and_the_free_bits_report_nothing() {
        assert!(down(&reports::AT_REST).is_empty(), "nothing is down at rest");
        // Byte 1 bit 0 and byte 6 have never answered a press.
        let mut odd = reports::AT_REST;
        odd[1] |= 0x01;
        odd[6] = 0x80;
        assert!(down(&odd).is_empty(), "a bit with no control is not a control");
        // And the two on the floor are still readable.
        let mut play = reports::AT_REST;
        play[5] = 0x42;
        assert_eq!(down(&play), vec!["PLAY"], "PLAY sits on the floor, not under it");
    }
}
