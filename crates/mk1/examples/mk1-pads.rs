//! Learn the pads' scan order: press each pad in turn, and the tool writes the map.
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-pads            # pads 1 to 16
//! cargo run -p deckard-mk1 --example mk1-pads -- 4       # the first four only
//! PAD_TRACE=1 cargo run -p deckard-mk1 --example mk1-pads # and every transfer, as it arrives
//! ```
//!
//! The `0x84` endpoint reports the pads in a **scan order**, not in pad order: a press on pad
//! 13 came back at position 0 in the earlier probe, so the position nibble names a slot in the
//! scan rather than a pad. Nothing in the protocol says which slot is which pad — only the panel
//! does, one press at a time. This walks pads 1 to 16 in Maschine's own order (bottom row left to
//! right, then up), waits for each press to arrive and to be released, and prints the arrays
//! `crates/mk1` needs.
//!
//! **A press has to be an edge.** A hit decays across several transfers and the release can carry
//! its own burst, so a press only counts after the panel has been quiet for [`QUIET`], and never
//! counts twice for the slot the previous pad answered with. `PAD_TRACE=1` prints every transfer,
//! which is what to read if a pad answers for two.
//!
//! It leaves the unit as it found it: no lights are touched, and the screens keep whatever they
//! are showing.

use deckard_mk1::device::{Device, EP_PADS};
use deckard_mk1::pads::{self, PAD_OF_POSITION, Pad};
use std::time::{Duration, Instant};

/// A press has to be this hard to count, so the pads' resting noise and a palm on the panel do
/// not answer for a deliberate hit.
const PRESSED: u16 = 40;

/// How long the panel has to report nothing before a press is taken as a fresh one: a hit decays
/// over several transfers and a release can spike, and both would otherwise answer for the pad
/// after the one actually pressed.
const QUIET: Duration = Duration::from_millis(300);

/// How long a single pad may take before the tool gives up on it and moves on.
const PATIENCE: Duration = Duration::from_secs(20);

fn main() {
    let count: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(16);
    let trace = std::env::var_os("PAD_TRACE").is_some();

    let mut device = match Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            std::process::exit(1);
        }
    };
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports().ok();

    println!("{count} presses, in Maschine's order: pad 1 is the bottom row's left, then along the");
    println!("row, then up. Each is confirmed as it lands; nothing needs pressing twice.");
    if trace {
        println!("PAD_TRACE: printing every transfer.");
    }
    println!();

    let mut slots: Vec<Option<(usize, u8)>> = vec![None; 16];
    let (mut quiet_since, mut previous) = (Instant::now(), None);
    for pad in 1..=count.min(16) {
        let Some((entry, position, pressure)) = wait_for_press(&mut device, pad, quiet_since, previous, trace) else {
            println!("\npad {pad}: nothing in {}s, skipping", PATIENCE.as_secs());
            continue;
        };
        if let Some((e, p)) = slots[pad - 1].replace((entry, position)) {
            println!("\npad {pad}: entry {entry}, position {position} — it answered entry {e}, position {p} before");
        } else {
            println!("entry {entry}, position {position} at {pressure}");
        }
        previous = Some((entry, position));
        quiet_since = wait_for_quiet(&mut device, trace);
    }

    report(&slots[..count.min(16)]);
}

/// The hardest entry in a transfer once something is pressed, given the panel has been quiet.
fn wait_for_press(
    device: &mut Device,
    pad: usize,
    quiet_since: Instant,
    previous: Option<(usize, u8)>,
    trace: bool,
) -> Option<(usize, u8, u16)> {
    print!("press pad {pad}… ");
    use std::io::Write;
    std::io::stdout().flush().ok();
    let deadline = Instant::now() + PATIENCE;
    let mut quiet_since = quiet_since;
    while Instant::now() < deadline {
        let Some(packet) = device.receive(Duration::from_millis(200)) else { continue };
        if packet.endpoint != EP_PADS {
            continue;
        }
        let scan = pads::scan(&packet.data);
        let down: Vec<&Pad> = scan.iter().filter(|pad| pad.pressure >= PRESSED).collect();
        if trace {
            let at = quiet_since.elapsed().as_millis();
            let what: Vec<String> = down.iter().map(|p| format!("{}@{}", p.position, p.pressure)).collect();
            println!("\n  trace: quiet {}ms, {} entries over threshold: {}", at, down.len(), what.join(" "));
        }
        if down.is_empty() {
            continue;
        }
        // A press that follows nothing quiet is the tail of the last one, or its release.
        if quiet_since.elapsed() < QUIET {
            continue;
        }
        quiet_since = Instant::now();
        let Some((entry, strongest)) =
            scan.iter().enumerate().max_by_key(|(_, entry)| entry.pressure).filter(|(_, entry)| entry.pressure >= PRESSED)
        else {
            continue;
        };
        // The slot the previous pad answered with cannot answer for this one: that is the same
        // finger still coming up.
        if previous == Some((entry, strongest.position)) {
            println!("\n  (that is pad {}'s slot again, waiting for a different one)", pad - 1);
            continue;
        }
        return Some((entry, strongest.position, strongest.pressure));
    }
    None
}

/// Watch until nothing has been over the threshold for [`QUIET`], and return when that was.
fn wait_for_quiet(device: &mut Device, trace: bool) -> Instant {
    let mut last_press = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let Some(packet) = device.receive(Duration::from_millis(100)) else { continue };
        if packet.endpoint != EP_PADS {
            continue;
        }
        let scan = pads::scan(&packet.data);
        if scan.iter().any(|pad| pad.pressure >= PRESSED) {
            last_press = Instant::now();
            if trace {
                let what: Vec<String> =
                    scan.iter().filter(|p| p.pressure >= PRESSED).map(|p| format!("{}@{}", p.position, p.pressure)).collect();
                println!("  settling: {}", what.join(" "));
            }
        }
        if last_press.elapsed() >= QUIET {
            return last_press;
        }
    }
    Instant::now()
}

fn report(slots: &[Option<(usize, u8)>]) {
    let found: Vec<bool> = slots.iter().map(Option::is_some).collect();
    println!();
    if found.iter().all(|f| !f) {
        println!("No pad answered. Is the unit the one plugged in, and is something else reading it?");
        return;
    }
    if found.iter().any(|f| !f) {
        let missing: Vec<String> = (1..=slots.len()).filter(|p| !found[p - 1]).map(|p| p.to_string()).collect();
        println!("pads with no answer: {}", missing.join(", "));
    }

    let cell = |f: fn((usize, u8)) -> String| -> Vec<String> { slots.iter().map(|slot| slot.map_or_else(|| "?".into(), f)).collect() };
    let positions = cell(|(_, position)| position.to_string());
    let entries = cell(|(entry, _)| entry.to_string());
    println!("positions, pads 1-{}: [{}]", slots.len(), positions.join(", "));
    println!("entries,   pads 1-{}: [{}]", slots.len(), entries.join(", "));

    // A press lands in the transfer's second copy, at the entry whose index is its position.
    if slots.iter().all(|slot| slot.is_some_and(|(entry, position)| entry == usize::from(position) + 16)) {
        println!("\nEvery press is in the second copy at its own position: the two copies are redundant.");
    }

    let differs: Vec<String> = slots
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| {
            let (_, position) = (*slot)?;
            let known = PAD_OF_POSITION.get(usize::from(position)).copied();
            (known != Some(index as u8 + 1))
                .then(|| format!("pad {} is position {position}, not {}", index + 1, known.map_or("?".into(), |p| p.to_string())))
        })
        .collect();
    if differs.is_empty() {
        println!("Every pad matches `pads::PAD_OF_POSITION`: the driver's map is right.");
    } else {
        println!("\nThe driver's map disagrees: {}", differs.join("; "));
    }
}
