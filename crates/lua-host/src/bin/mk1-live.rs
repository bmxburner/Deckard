//! mk1-live: an MK1 and its controller scripts, joined — buttons, pads and knobs in, the page on
//! both displays and the lights out.
//!
//! Usage: mk1-live <scripts-dir> [--res DIR] [--sheet PATH] [--controller M1] [--project F.mxprj]
//!                        [--knobs NAME:SECTION:TEXT,…] [--pages NAME,…] [--page N]
//!                        [--paper black|white] [--ink] [--seconds N] [--quiet]
//!
//! Everything it needs is decoded — this is the tool that proves the join on the unit rather than
//! one more probe. What it does, once per loop:
//!
//! 1. reads a packet from `0x81` (buttons, knobs) or `0x84` (pads) and hands the scripts the calls
//!    the app would make, printing what it sent so a wrong name shows up as a name;
//! 2. renders the active page at 510 × 64 and sends it to both ST7529s **when the bytes change**;
//! 3. lights the LEDs whose slot is measured ([`deckard_mk1::leds::SLOTS`]), and says how many that
//!    is at boot rather than leaving a mostly dark panel unexplained.
//!
//! It stops on Enter (or after `--seconds N`), and turns every light off on the way out. Ctrl-C
//! kills it where it stands, which leaves the last frame on the glass and any lit LED lit — the
//! display's own init is what a fresh run redoes.

use deckard_lua_host::state::ControlRequest;
use deckard_lua_host::{Host, Scripts, State, mk1_live};
use deckard_mk1::{device, leds, screens};
use deckard_nwl::draw::{BLACK, Look, WHITE};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the page and the lights are looked at, when nothing else is happening.
const REFRESH: Duration = Duration::from_millis(120);

fn main() {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut res: Option<PathBuf> = None;
    let mut sheet: Option<String> = None;
    let mut controller = "M1".to_string();
    let mut project = None;
    let mut knobs: Option<String> = None;
    let mut pages: Option<String> = None;
    let mut page: usize = 0;
    let mut paper = WHITE;
    let mut paper_lit = true;
    let mut seconds: u64 = 0;
    let mut quiet = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--res" => res = Some(PathBuf::from(args.next().expect("--res DIR"))),
            "--sheet" => sheet = Some(args.next().expect("--sheet PATH")),
            "--controller" => controller = args.next().expect("--controller NAME"),
            "--project" => project = Some(PathBuf::from(args.next().expect("--project FILE"))),
            "--knobs" => knobs = Some(args.next().expect("--knobs NAME:SECTION:TEXT,…")),
            "--pages" => pages = Some(args.next().expect("--pages NAME,…")),
            "--page" => page = args.next().and_then(|s| s.parse().ok()).expect("--page N"),
            // The MK1's pages are drawn for a light field; `--ink` is for a unit that proves
            // otherwise, and `--paper black` for a page that is not.
            "--paper" => {
                paper = match args.next().expect("--paper black|white").as_str() {
                    "white" => WHITE,
                    "black" => BLACK,
                    other => panic!("--paper black|white, not {other}"),
                };
            }
            "--ink" => paper_lit = false,
            "--seconds" => seconds = args.next().and_then(|s| s.parse().ok()).expect("--seconds N"),
            "--quiet" => quiet = true,
            _ => dir = Some(PathBuf::from(a)),
        }
    }
    let Some(dir) = dir else {
        eprintln!("usage: mk1-live <scripts-dir> [--res DIR] [--sheet PATH] [--project new] [--seconds N]");
        std::process::exit(2);
    };

    let scripts = Scripts::from_dir(&dir).expect("read scripts");
    let project = project.map(|p| {
        let doc = if p.as_os_str() == "new" { deckard_doc::Document::new_project() } else { deckard_doc::Document::open(&p) };
        doc.unwrap_or_else(|e| panic!("{e}")).shared()
    });
    let mut host = Host::new(scripts, State::new(&controller, project)).expect("host");
    let base = res.clone().unwrap_or_else(|| dir.clone());
    let look = std::rc::Rc::new(
        match &sheet {
            Some(path) => Look::sheet(&base, path),
            None => Look::mk3(&base),
        }
        .unwrap_or_else(|e| {
            eprintln!("no look ({e}); rendering with no style sheet");
            Look::empty()
        })
        .on_paper(paper),
    );
    host.set_look(look.clone());
    if let Some(list) = &pages {
        let names: Vec<String> = list.split(',').map(|n| n.trim().to_string()).collect();
        let mut st = host.state.borrow_mut();
        st.control.page = page.min(names.len().saturating_sub(1));
        st.control.pages = names;
    }
    if let Some(list) = &knobs {
        host.state.borrow_mut().control.knobs = list
            .split(',')
            .map(|entry| {
                if entry.trim().is_empty() {
                    return None;
                }
                let mut fields = entry.split(':');
                let name = fields.next().unwrap_or_default().trim();
                let section = fields.next().unwrap_or_default().trim();
                let text = fields.next().unwrap_or_default().trim();
                Some(deckard_lua_host::state::ControlKnob {
                    name: name.into(),
                    section: section.into(),
                    text: text.into(),
                    value: 0.5,
                    ..Default::default()
                })
            })
            .collect();
    }
    if let Err(e) = host.boot() {
        eprintln!("boot failed: {e}");
        std::process::exit(1);
    }
    for _ in 0..10 {
        host.tick();
    }
    eprintln!("booted {controller}");

    let mut device = match device::Device::open() {
        Ok(device) => device,
        Err(what) => {
            eprintln!("{what}");
            std::process::exit(1);
        }
    };
    // Let the unit settle, then throw away whatever it said before anyone was listening.
    std::thread::sleep(Duration::from_millis(200));
    device.drain();
    if let Err(e) = device.start_reports() {
        eprintln!("start reports: {e}");
    }
    if let Err(e) = init_displays(&device) {
        eprintln!("display init: {e}");
        return;
    }
    eprintln!("{} of the panel's lights have a measured slot; the rest stay dark", leds::SLOTS.len());

    let stop = Arc::new(AtomicBool::new(false));
    watch_stdin(stop.clone());
    let deadline = (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds));

    let mut live = mk1_live::Live::new();
    // What each panel already shows, so a page that has not changed is not sent again: a full frame
    // is 24 transfers, and a redraw at every packet would be the loop's whole cost.
    let mut shown: Option<[Vec<u8>; 2]> = None;
    let mut lit: Option<[[u8; leds::LEDS + 2]; 2]> = None;
    let mut next_refresh = Instant::now();

    let result =
        run(&mut host, &mut device, &mut live, &look, (paper, paper_lit), &mut shown, &mut lit, &mut next_refresh, &stop, deadline, quiet);

    // Whatever happened, leave the panel as it was found: no lights, screens still lit.
    if let Err(e) = device.send_leds(&leds::Leds::new()) {
        eprintln!("restore the lights: {e}");
    }
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
    eprintln!("stopped");
}

/// The loop, in its own function so the caller's cleanup runs on every way out of it.
#[allow(clippy::too_many_arguments)]
fn run(
    host: &mut Host,
    device: &mut device::Device,
    live: &mut mk1_live::Live,
    look: &Look,
    page: ([u8; 4], bool),
    shown: &mut Option<[Vec<u8>; 2]>,
    lit: &mut Option<[[u8; leds::LEDS + 2]; 2]>,
    next_refresh: &mut Instant,
    stop: &AtomicBool,
    deadline: Option<Instant>,
    quiet: bool,
) -> Result<(), String> {
    while !stop.load(Ordering::Relaxed) {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        // A packet that asks for nothing must not skip the page: the unit streams pad and knob
        // state continuously, so `continue` here starved every redraw.
        if let Some(packet) = device.receive(Duration::from_millis(20)) {
            let actions = live.packet(packet.endpoint, &packet.data);
            for action in actions {
                if !quiet {
                    println!("{}", describe(action));
                }
                if let Err(e) = mk1_live::apply(host, action) {
                    eprintln!("{}: {e}", describe(action));
                }
            }
            host.tick();
            // What the app's own side of the Control page does with the scripts' requests.
            let requests = std::mem::take(&mut host.state.borrow_mut().control_requests);
            for request in requests {
                let mut st = host.state.borrow_mut();
                match request {
                    ControlRequest::Level(l) => st.control.level = l,
                    ControlRequest::ModulesVisible(v) => st.control.modules_visible = v,
                    ControlRequest::PageGroup(g) => st.control.page_group = g,
                    _ => {}
                }
            }
            host.tick();
        }
        if Instant::now() >= *next_refresh {
            *next_refresh = Instant::now() + REFRESH;
            refresh(host, device, look, page, shown, lit, quiet)?;
        }
    }
    Ok(())
}

/// Send the page and the lights if either has changed.
fn refresh(
    host: &mut Host,
    device: &device::Device,
    look: &Look,
    (paper, paper_lit): ([u8; 4], bool),
    shown: &mut Option<[Vec<u8>; 2]>,
    lit: &mut Option<[[u8; leds::LEDS + 2]; 2]>,
    quiet: bool,
) -> Result<(), String> {
    let leds = mk1_live::leds(host);
    let frame = leds.frames();
    if lit.is_none_or(|was| was != frame) {
        device.send(&frame[0])?;
        device.send(&frame[1])?;
        *lit = Some(frame);
        if !quiet {
            let on = leds::SLOTS.iter().filter(|slot| leds.get(slot.bank, slot.index).is_some_and(|l| l > 0)).count();
            println!("lights: {on} of {} measured slots lit", leds::SLOTS.len());
        }
    }
    let panels = mk1_live::panels(host, look, (510, screens::ROWS), paper, paper_lit);
    if let Some(panels) = panels
        && shown.as_ref().is_none_or(|was| !mk1_live::same(was, &panels))
    {
        for (display, payload) in [(screens::LEFT, &panels[0]), (screens::RIGHT, &panels[1])] {
            for transfer in screens::frame(display, payload) {
                device.send_display(&transfer)?;
            }
        }
        if !quiet {
            // What is going out, as `--panels` prints it: a panel that looks unchanged can then be
            // told from a frame that never changed.
            for (name, payload) in [("left", &panels[0]), ("right", &panels[1])] {
                let lit = payload.iter().filter(|b| **b == 0xff).count();
                let sum = payload.iter().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(*b)));
                println!("page {name}: {lit} of {} bytes lit, sum {sum:08x}", payload.len());
            }
        }
        *shown = Some(panels);
    }
    Ok(())
}

/// The measured bring-up, both displays, with the settles the panel needs (see
/// [`screens::bring_up`], which the app's driver uses too).
fn init_displays(device: &device::Device) -> Result<(), String> {
    for (transfer, settle) in screens::bring_up() {
        device.send_display(&transfer)?;
        if settle > 0 {
            std::thread::sleep(Duration::from_micros(settle));
        }
    }
    Ok(())
}

/// One action, as the run prints it: the panel's own words, so a wrong name reads as a wrong name.
fn describe(action: mk1_live::Action) -> String {
    match action {
        mk1_live::Action::Button { name, down } => {
            format!("{} {}", name.trim_start_matches("BUTTON_"), if down { "down" } else { "up" })
        }
        mk1_live::Action::Encoder { name, turns } => {
            format!("{} {:+.1}% of a turn", name.trim_start_matches("ENCODER_"), turns * 100.0)
        }
        mk1_live::Action::Pad { index, down, value } => {
            if down {
                format!("pad {index} hit at {:.2}", value)
            } else {
                format!("pad {index} released")
            }
        }
    }
}

/// Enter stops the loop: a bench run needs a way out that still runs the cleanup.
fn watch_stdin(stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() {
            stop.store(true, Ordering::Relaxed);
        }
    });
}
