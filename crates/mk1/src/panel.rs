//! What is **on the panel**, as its silkscreen prints it.
//!
//! Three sources disagree about an MK1's controls and only one of them is the panel:
//!
//! - **The scripts over-approximate.** The MK1's pages inherit from `HardwareControllerBase`,
//!   shared with the MK2 and the Studio, so they register handlers for controls this panel does not
//!   have (`BUTTON_ALL`, `BUTTON_ENTER`, `BUTTON_WHEEL`, `BUTTON_MASTER_LEFT`/`RIGHT`).
//! - **The Controller Editor template is wrong in both directions.** `Maschine.ncs` lists `KEYBOARD`
//!   and `F1`/`F2`, which an MK1 does not have, and misses `SHIFT`, `SNAP`, `AUTO WRITE`, `RESTART`,
//!   `PAD MODE`, `METRONOME` and both pairs of arrows.
//! - **The silkscreen is the panel**, and a photograph of it settles a pass in one look.
//!
//! That order of trust cost this thread two wrong learning lists — one from the scripts, one from
//! the `.ncs` — each of which sent a person hunting buttons that were not there. A picture of the
//! hardware the owner is standing in front of is the cheapest arbiter available; ask for it before
//! deriving an inventory from any file.
//!
//! Labels are printed as the panel prints them. A label in `()` is the panel's own secondary
//! marking on the same control (its shift function), not a separate button.

/// One switch on the MK1's panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    /// The label on the panel.
    pub label: &'static str,
    /// What the panel prints second on the same control, if anything.
    pub also: &'static str,
}

const fn key(label: &'static str) -> Switch {
    Switch { label, also: "" }
}

/// The MK1's art above the pads: two rows by the screens, and the column beside the pads.
const fn marked(label: &'static str, also: &'static str) -> Switch {
    Switch { label, also }
}

/// Every switch on the panel, in a walk over it: top left to right, then down.
///
/// The eight unlabelled white buttons above the screens are `SCREEN 1..8` left to right; they are
/// the soft keys a page names.
pub const SWITCHES: &[Switch] = &[
    // Above the left screen.
    key("CONTROL"),
    key("STEP"),
    // The eight soft keys along the top, left to right.
    marked("SCREEN 1", ""),
    marked("SCREEN 2", ""),
    marked("SCREEN 3", ""),
    marked("SCREEN 4", ""),
    marked("SCREEN 5", ""),
    marked("SCREEN 6", ""),
    marked("SCREEN 7", ""),
    marked("SCREEN 8", ""),
    // MODULES.
    key("BROWSE"),
    key("SAMPLING"),
    // The two page arrows beside them.
    key("LEFT ARROW"),
    key("RIGHT ARROW"),
    // SAVE.
    key("SNAP"),
    key("AUTO WRITE"),
    // The column beside the pads, top to bottom.
    key("SCENE"),
    key("PATTERN"),
    key("PAD MODE"),
    key("NAVIGATE"),
    key("DUPLICATE"),
    key("SELECT"),
    key("SOLO"),
    key("MUTE"),
    // MASTER: TAP TEMPO is the one switch there — the three beside it are encoders.
    marked("NOTE REPEAT", "TAP TEMPO"),
    // GROUPS, silkscreened A–H.
    key("GROUP A"),
    key("GROUP B"),
    key("GROUP C"),
    key("GROUP D"),
    key("GROUP E"),
    key("GROUP F"),
    key("GROUP G"),
    key("GROUP H"),
    // TRANSPORT, left to right and then the row below it.
    key("RESTART"),
    marked("STEP LEFT", "←STEP"),
    marked("STEP RIGHT", "STEP→"),
    key("GRID"),
    marked("PLAY", "METRONOME"),
    marked("REC", "COUNT IN"),
    marked("ERASE", "REPLACE"),
    key("SHIFT"),
];

/// The MK1's encoders, in a walk: the eight above the screens, then the master three.
///
/// The scripts register twelve `ENCODER_*`, but the twelfth is `ENCODER_LEVEL`, a control this
/// panel does not have — the same inherited over-approximation as the switches.
pub const ENCODERS: &[&str] =
    &["SCREEN 1", "SCREEN 2", "SCREEN 3", "SCREEN 4", "SCREEN 5", "SCREEN 6", "SCREEN 7", "SCREEN 8", "VOLUME", "TEMPO", "SWING"];

#[cfg(test)]
mod tests {
    use super::*;

    fn has(label: &str) -> bool {
        SWITCHES.iter().any(|s| s.label == label)
    }

    #[test]
    fn the_panel_is_forty_one_switches_and_no_duplicates() {
        assert_eq!(SWITCHES.len(), 41, "counted off the panel");
        let mut labels: Vec<&str> = SWITCHES.iter().map(|s| s.label).collect();
        labels.sort_unstable();
        let count = labels.len();
        labels.dedup();
        assert_eq!(labels.len(), count, "a control listed twice would be learned twice");
    }

    #[test]
    fn what_a_file_said_was_missing_is_on_the_panel() {
        // Each of these was declared absent from an MK1 by either the scripts or `Maschine.ncs`,
        // and each is printed on the panel.
        for present in ["SHIFT", "SNAP", "AUTO WRITE", "GRID", "PAD MODE", "NOTE REPEAT", "STEP LEFT"] {
            assert!(has(present), "{present} is on the panel");
        }
    }

    #[test]
    fn what_a_file_invented_is_not() {
        // `Maschine.ncs` lists all of these; none of them is on an MK1.
        for absent in ["KEYBOARD", "F1", "F2", "ALL", "ENTER", "Dial"] {
            assert!(!has(absent), "{absent} is not on the panel");
        }
        // And these are the MK2's, out of the shared base class.
        for absent in ["MASTER LEFT", "MASTER RIGHT"] {
            assert!(!has(absent), "{absent} is the MK2's");
        }
        assert_eq!(ENCODERS.len(), 11, "eight above the screens and the master three");
        assert!(!ENCODERS.contains(&"LEVEL"), "`ENCODER_LEVEL` is inherited, not present");
    }
}
