//! Learn which byte pair of the MK1's `0x02` report each encoder moves: it names a knob, you
//! turn it a little, it records the pair. Run it yourself (it prompts):
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-encoders
//! ```
//!
//! Turn each knob when asked — these are smooth, endless encoders with **no detents**, so any
//! small movement counts; **type Enter then** to skip one that answers nothing. `from` (1..)
//! resumes at that knob, appending to the file:
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-encoders -- 5
//! ```
//!
//! Writes the map to `$MK1_ENCODERS_OUT` (default `./mk1-encoders.txt`): one `pair name` per
//! line, plus the pair's bytes as they came, so both the position and the encoding are recorded
//! rather than inferred. `MK1_ENCODERS_TRACE=1` prints every `0x02` report that moved at all.
//!
//! The knobs are the scripts' `ENCODER_*` names for the MK1 — `HardwareControllerBase.lua`
//! registers twelve of them, and VOLUME is the one already known: it moves pair 8.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The MK1's encoders, from `deckard_mk1::panel` — the eight above the screens and the master
/// three. The scripts register a twelfth, `ENCODER_LEVEL`, which this panel does not have.
use deckard_mk1::panel::ENCODERS;

/// The knob report's body: sixteen two-byte pairs, the last byte spare.
const PAIRS: usize = 16;

fn main() {
    let first = std::env::args().nth(1);
    if first.as_deref() == Some("watch") {
        // `watch [pair]`: turn a knob and see what its pair does. This settles the two things a
        // learning pass cannot: byte order, and whether the pair carries a movement (a delta), a
        // free-running counter (movement = difference), or two fields. Turn it slowly: with no
        // detents the step tracks speed, so a slow half-turn gives the smallest, clearest steps.
        let only: Option<usize> = std::env::args().nth(2).and_then(|a| a.parse().ok());
        watch(only);
        return;
    }
    let out = std::env::var("MK1_ENCODERS_OUT").unwrap_or_else(|_| "mk1-encoders.txt".into());
    let from: usize = first.and_then(|a| a.parse().ok()).unwrap_or(1);
    let trace = std::env::var("MK1_ENCODERS_TRACE").is_ok();
    let mut assigned = [false; PAIRS];
    let mut done: Vec<String> = Vec::new();
    if from > 1 {
        for line in std::fs::read_to_string(&out).unwrap_or_default().lines() {
            let mut parts = line.split('\t');
            let pair = parts.next().unwrap_or("-");
            let name = parts.nth(1).unwrap_or("");
            if let Ok(pair) = pair.parse::<usize>()
                && pair < PAIRS
            {
                assigned[pair] = true;
            }
            done.push(name.to_string());
        }
    }
    // Append to whatever is already there unless asked otherwise. An index resume is not a
    // request to throw the earlier answers away, and keying truncation off `from == 1` silently
    // did exactly that: one `-- 1` cost a whole pass.
    let fresh = std::env::var("MK1_ENCODERS_FRESH").is_ok();
    let mut file = match std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&out) {
        Ok(file) => file,
        Err(what) => {
            eprintln!("{out}: {what}");
            return;
        }
    };

    // A knob that answers nothing must not hold the pass up, and the terminal is the only input
    // that isn't the panel: any line there is a skip.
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

    println!("Turn each knob a little when asked (they are smooth, with no clicks). Type Enter then to skip one.");
    let mut previous: Option<Vec<u8>> = None;
    for (i, name) in ENCODERS.iter().enumerate().skip(from - 1) {
        if done.iter().any(|d| d == name) {
            continue;
        }
        skip.store(false, Ordering::SeqCst);
        print!("[{}/{}] {name} … ", i + 1, ENCODERS.len());
        std::io::stdout().flush().ok();
        let spoken = name.to_lowercase();
        let _ = std::process::Command::new("say").arg(&spoken).spawn();

        let mut found = None;
        let mut waiting = Instant::now();
        while found.is_none() {
            if skip.load(Ordering::SeqCst) {
                break;
            }
            let Some(packet) = device.receive(Duration::from_millis(100)) else {
                if waiting.elapsed() > Duration::from_secs(90) {
                    println!("nothing for 90s — type Enter then to skip, or turn it now.");
                    waiting = Instant::now();
                }
                continue;
            };
            let deckard_mk1::reports::Report::Knobs(body) =
                deckard_mk1::reports::classify(&packet.data).unwrap_or(deckard_mk1::reports::Report::Other(&[]))
            else {
                continue;
            };
            let Some(before) = previous.as_ref().filter(|before| before.len() == body.len()) else {
                previous = Some(body.to_vec());
                continue;
            };
            for pair in 0..PAIRS.min(body.len() / 2) {
                let now = [body[pair * 2], body[pair * 2 + 1]];
                let was = [before[pair * 2], before[pair * 2 + 1]];
                if now == was || assigned[pair] || now == [0, 0] {
                    continue;
                }
                if trace {
                    eprintln!("  pair {pair} {was:02x?} → {now:02x?}");
                }
                found = Some((pair, now));
                break;
            }
            previous = Some(body.to_vec());
        }

        match found {
            Some((pair, bytes)) => {
                println!("pair {pair} (bytes {} and {}), {bytes:02x?}", pair * 2 + 1, pair * 2 + 2);
                writeln!(file, "{pair}\t{name}\t{bytes:02x?}").ok();
                assigned[pair] = true;
            }
            None => {
                println!("skipped");
                writeln!(file, "-\t{name}\t-").ok();
            }
        }
        file.flush().ok();
        // A turn can deliver a burst: start the next prompt from what the unit is saying now.
        device.drain();
        previous = None;
    }
    println!("wrote {out}");
}

/// The two bytes of a position, in report order, for printing.
fn now_hex(position: &u16) -> [u8; 2] {
    let bytes = position.to_le_bytes();
    [bytes[0], bytes[1]]
}

/// Print every change of a knob's pair: its little-endian position and how far it moved.
fn watch(only: Option<usize>) {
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
    match only {
        Some(pair) => {
            println!("turn the knob on pair {pair} ({}); Ctrl-C to stop", deckard_mk1::encoders::label(pair).unwrap_or("unmapped"))
        }
        None => println!("turn any knob; every pair that moves is printed. Ctrl-C to stop"),
    }
    let mut previous: Option<Vec<u8>> = None;
    let mut total = [0i64; 16];
    // What a revolution measures needs a machine, not an eye: the smallest and largest position
    // seen, the travel each way, and how often the value turned round — which tells a free counter
    // (it wraps once) from a value that saturates (it reverses without wrapping).
    let mut span: Option<(u16, u16)> = None;
    let mut travel = [0i64; 16];
    let mut reversals = [0u32; 16];
    let mut last_sign = [0i8; 16];
    let mut quiet = Instant::now();
    loop {
        if quiet.elapsed() > Duration::from_secs(3) {
            for pair in 0..16 {
                if travel[pair] == 0 {
                    continue;
                }
                let span =
                    span.map_or_else(String::new, |(low, high)| format!(" span {low}..{high} ({} wide)", u32::from(high) - u32::from(low)));
                println!(
                    "-- pair {pair:2} {:<9} travel {} units, reversals {}{span}",
                    deckard_mk1::encoders::label(pair).unwrap_or("-"),
                    travel[pair],
                    reversals[pair],
                );
            }
            quiet = Instant::now();
        }
        let Some(packet) = device.receive(Duration::from_millis(200)) else { continue };
        let Some(body) = deckard_mk1::encoders::body(&packet.data) else { continue };
        let Some(before) = previous.as_ref().filter(|before| before.len() == body.len()) else {
            previous = Some(body.to_vec());
            continue;
        };
        for pair in 0..body.len() / 2 {
            if only.is_some_and(|only| only != pair) {
                continue;
            }
            let now_bytes = [body[pair * 2], body[pair * 2 + 1]];
            let was = [before[pair * 2], before[pair * 2 + 1]];
            if now_bytes == was {
                continue;
            }
            // Little-endian is the verified reading; the movement is the difference between two
            // positions, which is what a decoder consumes.
            let Some(now) = deckard_mk1::encoders::position(body, pair) else { continue };
            let Some(before) = deckard_mk1::encoders::position(before, pair) else { continue };
            // The 16-bit difference is for the log here; the click itself is the digit's difference.
            let movement = now.wrapping_sub(before) as i16;
            total[pair] += i64::from(movement);
            travel[pair] += i64::from(movement).abs();
            let sign = movement.signum() as i8;
            if sign != 0 && last_sign[pair] != 0 && sign != last_sign[pair] {
                reversals[pair] += 1;
            }
            if sign != 0 {
                last_sign[pair] = sign;
            }
            span = Some(match span {
                Some((low, high)) => (low.min(now), high.max(now)),
                None => (now, now),
            });
            quiet = Instant::now();
            println!(
                "pair {pair:2} {:<9} {was:02x?} -> {now_bytes:02x?}  position {now:5}  movement {:+6}  total {:+}",
                deckard_mk1::encoders::label(pair).unwrap_or("-"),
                movement,
                total[pair],
                now_bytes = now_hex(&now),
            );
        }
        previous = Some(body.to_vec());
    }
}
