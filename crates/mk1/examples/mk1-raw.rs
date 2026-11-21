//! Every knob report in hex, with the per-nibble delta NI's own decoder would see.
//!
//! `NI::NHL2::SERVER::ControllerBase::processEncoders` — the function that turns this report into
//! clicks on Maschine — reads **one nibble per encoder** (`raw[index >> 1]`, low nibble for an even
//! index, high nibble for an odd one), compares it with the previous report, wraps the difference
//! into `[-7, +7]` and emits it. There is no 16-bit position in it, and nothing that could reflect.
//!
//! This tool prints both readings side by side, so a hand can settle which one the wire carries:
//! turn one knob **one click at a time** and watch whether a single nibble moves by 1 per click
//! (NI's model) or a byte pair moves by a whole click's worth of units (ours).
//!
//!     cargo run -p deckard-mk1 --example mk1-raw
//!     cargo run -p deckard-mk1 --example mk1-raw -- 6   # one byte pair only

use std::time::Duration;

use deckard_mk1::device::{Device, EP_IN};

fn main() {
    // `--log <path>` records the reports instead of printing them, so a turn can be analysed
    // instead of read: which nibbles move together, and which drift while the hand is still.
    let mut args = std::env::args().skip(1);
    let mut only: Option<usize> = None;
    let mut log: Option<std::fs::File> = None;
    while let Some(arg) = args.next() {
        if arg == "--log" {
            log = args.next().and_then(|path| std::fs::File::create(path).ok());
        } else {
            only = arg.parse().ok();
        }
    }

    let mut device = match Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            return;
        }
    };
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports().ok();

    match only {
        Some(pair) => println!("turn the knob on pair {pair}, one click at a time; Ctrl-C to stop"),
        None => println!("turn one knob, one click at a time; Ctrl-C to stop"),
    }

    // The 32-byte body of the last knob report, so the next one can be compared with it.
    let mut last: Option<[u8; 32]> = None;
    // Clicks per pair, summed: the probe's whole job is to give `UNITS_PER_CLICK` a measured value,
    // since these knobs have no detents and the constant is a comfort factor until they do.
    let mut totals = [0i32; 16];
    // Whether anything has been printed since the last report, so an idle repeat is silent.
    let mut quiet = true;

    loop {
        let Some(packet) = device.receive(Duration::from_millis(200)) else {
            if !quiet {
                println!();
                quiet = true;
            }
            continue;
        };
        if packet.endpoint != EP_IN || packet.data.first() != Some(&0x02) || packet.data.len() < 33 {
            continue;
        }

        let mut body = [0u8; 32];
        body.copy_from_slice(&packet.data[1..33]);
        if let Some(file) = log.as_mut() {
            use std::io::Write;
            let _ = writeln!(file, "{}", hex(&body));
        }

        let Some(previous) = last else {
            last = Some(body);
            continue;
        };
        last = Some(body);

        // What changed, as our 16-bit pairs read it and as NI's nibbles read it.
        let mut line = String::new();
        for pair in 0..16 {
            if only.is_some_and(|wanted| wanted != pair) {
                continue;
            }
            let (low, high) = (pair * 2, pair * 2 + 1);
            let before = u16::from_le_bytes([previous[low], previous[high]]);
            let now = u16::from_le_bytes([body[low], body[high]]);
            if before == now {
                continue;
            }

            // NI's wrap, over the four nibbles this pair carries: the difference of two four-bit
            // digits, taken modulo 16. Summed, so a revolution can be counted out by hand.
            // The app's own rule: both digits, compared, so the total is the app's total.
            let was_digits = deckard_mk1::encoders::digits(&previous, pair);
            let now_digits = deckard_mk1::encoders::digits(&body, pair);
            let movement = match (was_digits, now_digits) {
                (Some(a), Some(b)) => i32::from(deckard_mk1::encoders::clicks(a, b)),
                _ => 0,
            };
            let mut nibbles: Vec<String> = Vec::new();
            for index in low * 2..=high * 2 + 1 {
                let shifted = |value: u8| if index % 2 == 0 { value } else { value >> 4 };
                let was = shifted(previous[index / 2]) & 0x0f;
                let is = shifted(body[index / 2]) & 0x0f;
                if is == was {
                    continue;
                }
                let mut delta = i32::from(is) - i32::from(was);
                if delta > 7 {
                    delta -= 16;
                }
                if delta < -7 {
                    delta += 16;
                }
                let _ = delta;
                nibbles.push(format!("n{index}={was:x}->{is:x}({delta:+})"));
            }
            totals[pair] += movement;
            let total = totals[pair];

            line.push_str(&format!(
                "pair {pair:2} {:<9} {:02x}{:02x}->{:02x}{:02x} 16-bit {:6}  counts {movement:+}  total {total:+}  [{}]\n",
                deckard_mk1::encoders::label(pair).unwrap_or("-"),
                previous[high],
                previous[low],
                body[high],
                body[low],
                now as i32 - before as i32,
                nibbles.join(" "),
            ));
        }

        if !line.is_empty() {
            print!("{line}");
            quiet = false;
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join("")
}
