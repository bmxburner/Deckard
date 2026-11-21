//! Learn which LED byte lights which control on the MK1: it lights **one byte**, you press the
//! control that lit, and it records the pair. Run it yourself (it prompts):
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-leds
//! ```
//!
//! Press the control that is lit, then let go — or **type Enter** to skip a byte that lights
//! nothing (there are a few: the panel has 60 lights in the 62 bytes of its two banks, one of which
//! is the screens' backlight). A number argument resumes at that slot, appending to the file.
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-leds -- 20
//! cargo run -p deckard-mk1 --example mk1-leds -- --list    # the slots, no hardware
//! ```
//!
//! Writes one `bank<TAB>byte<TAB>led-name<TAB>panel-label` line per slot to `$MK1_LEDS_OUT`
//! (default `./mk1-leds.txt`), and prints the map again at the end as a `leds::SLOTS` block, so
//! closing the loop is a paste and not a transcription. `MK1_LEDS_FRESH=1` starts over;
//! `MK1_LEDS_SWEEP=1` re-lights every learned slot at the end for one look at the whole map.
//!
//! **Why the panel and not a file.** NI keeps this table in its driver: the Controller Editor's
//! `.ncs` is a MIDI map (`<button id="Browse"><controller>87</controller>`), not a light layout, so
//! there is nothing to read it out of. What the bench has is four of them, and five files that all
//! disagree about the rest — so the unit is asked.

use deckard_mk1::{controls, device, leds, pads};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// One addressable light on the panel.
type Slot = (leds::Bank, usize);

/// Every byte an LED can be: bank A's 31, then bank B's 29. Bank B's 30th byte is the screens'
/// backlight, which is not a light and must not be swept — zero would blind both displays.
fn slots() -> Vec<Slot> {
    let mut out: Vec<Slot> = (0..leds::LEDS).map(|index| (leds::Bank::A, index)).collect();
    out.extend((0..leds::LEDS - 1).filter(|index| *index != leds::BACKLIGHT).map(|index| (leds::Bank::B, index)));
    out
}

/// What a press answered.
enum Answer {
    Button(&'static str),
    Pad(u8),
}

impl Answer {
    /// The light's name, as the scripts name it, and the panel's own words for the control.
    fn describe(&self) -> (&'static str, String) {
        match self {
            Answer::Button(label) => (controls::led_name(label).unwrap_or(""), (*label).to_string()),
            Answer::Pad(pad) => (pads::led_name(*pad).unwrap_or(""), format!("pad {pad}")),
        }
    }
}

fn main() {
    let args = std::env::args().skip(1);
    let mut from: usize = 1;
    let mut list = false;
    let mut sweep = std::env::var("MK1_LEDS_SWEEP").is_ok();
    for a in args {
        match a.as_str() {
            "--list" => list = true,
            "--sweep" => sweep = true,
            other => from = other.parse().unwrap_or(1),
        }
    }
    let all = slots();
    if list {
        for (index, (bank, byte)) in all.iter().enumerate() {
            println!("{:3} {bank:?} byte {byte}", index + 1);
        }
        println!("{} lights: bank A's 31 and bank B's 29 (its 30th byte is the backlight)", all.len());
        return;
    }

    let out = std::env::var("MK1_LEDS_OUT").unwrap_or_else(|_| "mk1-leds.txt".into());
    let fresh = std::env::var("MK1_LEDS_FRESH").is_ok();
    // Read what an earlier run learned: a resume must not throw earlier answers away, and keying
    // truncation off `from == 1` silently did exactly that in the encoder pass.
    let learned: Vec<(leds::Bank, usize, String, String)> = std::fs::read_to_string(&out)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let bank = match parts.next()? {
                "A" => leds::Bank::A,
                "B" => leds::Bank::B,
                _ => return None,
            };
            let byte = parts.next()?.parse().ok()?;
            let name = parts.next()?.to_string();
            let label = parts.next().unwrap_or("-").to_string();
            Some((bank, byte, name, label))
        })
        .collect();
    let mut file = match std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&out) {
        Ok(file) => file,
        Err(what) => {
            eprintln!("{out}: {what}");
            return;
        }
    };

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

    let mut device = match device::Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            return;
        }
    };
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports().ok();

    println!("It lights one byte at a time. Press the control that is lit, then let go.");
    println!("Type Enter to skip the slot being asked — a byte that lights nothing is a finding too.");

    let mut decoder = controls::Decoder::new();
    let mut pressure = [0u16; 16];
    let mut found: Vec<(leds::Bank, usize, String, String)> = learned;
    for (index, (bank, byte)) in all.iter().enumerate().skip(from.saturating_sub(1)) {
        if !fresh && found.iter().any(|(b, i, _, _)| b == bank && i == byte) {
            continue;
        }
        // Nothing may be held while a slot is asked about: a press left over from the last slot
        // would answer this one, which is exactly how the button pass first lost its place.
        at_rest(&mut device, &mut decoder, &mut pressure);
        skip.store(false, Ordering::SeqCst);
        if let Err(what) = light(&device, *bank, *byte) {
            eprintln!("{what}");
            break;
        }
        print!("[{}/{}] bank {bank:?} byte {byte:>2} — which control is lit? ", index + 1, all.len());
        std::io::stdout().flush().ok();

        let answer = wait_for_press(&mut device, &mut decoder, &mut pressure, &skip);
        // Dark again, so the next slot's light is the only thing on the panel.
        let _ = device.send_leds(&leds::Leds::new());
        match answer {
            Some(answer) => {
                let (name, label) = answer.describe();
                if name.is_empty() {
                    println!("{label} has no light name — skipped");
                    continue;
                }
                let side = if *bank == leds::Bank::A { "A" } else { "B" };
                println!("{name} ({label})");
                writeln!(file, "{side}\t{byte}\t{name}\t{label}").ok();
                file.flush().ok();
                found.push((*bank, *byte, name.to_string(), label));
            }
            None => println!("skipped"),
        }
    }

    if sweep && !found.is_empty() {
        println!("\nThe map, one light at a time:");
        for (bank, byte, name, label) in &found {
            if let Err(what) = light(&device, *bank, *byte) {
                eprintln!("{what}");
                break;
            }
            println!("  {name} ({label})");
            std::thread::sleep(Duration::from_millis(350));
            let _ = device.send_leds(&leds::Leds::new());
            std::thread::sleep(Duration::from_millis(120));
        }
    }

    // Whatever happened, nothing stays lit.
    if let Err(what) = device.send_leds(&leds::Leds::new()) {
        eprintln!("the lights would not go out: {what}");
    }
    if found.is_empty() {
        println!("\nNothing learned; {out} is empty.");
        return;
    }

    println!("\nDuplicate lights, if any — two bytes for one control:");
    let mut seen: Vec<&String> = Vec::new();
    for (_, _, name, _) in &found {
        if seen.contains(&name) {
            println!("  {name} is claimed twice");
        }
        seen.push(name);
    }
    let mut sorted = found.clone();
    sorted.sort_by_key(|(bank, byte, _, _)| (*bank == leds::Bank::B, *byte));
    println!("\nPaste into `crates/mk1/src/leds.rs`:\n\npub const SLOTS: &[Slot] = &[");
    for (bank, byte, name, _) in sorted {
        println!("    Slot {{ bank: Bank::{bank:?}, index: {byte}, name: \"{name}\" }},");
    }
    println!("];");
    println!("\nwrote {out}");
}

/// Light one byte of one bank, everything else dark, backlight untouched.
fn light(device: &device::Device, bank: leds::Bank, byte: usize) -> Result<(), String> {
    let mut state = leds::Leds::new();
    if !state.set(bank, byte, leds::ON) {
        return Ok(());
    }
    device.send_leds(&state)
}

/// Wait until nothing on the panel is pressed, so the next answer is the next press.
fn at_rest(device: &mut device::Device, decoder: &mut controls::Decoder, pressure: &mut [u16; 16]) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let Some(packet) = device.receive(Duration::from_millis(50)) else { continue };
        let mut down = Vec::new();
        observe(&packet, decoder, pressure, &mut down);
        if down.is_empty() && pressure.iter().all(|p| *p < pads::TOUCH) && device.receive(Duration::from_millis(30)).is_none() {
            return;
        }
    }
}

/// The next press: a button going down, or a pad crossing [`pads::TOUCH`].
fn wait_for_press(
    device: &mut device::Device,
    decoder: &mut controls::Decoder,
    pressure: &mut [u16; 16],
    skip: &AtomicBool,
) -> Option<Answer> {
    let mut waited = Instant::now();
    while !skip.load(Ordering::SeqCst) {
        let Some(packet) = device.receive(Duration::from_millis(100)) else {
            if waited.elapsed() > Duration::from_secs(90) {
                println!("\n  nothing for 90s — type Enter to skip, or press it now. ");
                print!("  which control is lit? ");
                std::io::stdout().flush().ok();
                waited = Instant::now();
            }
            continue;
        };
        let mut down = Vec::new();
        if let Some(pad) = observe(&packet, decoder, pressure, &mut down) {
            return Some(Answer::Pad(pad));
        }
        if let Some(label) = down.first() {
            return Some(Answer::Button(label));
        }
    }
    None
}

/// Feed one packet to both decoders; the answer is the pad that crossed [`pads::TOUCH`], and the
/// buttons that went down are added to `down`.
fn observe(packet: &device::Packet, decoder: &mut controls::Decoder, pressure: &mut [u16; 16], down: &mut Vec<&'static str>) -> Option<u8> {
    if packet.endpoint == device::EP_PADS {
        let now = pads::state(&packet.data);
        let mut hit = None;
        for (position, value) in now.iter().enumerate() {
            if *value >= pads::TOUCH && pressure[position] < pads::TOUCH {
                hit = Some(pads::PAD_OF_POSITION[position]);
            }
        }
        *pressure = now;
        return hit;
    }
    let state = deckard_mk1::reports::buttons(&packet.data)?;
    let mut events = Vec::new();
    decoder.decode(&state, &mut events);
    down.extend(events.into_iter().filter_map(|event| match event {
        controls::Event::Down(label) => Some(label),
        controls::Event::Up(_) => None,
    }));
    None
}
