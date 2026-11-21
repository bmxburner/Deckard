//! Put a pattern on the MK1's two displays: the test that settles their level polarity and how
//! three pixels pack into two bytes.
//!
//! ```text
//! cargo run -p deckard-mk1 --example mk1-screen            # bars left, dark right
//! cargo run -p deckard-mk1 --example mk1-screen -- white   # both panels filled white
//! cargo run -p deckard-mk1 --example mk1-screen -- black   # both panels filled black
//! cargo run -p deckard-mk1 --example mk1-screen -- lines   # one-pixel lines, phase 0 and 2
//! ```
//!
//! The panels keep whatever was last written, so this leaves them showing the pattern: run it
//! again with `black` (or `white`) to clear them once the answers are in.

use deckard_mk1::device::Device;
use deckard_mk1::screens;
use std::time::Duration;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "bars".into());

    let mut device = match Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            std::process::exit(1);
        }
    };
    println!("opened; configuration {:?}", device.configuration());
    // The readers must run during every write; `open` has them, and this makes sure the unit is
    // not holding a stale transfer.
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    device.start_reports().ok();

    for (display, name) in [(screens::LEFT, "left"), (screens::RIGHT, "right")] {
        let mut sent = 0;
        for (payload, settle) in screens::INIT {
            if let Err(what) = device.send_display(&screens::command(display, payload)) {
                eprintln!("{name} init stopped after {sent}: {what}");
                std::process::exit(1);
            }
            sent += 1;
            if *settle > 0 {
                std::thread::sleep(Duration::from_millis(*settle));
            }
        }
        println!("{name}: init sent, {sent} transfers");
    }

    let (left, right) = match mode.as_str() {
        // Named by what the panel shows, which is what the levels mean: LIGHT (31) is its lit
        // state and a fill of DARK (0) is its paper, the dark one.
        "white" => (screens::fill(screens::LIGHT), screens::fill(screens::LIGHT)),
        "black" => (screens::fill(screens::DARK), screens::fill(screens::DARK)),
        "lines" => (screens::lines(0), screens::lines(2)),
        _ => (screens::pattern(), screens::fill(screens::DARK)),
    };
    for (display, pixels, name) in [(screens::LEFT, &left, "left"), (screens::RIGHT, &right, "right")] {
        let transfers = screens::frame(display, pixels);
        for transfer in &transfers {
            if let Err(what) = device.send_display(transfer) {
                eprintln!("{name} frame stopped: {what}");
                std::process::exit(1);
            }
        }
        println!("{name}: frame sent, {} transfers", transfers.len());
    }

    match mode.as_str() {
        "lines" => {
            println!("\nLook at the panels. Both show one-pixel lines every three pixels:");
            println!("  left has the first pixel of each group lit, right the last.");
            println!("  If the lines are the same width but offset, single pixels are addressable.");
        }
        _ => {
            println!("\nLook at the panels. The pattern run asks three things:");
            println!("  1. Bars, or one flat field? (bars mean the 502-byte chunking is right)");
            println!("  2. How wide are the lit bars — one pixel, or three?");
            println!("  3. Left and right the same, or inverted?");
        }
    }
}
