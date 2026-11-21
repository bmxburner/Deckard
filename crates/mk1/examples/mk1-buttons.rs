//! Learn which bit of the MK1's `0x04` button report each button sets: it names a control,
//! you press it, it records the bit. Run it yourself (it prompts):
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-buttons
//! ```
//!
//! Press each control when asked and let go before the next; **type Enter then** to skip one
//! that answers nothing. `from` (1..) resumes at that control, appending to the file:
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-buttons -- 20
//! ```
//!
//! Writes the map to `$MK1_BUTTONS_OUT` (default `./mk1-buttons.txt`): one `byte shift label`
//! per line, the bytes counted from 0 as the report carries them. `MK1_BUTTONS_TRACE=1` prints
//! every button payload as it arrives.
//!
//! The controls are the panel itself, from `deckard_mk1::panel` — counted off its silkscreen. Both
//! the scripts and the Controller Editor's template are wrong about an MK1's inventory, in
//! opposite directions; `panel`'s doc comment says how. The three master knobs turn on `0x02`:
//! `mk1-encoders` asks for those.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Every switch on the panel, in a walk over it — from `pads::panel`, which takes the list from
/// the Controller Editor's template for this device rather than from the scripts.
use deckard_mk1::panel::SWITCHES;
use deckard_mk1::reports::AT_REST;

/// The button report's payload: seven bytes, a bit per control.
const BUTTON_BYTES: usize = 7;
const BITS: usize = BUTTON_BYTES * 8;

fn main() {
    let out = std::env::var("MK1_BUTTONS_OUT").unwrap_or_else(|_| "mk1-buttons.txt".into());
    let from: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let mut assigned = [false; BITS];
    let mut done: Vec<String> = Vec::new();
    if from > 1 {
        for line in std::fs::read_to_string(&out).unwrap_or_default().lines() {
            let mut parts = line.split('\t');
            let (byte, shift, name) = (parts.next(), parts.next(), parts.next().unwrap_or(""));
            if let (Some(byte), Some(shift)) = (byte, shift)
                && let (Ok(byte), Ok(shift)) = (byte.parse::<usize>(), shift.parse::<usize>())
                && byte < BUTTON_BYTES
                && shift < 8
            {
                assigned[byte * 8 + shift] = true;
            }
            done.push(name.to_string());
        }
    }
    // Append to whatever is already there unless asked otherwise. An index resume is not a
    // request to throw the earlier answers away, and keying truncation off `from == 1` silently
    // did exactly that: one `-- 1` cost a whole pass.
    let fresh = std::env::var("MK1_BUTTONS_FRESH").is_ok();
    let mut file = match std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&out) {
        Ok(file) => file,
        Err(what) => {
            eprintln!("{out}: {what}");
            return;
        }
    };

    // A control that answers nothing (a wheel's turn, a knob's press) must not hold the pass
    // up, and the terminal is the only input that isn't the panel: any line there is a skip.
    let skip = Arc::new(AtomicBool::new(false));
    std::thread::spawn({
        let skip = skip.clone();
        move || {
            let mut line = String::new();
            while std::io::stdin().read_line(&mut line).is_ok() && !line.is_empty() {
                skip.store(true, Ordering::SeqCst);
                line.clear();
            }
        }
    });

    let mut device = match deckard_mk1::device::Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            return;
        }
    };
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports().ok();

    println!("Press each control when asked, and let go before the next. Type Enter then to skip one.");
    let trace = std::env::var("MK1_BUTTONS_TRACE").is_ok();
    // Seed from the unit's own idle report: a bit that is set from the start is not a press, and
    // starting from zeroes would credit the first thing the panel happens to be saying.
    let mut held = [0u8; BUTTON_BYTES];
    let settle = Instant::now() + Duration::from_millis(400);
    while Instant::now() < settle {
        let Some(packet) = device.receive(Duration::from_millis(50)) else { continue };
        if let Some(now) = deckard_mk1::reports::buttons_raw(&packet.data) {
            held = now;
        }
    }
    if trace {
        eprintln!("at rest: {held:02x?}");
    }
    for (i, control) in SWITCHES.iter().enumerate().skip(from - 1) {
        if done.iter().any(|d| d == control.label) {
            continue;
        }
        skip.store(false, Ordering::SeqCst);
        print!("[{}/{}] {} ({}) … ", i + 1, SWITCHES.len(), control.label, control.label);
        std::io::stdout().flush().ok();
        let spoken = control.label.to_lowercase();
        let _ = std::process::Command::new("say").arg(&spoken).spawn();

        let mut found = None;
        let mut claimed = None;
        let mut seen: Vec<[u8; BUTTON_BYTES]> = Vec::new();
        let mut waiting = Instant::now();
        while found.is_none() {
            if skip.load(Ordering::SeqCst) {
                break;
            }
            // Quiet for a while is not a failure: the pass is read off a person's hands.
            let Some(packet) = device.receive(Duration::from_millis(100)) else {
                if waiting.elapsed() > Duration::from_secs(90) {
                    println!("nothing for 90s — Type Enter then to skip, or press it now.");
                    waiting = Instant::now();
                }
                continue;
            };
            let Some(now) = deckard_mk1::reports::buttons_raw(&packet.data) else {
                continue;
            };
            if !seen.contains(&now) {
                seen.push(now);
                if seen.len() > 8 {
                    seen.remove(0);
                }
            }
            if trace {
                eprintln!("  {now:02x?}");
            }
            for byte in 0..BUTTON_BYTES {
                // A bit that is newly set, and one no earlier control claimed: the same press
                // reaching two reports (or a lingering one) must not answer for the next.
                let free = (0..8).filter(|k| !assigned[byte * 8 + k]).fold(0u8, |m, k| m | 1 << k);
                let new = now[byte] & !held[byte] & !AT_REST[byte];
                if new & free != 0 {
                    found = Some((byte, (new & free).trailing_zeros() as usize, new & free));
                } else if new != 0 {
                    // The bit moved, so the control *is* there — but an earlier one answered with
                    // it. That is worth saying out loud: it means the two share a bit, or the pass
                    // credited the wrong control.
                    claimed = Some((byte, new.trailing_zeros() as usize));
                }
            }
            held = now;
        }

        match found {
            Some((byte, shift, mask)) => {
                println!("payload byte {byte} (byte {} of the report as NI numbers it), shift {shift}, mask {mask:#04x}", byte + 2);
                writeln!(file, "{byte}\t{shift}\t{}", control.label).ok();
                assigned[byte * 8 + shift] = true;
                // Let go before the next prompt, or its release reads as the next press.
                let end = Instant::now() + Duration::from_secs(8);
                while Instant::now() < end {
                    let Some(packet) = device.receive(Duration::from_millis(100)) else {
                        continue;
                    };
                    let Some(now) = deckard_mk1::reports::buttons_raw(&packet.data) else {
                        continue;
                    };
                    held = now;
                    if now[byte] & mask == 0 {
                        break;
                    }
                }
            }
            None => {
                match claimed {
                    Some((byte, shift)) => {
                        println!("skipped — byte {byte} bit {shift} moved, and it is already taken");
                    }
                    None if seen.is_empty() => println!("skipped — the unit said nothing at all"),
                    None => {
                        println!("skipped — it said {:02x?}", seen.last().unwrap_or(&held));
                    }
                }
                writeln!(file, "-\t-\t{}", control.label).ok();
                // Let go of whatever was pressed: its release would answer the next prompt.
                std::thread::sleep(Duration::from_millis(800));
                device.drain();
                held = [0u8; BUTTON_BYTES];
            }
        }
        file.flush().ok();
    }
    println!("wrote {out}");
}
