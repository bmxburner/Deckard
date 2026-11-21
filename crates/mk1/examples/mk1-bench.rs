//! A bench run against the unit: open it, start its reporting, light three lights, listen,
//! then put everything back.
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-bench            # 5 seconds of listening
//! cargo run -p deckard-mk1 --example mk1-bench -- 10      # ten
//! ```
//!
//! Reversible by design: it lights REC, PLAY and GROUP A at the dim level the panel shows
//! clearly, keeps the screens' backlight at its boot value, and ends with every light off.

use deckard_mk1::device::{Device, EP_IN, EP_PADS, Packet};
use deckard_mk1::leds::{Bank, DIM, Leds};
use deckard_mk1::pads;
use deckard_mk1::reports::{self, Report};
use std::time::{Duration, Instant};

/// The three lights the measured doc places: REC and PLAY on bank A, GROUP A on bank B.
const REC: usize = 28;
const PLAY: usize = 29;
const GROUP_A: usize = 9;

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(5);

    println!("Opening the MK1 (0x17cc:0x0808). No other program may hold it.");
    let mut device = match Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            std::process::exit(1);
        }
    };
    println!("opened; configuration {:?}, readers running on 0x81 and 0x84", device.configuration());

    // Whatever happens below, the panel goes back to dark with its backlight at boot level.
    // The first version of this only restored on success, and a stalled bank write left three
    // lights on the unit.
    let outcome = run(&mut device, seconds);
    restore(&device);
    if let Err(what) = outcome {
        eprintln!("\n{what}");
        std::process::exit(1);
    }
}

/// Light three lights, listen for `seconds`, and report what came back — then clean up.
fn run(device: &mut Device, seconds: u64) -> Result<(), String> {
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports()?;
    match device.receive(Duration::from_millis(500)) {
        Some(packet) => println!("start_reports answered on 0x{:02x} with {}", packet.endpoint, hex(&packet.data)),
        None => println!("start_reports: nothing came back in 500ms"),
    }

    let mut leds = Leds::new();
    // The three lights the measured doc places: REC and PLAY on bank A, GROUP A on bank B.
    assert!(leds.set(Bank::A, REC, DIM), "REC is an LED");
    assert!(leds.set(Bank::A, PLAY, DIM), "PLAY is an LED");
    assert!(leds.set(Bank::B, GROUP_A, DIM), "GROUP A is an LED");
    println!("lighting REC + PLAY (bank A) and GROUP A (bank B) at {DIM:02x}; the screens' backlight stays {}", leds.backlight());
    device.send_leds(&leds)?;

    println!("\nNow press some controls — PLAY, a group, a pad, turn the VOLUME knob — for {seconds}s.\n");
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut seen = 0usize;
    while Instant::now() < end {
        if let Some(packet) = device.receive(Duration::from_millis(100)) {
            seen += 1;
            describe(&packet);
        }
    }
    if seen == 0 {
        println!("(no reports: the unit sends only when something happens)");
    }
    Ok(())
}

/// Every light off, the screens still lit: what the unit looked like before the run.
fn restore(device: &Device) {
    match device.send_leds(&Leds::new()) {
        Ok(()) => println!("every light off; the screens' backlight is at {}", Leds::new().backlight()),
        Err(what) => eprintln!("could not clear the lights: {what}"),
    }
}

fn describe(packet: &Packet) {
    let at = match packet.endpoint {
        EP_IN => "0x81",
        EP_PADS => "0x84",
        other => return println!("0x{other:02x} {}", hex(&packet.data)),
    };
    if packet.endpoint == EP_PADS {
        // No report id on this endpoint: the transfer is the pad state itself.
        let scan = pads::scan(&packet.data);
        let pressed: Vec<String> =
            scan.iter().filter(|pad| pad.pressure > 0).map(|pad| format!("pos {} = {}", pad.position, pad.pressure)).collect();
        if pressed.is_empty() {
            println!("{at} pads     {} entries, nothing pressed", scan.len());
        } else {
            println!("{at} pads     {}", pressed.join(", "));
        }
        return;
    }
    match reports::classify(&packet.data) {
        Some(Report::Buttons(body)) => {
            println!("{at} buttons  {}", hex(body));
            if let Some(state) = reports::buttons(&packet.data) {
                println!(
                    "         byte 6 = {:02x} (PLAY 0x42, NOTE REPEAT 0x41), byte 4 = {:02x} (GROUP A 0x80)",
                    state[reports::BYTE_PLAY],
                    state[reports::BYTE_GROUP]
                );
            }
        }
        Some(Report::Knobs(body)) => println!("{at} knobs    {} bytes: {}", body.len(), hex(body)),
        Some(Report::Other(body)) => println!("{at} other    {} bytes: {}", body.len(), hex(&body[..body.len().min(16)])),
        None => {}
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}
