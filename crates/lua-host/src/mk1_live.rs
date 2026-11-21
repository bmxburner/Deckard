//! Joining an MK1 to its controller scripts: packets in, script calls out, the page and the lights
//! back.
//!
//! The MK1's protocol is closed (`deckard_mk1`: the button bits, the knobs as little-endian angles,
//! the pads as a scan, the two ST7529 panels), so this module is assembly and nothing else. It is
//! separate from `bin/mk1-live.rs` because everything here can be tested with no hardware: a packet
//! in, the actions it asks for out, and the page as the bits the panels take.
//!
//! Three traps from the protocol docs are handled here rather than in the binary, because they are
//! the ones that go wrong quietly:
//!
//! - **A press is an edge.** [`deckard_mk1::controls::Decoder`] already folds repeated reports, and
//!   the pads are folded the same way here: a hit decays across transfers and its release can carry
//!   its own burst, so a level test would read the previous press.
//! - **The knobs are angles, not movements.** The first report of each pair is a **baseline**: it
//!   says where the knob already is, and taking it as movement would swing every parameter at boot.
//! - **The pads' two copies are folded** ([`deckard_mk1::pads::state`]) and a transfer is only
//!   believed when it is a pad transfer: `0x84` is an endpoint, not a report id.

use crate::Host;
use crate::state::Led;
use deckard_mk1::{controls, device, encoders, leds, pads, reports, screens};

/// What one packet asks the scripts to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// A switch went down or up. `name` is the `NI.HW` constant, without its namespace.
    Button { name: &'static str, down: bool },
    /// A knob turned, by a fraction of a revolution (a full turn is 1.0).
    Encoder { name: &'static str, turns: f64 },
    /// A pad was hit (`down`) or released, with its pressure as 0..1.
    Pad { index: u8, down: bool, value: f64 },
}

/// The MK1's decoders, at their rest states.
#[derive(Debug, Clone)]
pub struct Live {
    buttons: controls::Decoder,
    /// Each knob's last pair of click **digits**, `None` until its first report (the baseline): they
    /// say where the knob already is, so the first report asks for nothing.
    knobs: [Option<[u8; 2]>; 16],
    /// Each pad's last pressure, folded from the transfer's two copies.
    hits: [u16; 16],
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl Live {
    pub fn new() -> Self {
        Live { buttons: controls::Decoder::new(), knobs: [None; 16], hits: [0; 16] }
    }

    /// Where each knob's click digits stand, as the last knob report said (`None` until its first).
    /// For a log, and for anyone asking what the panel thinks before a movement is worked out.
    pub fn knob_digits(&self) -> [Option<[u8; 2]>; 16] {
        self.knobs
    }

    /// What a packet from `endpoint` asks for. A packet from another endpoint, or one this decoder
    /// does not recognise, asks for nothing.
    pub fn packet(&mut self, endpoint: u8, data: &[u8]) -> Vec<Action> {
        match endpoint {
            device::EP_PADS => self.pads(data),
            device::EP_IN => self.report(data),
            _ => Vec::new(),
        }
    }

    /// `0x81`: buttons and knobs, each led by a report id.
    fn report(&mut self, packet: &[u8]) -> Vec<Action> {
        let mut out = Vec::new();
        match reports::classify(packet) {
            Some(reports::Report::Buttons(_)) => {
                if let Some(state) = reports::buttons(packet) {
                    let mut events = Vec::new();
                    self.buttons.decode(&state, &mut events);
                    for event in events {
                        if let Some(name) = event.name() {
                            out.push(Action::Button { name, down: matches!(event, controls::Event::Down(_)) });
                        }
                    }
                }
            }
            Some(reports::Report::Knobs(_)) => {
                let Some(body) = encoders::body(packet) else { return out };
                for encoder in encoders::ENCODERS {
                    let Some(now) = encoders::digits(body, encoder.pair) else { continue };
                    let Some(before) = self.knobs[encoder.pair] else {
                        // The baseline: the digits are already here, and the knob did not move.
                        self.knobs[encoder.pair] = Some(now);
                        continue;
                    };
                    self.knobs[encoder.pair] = Some(now);
                    // Both digits, modulo sixteen: a carry is not a turn, and digits that disagree are
                    // the knob's own drift rather than the hand (see `encoders::clicks`).
                    let clicks = encoders::clicks(before, now);
                    if clicks == 0 {
                        continue;
                    }
                    out.push(Action::Encoder { name: encoder.name, turns: encoders::turns_from_clicks(i32::from(clicks)) });
                }
            }
            _ => {}
        }
        out
    }

    /// `0x84`: the pad state itself, sixteen entries twice. A pad's edges are crossings of
    /// [`deckard_mk1::pads::TOUCH`], so a held pad sends one `down` and a decaying one is not a new
    /// hit.
    fn pads(&mut self, transfer: &[u8]) -> Vec<Action> {
        let state = pads::state(transfer);
        let mut out = Vec::new();
        for (position, pressure) in state.iter().enumerate() {
            let now = *pressure >= pads::TOUCH;
            let was = self.hits[position] >= pads::TOUCH;
            self.hits[position] = *pressure;
            if now == was {
                continue;
            }
            let pad = pads::PAD_OF_POSITION[position];
            let value = f64::from(*pressure) / f64::from(pads::PRESSURE);
            out.push(Action::Pad { index: pad, down: now, value: value.clamp(0.0, 1.0) });
        }
        out
    }
}

/// Hand one action to the scripts, through the calls the app would make.
pub fn apply(host: &mut Host, action: Action) -> mlua::Result<()> {
    match action {
        Action::Button { name, down } => host.button(name, down),
        Action::Encoder { name, turns } => host.encoder(name, turns),
        Action::Pad { index, down, value } => {
            host.pad_event(i64::from(index), down, value);
            Ok(())
        }
    }
}

/// What the scripts have told the panel's lights to show, for the slots this driver knows
/// ([`deckard_mk1::leds::SLOTS`]). A light with no measured slot stays dark.
pub fn leds(host: &Host) -> leds::Leds {
    let mut out = leds::Leds::new();
    for slot in leds::SLOTS {
        if let Some(led) = host.led(slot.name) {
            out.set(slot.bank, slot.index, level(led));
        }
    }
    out
}

/// A script's LED as the MK1's brightness byte.
///
/// `setLEDColorLUT` is not a colour on this controller — it has no colour channel — so a state is
/// read for what it means: off, dim, or lit ([`deckard_mk1::leds::DIM`] and
/// [`deckard_mk1::leds::ON`]).
pub fn level(led: Led) -> u8 {
    match led.lut {
        Some((_, state)) => match state {
            ..=1 => leds::OFF,
            2 | 3 => leds::DIM,
            _ => leds::ON,
        },
        None => leds::brightness(led.level),
    }
}

/// The active page, as the two panels take it: render the page (and its overlay) at `width` ×
/// `height`, then pack each 255-wide half on its own display.
///
/// `paper` is the colour the canvas shows where nothing is drawn (the page's own paper), and
/// `paper_lit` which way round the panel takes it — the MK1's sheet paints black ink and a white
/// spacer that is only a spacer if it can be seen, so the paper is what lights up.
pub fn panels(host: &Host, look: &deckard_nwl::draw::Look, size: (usize, usize), paper: [u8; 4], paper_lit: bool) -> Option<[Vec<u8>; 2]> {
    let (page, overlay) = host.display()?;
    let mut canvas = look.render(&page, size.0, size.1);
    if let Some(overlay) = overlay {
        look.render_over(&mut canvas, &overlay);
    }
    Some(screens::halves(&bits(&canvas, paper, paper_lit), canvas.height))
}

/// A rendered canvas as a one-bit-per-pixel bitmap, where a set bit is a lit pixel.
pub fn bits(canvas: &deckard_nwl::draw::Canvas, paper: [u8; 4], paper_lit: bool) -> Vec<u8> {
    let stride = canvas.width.div_ceil(8);
    let mut out = vec![0u8; stride * canvas.height];
    for y in 0..canvas.height {
        for x in 0..canvas.width {
            let p = canvas.px[y * canvas.width + x];
            let luma = (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
            let is_paper = if paper == deckard_nwl::draw::WHITE { luma >= 128 } else { luma < 128 };
            if is_paper == paper_lit {
                out[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

/// A frame a panel already shows, kept to decide whether a redraw is worth sending.
pub fn same(a: &[Vec<u8>; 2], b: &[Vec<u8>; 2]) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit's idle button report, and `PLAY` down (payload byte 5, over the `0x40` floor).
    const IDLE: [u8; 8] = [0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40];
    const PLAY: [u8; 8] = [0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x42, 0x40];

    /// A knob report with `pair`'s two digits both set to `digit` — a turn as the unit sends one,
    /// its two copies of the count agreeing.
    fn knobs(pair: usize, digit: u8) -> Vec<u8> {
        let mut packet = vec![0x02];
        for n in 0..16 {
            let value = if n == pair { u16::from(digit & 0x0f) * 0x11 } else { 0x1000 + n as u16 };
            packet.extend_from_slice(&value.to_le_bytes());
        }
        packet
    }

    /// A knob report with `pair`'s two digits set to `left` and `right`: a test can hand the
    /// decoder digits that disagree (the knob's drift) or agree (a turn).
    fn knob_pair(pair: usize, left: u8, right: u8) -> Vec<u8> {
        let mut packet = vec![0x02];
        for n in 0..16 {
            let value = if n == pair { u16::from(right & 0x0f) << 8 | u16::from(left & 0x0f) } else { 0x1000 + n as u16 };
            packet.extend_from_slice(&value.to_le_bytes());
        }
        packet
    }

    /// Sixteen pad entries, twice, at rest — the unit untouched.
    fn resting_pads() -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        for copy in 0..2 {
            for position in 0..16u16 {
                out.extend_from_slice(&(position << 12).to_le_bytes());
            }
            let _ = copy;
        }
        out
    }

    #[test]
    fn a_press_is_one_edge_with_the_scripts_name_for_it() {
        let mut live = Live::new();
        assert_eq!(live.packet(device::EP_IN, &IDLE), vec![], "at rest, nothing");
        assert_eq!(
            live.packet(device::EP_IN, &PLAY),
            vec![Action::Button { name: "BUTTON_TRANSPORT_PLAY", down: true }],
            "the panel prints PLAY, the scripts answer to BUTTON_TRANSPORT_PLAY"
        );
        assert_eq!(live.packet(device::EP_IN, &PLAY), vec![], "held is still one edge");
        assert_eq!(
            live.packet(device::EP_IN, &IDLE),
            vec![Action::Button { name: "BUTTON_TRANSPORT_PLAY", down: false }],
            "and the release is the other one"
        );
    }

    #[test]
    fn the_first_knob_report_is_a_baseline_not_a_turn() {
        let mut live = Live::new();
        assert_eq!(live.packet(device::EP_IN, &knobs(8, 3)), vec![], "the knob is already there");
        // VOLUME on pair 8: three clicks on.
        let turned = live.packet(device::EP_IN, &knobs(8, 6));
        assert_eq!(turned.len(), 1);
        let Action::Encoder { name, turns } = turned[0] else { panic!("not a knob: {:?}", turned[0]) };
        assert_eq!(name, "ENCODER_VOLUME");
        assert!(
            (turns * f64::from(encoders::CLICKS_PER_TURN) - 3.0).abs() < 1e-9,
            "{turns} of a turn is {} clicks",
            turns * f64::from(encoders::CLICKS_PER_TURN)
        );
        assert_eq!(live.packet(device::EP_IN, &knobs(8, 6)), vec![], "standing still is no turn");
    }

    /// At rest the two digits move apart — one down three, the other up four, every report — which
    /// is the knob's own drift and not a hand, so nothing goes out.
    #[test]
    fn an_idle_knob_reports_but_does_not_turn() {
        let mut live = Live::new();
        live.packet(device::EP_IN, &knob_pair(9, 8, 8));
        let turned = live.packet(device::EP_IN, &knob_pair(9, 9, 9));
        assert_eq!(turned.len(), 1, "one click is a turn: {turned:?}");
        // The measured drift at rest: one digit three back while the other goes four on.
        let drifted = live.packet(device::EP_IN, &knob_pair(9, 6, 13));
        assert_eq!(drifted, vec![], "digits that disagree are the knob's drift, not a turn");
    }

    #[test]
    fn a_turn_across_the_wrap_is_a_small_turn() {
        let mut live = Live::new();
        live.packet(device::EP_IN, &knobs(0, 0xa));
        // 0xA -> 0x3 is seven back, which is what the modulo-16 fold says, and never the
        // 63 000 units a 16-bit subtraction would have reported.
        let turned = live.packet(device::EP_IN, &knobs(0, 3));
        assert!(matches!(turned[..], [Action::Encoder { turns, .. }] if (turns + 7.0 / 256.0).abs() < 1e-9), "{turned:?}");
    }

    #[test]
    fn a_pad_is_hit_and_released_once_and_named_as_the_panel_numbers_it() {
        let mut live = Live::new();
        assert_eq!(live.packet(device::EP_PADS, &resting_pads()), vec![], "at rest, nothing");

        // Pad 13 is scan position 0: the measured hard hit, 0x0c1c = 3100.
        let mut hit = resting_pads();
        hit[0] = 0x1c;
        hit[1] = 0x0c;
        let actions = live.packet(device::EP_PADS, &hit);
        assert_eq!(actions.len(), 1, "{actions:?}");
        let Action::Pad { index, down, value } = actions[0] else { panic!("not a pad") };
        assert_eq!((index, down), (13, true), "the scan starts at the top row");
        assert!((value - 0.757).abs() < 1e-3, "3100 of 4095");

        // Decaying is still one press.
        let mut softer = hit.clone();
        softer[0] = 0x00;
        softer[1] = 0x06;
        assert_eq!(live.packet(device::EP_PADS, &softer), vec![], "a decaying hit is not a new one");

        let released = live.packet(device::EP_PADS, &resting_pads());
        assert!(matches!(released[..], [Action::Pad { index: 13, down: false, .. }]), "{released:?}");
    }

    #[test]
    fn a_transfer_on_another_endpoint_and_an_unknown_report_ask_for_nothing() {
        let mut live = Live::new();
        assert_eq!(live.packet(0x82, &resting_pads()), vec![]);
        assert_eq!(live.packet(device::EP_IN, &[0x0b, 0x01]), vec![], "the AUTO_MSG ack is not a control");
        assert_eq!(live.packet(device::EP_IN, &[]), vec![]);
        // A knob report too short for pair 10 reads the pairs it does hold, and no more.
        let full = knobs(0, 100);
        assert_eq!(live.packet(device::EP_IN, &full[..6]), vec![], "the baseline, and nothing else");
    }

    /// One steady turn as the unit reported it (`DECKARD_LOG_KNOBS`), raw positions of SCREEN 3's
    /// pair: it climbs ~770 a report and **three times walks back and overshoots** — 25875 → 24590 →
    /// 27405, 32512 → 31744 → 34051, 58723 → 57959 → 60522.
    ///
    /// Kept because the bounce is the *panel's*, and the decoder deliberately smooths nothing: the
    /// click is the digit's own difference, so those dips go out as clicks back exactly as they came
    /// in. Anything that hid them would be inventing data the wire did not send.
    const STEADY_TURN: [u16; 62] = [
        17717, 18482, 20267, 21031, 22053, 22818, 23582, 24347, 25112, 25875, 24590, 27405, 28425, 29701, 30720, 31488, 32512, 31744,
        34051, 35333, 36362, 37132, 38161, 38932, 40216, 41244, 42015, 42787, 43815, 44585, 46128, 46899, 47672, 48700, 49471, 50499,
        51526, 52042, 52813, 53840, 54611, 55638, 56409, 57180, 57951, 58723, 57959, 60522, 61293, 62321, 63093, 64121, 64125, 63872,
        63108, 61833, 60813, 59792, 59283, 58518, 57498, 56734,
    ];

    #[test]
    fn a_steady_turn_is_read_as_its_digits_move_bounce_included() {
        let mut live = Live::new();
        let mut clicks = Vec::new();
        for position in STEADY_TURN {
            for action in live.packet(device::EP_IN, &knobs(4, ((position >> 8) & 0xf) as u8)) {
                let Action::Encoder { turns, .. } = action else { panic!("not a knob") };
                clicks.push(turns * f64::from(encoders::CLICKS_PER_TURN));
            }
        }
        assert!(clicks.iter().filter(|by| **by > 0.0).count() > clicks.len() / 2, "the turn is mostly forward: {clicks:?}");
        assert!(clicks.iter().any(|by| *by < 0.0), "the capture's own dips come out as clicks back: {clicks:?}");
    }

    #[test]
    fn a_turn_back_is_read_back_the_same_distance() {
        let mut live = Live::new();
        live.packet(device::EP_IN, &knobs(4, 0xe));
        let forward = live.packet(device::EP_IN, &knobs(4, 5));
        assert!(matches!(forward[..], [Action::Encoder { turns, .. }] if turns > 0.0), "{forward:?}");
        let back = live.packet(device::EP_IN, &knobs(4, 0xf));
        assert!(matches!(back[..], [Action::Encoder { turns, .. }] if turns < 0.0), "{back:?}");
    }

    #[test]
    fn a_page_renders_to_two_panels_and_the_paper_is_what_lights() {
        let canvas = deckard_nwl::draw::Canvas::new(510, 2, deckard_nwl::draw::WHITE);
        let [left, right] = screens::halves(&bits(&canvas, deckard_nwl::draw::WHITE, true), canvas.height);
        assert_eq!(left.len(), 2 * screens::BYTES / screens::ROWS, "two rows a half");
        assert!(left.iter().all(|b| *b == 0xff || *b == 0xdf), "a white canvas with its paper lit is all ink");
        assert!(right.iter().all(|b| *b == 0xff || *b == 0xdf));
        // The other way round, the same canvas is dark.
        let [dark, _] = screens::halves(&bits(&canvas, deckard_nwl::draw::WHITE, false), canvas.height);
        assert!(dark.iter().all(|b| *b == 0), "paper not lit is an empty panel");
    }

    #[test]
    fn a_level_is_read_for_what_it_means_on_a_one_colour_led() {
        assert_eq!(level(Led::default()), leds::OFF);
        assert_eq!(level(Led { level: 1.0, ..Led::default() }), leds::ON);
        assert_eq!(level(Led { level: 0.25, ..Led::default() }), 0x40, "a quarter of the range");
        // A colour-table state on a light that has no colour.
        assert_eq!(level(Led { lut: Some((3, 1)), ..Led::default() }), leds::OFF, "LS_OFF");
        assert_eq!(level(Led { lut: Some((3, 3)), ..Led::default() }), leds::DIM, "LS_DIM_FLASH");
        assert_eq!(level(Led { lut: Some((3, 4)), ..Led::default() }), leds::ON, "LS_BRIGHT");
    }
}
