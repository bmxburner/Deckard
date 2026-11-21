//! The unit's USB side: one bulk-only vendor interface, and an order that is not optional.
//!
//! All of it was measured with the throwaway probe (`docs/mk1-usb.md`):
//!
//! - **macOS leaves the MK1 unconfigured**, so a driver sets configuration 1 before claiming.
//!   Without it there is no interface to claim at all.
//! - **Alt setting 1 adds the pads (`0x84`) and the displays (`0x08`)** and keeps the control
//!   endpoints (`0x01`, `0x81`) working, so the driver claims once at alt 1 and stays there
//!   rather than switching between frames.
//! - **The reader goes first, and keeps going.** Each LED write is acknowledged on `0x81`, so
//!   a write with nothing draining that endpoint stalls: the transfer never completes and
//!   nothing lights. [`Device::open`] therefore starts a reader thread per IN endpoint before
//!   the caller can write anything.

use nusb::MaybeFuture;
use nusb::transfer::{Bulk, In, Out};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

/// Native Instruments, and the original Maschine.
pub const VID: u16 = 0x17cc;
pub const PRODUCT: u16 = 0x0808;

/// Control traffic and LEDs out, button and encoder reports in.
pub const EP_OUT: u8 = 0x01;
pub const EP_IN: u8 = 0x81;

/// The pads, on alt setting 1 only.
pub const EP_PADS: u8 = 0x84;

/// The displays' out endpoint, on alt setting 1 only.
pub const EP_DISPLAY: u8 = 0x08;

/// Enables the controller's own reporting: answered with `0b` on `0x81`, after which the
/// unit sends reports unprompted.
pub const AUTO_MSG: [u8; 4] = [0x0b, 0x01, 0x0a, 0x05];

/// A report, and the endpoint it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub endpoint: u8,
    pub data: Vec<u8>,
}

/// A claimed MK1, with its readers running.
pub struct Device {
    iface: nusb::Interface,
    /// Kept alive for the interface's lifetime; also the handle that reads the configuration.
    device: nusb::Device,
    reports: Receiver<Packet>,
    stop: Arc<AtomicBool>,
}

impl Device {
    /// Open, configure, claim — then start reading both IN endpoints.
    pub fn open() -> Result<Self, String> {
        let devices: Vec<_> = nusb::list_devices().wait().map_err(|e| format!("list USB devices: {e}"))?.collect();
        let info = devices
            .into_iter()
            .find(|d| d.vendor_id() == VID && d.product_id() == PRODUCT)
            .ok_or("no Maschine MK1 (0x17cc:0x0808) on the bus")?;
        let device = info.open().wait().map_err(|e| format!("open the MK1: {e}"))?;

        // macOS leaves a vendor device unconfigured; without this there is no interface.
        if device.active_configuration().is_err() {
            device.set_configuration(1).wait().map_err(|e| format!("set configuration 1: {e}"))?;
        }

        let iface = device
            .claim_interface(0)
            .wait()
            .map_err(|e| format!("claim interface 0: {e} (is Maschine or the Controller Editor holding it?)"))?;

        // Alt 1 brings the pads and displays with it.
        iface.set_alt_setting(1).wait().map_err(|e| format!("set alt setting 1: {e}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let (tx, reports) = std::sync::mpsc::channel();
        for (address, name) in [(EP_IN, "0x81"), (EP_PADS, "0x84")] {
            reader(iface.clone(), address, name, tx.clone(), stop.clone());
        }

        Ok(Device { iface, device, reports, stop })
    }

    /// The active configuration, for a caller that wants to log it.
    pub fn configuration(&self) -> Option<u8> {
        self.device.active_configuration().ok().map(|c| c.configuration_value())
    }

    /// Write a report to `0x01` (LED banks, `AUTO_MSG`).
    ///
    /// Fails rather than hanging when the write does not complete: a stalled write is this
    /// device's quiet failure mode, and the readers are what keep it from happening.
    pub fn send(&self, report: &[u8]) -> Result<(), String> {
        self.send_on(EP_OUT, report)
    }

    /// Write a display transfer to `0x08` (init steps, window commands, pixel chunks).
    pub fn send_display(&self, transfer: &[u8]) -> Result<(), String> {
        self.send_on(EP_DISPLAY, transfer)
    }

    fn send_on(&self, address: u8, report: &[u8]) -> Result<(), String> {
        let mut endpoint = self.iface.endpoint::<Bulk, Out>(address).map_err(|e| format!("EP {address:02x}: {e}"))?;
        let mut buffer = endpoint.allocate(report.len());
        buffer.extend_from_slice(report);
        endpoint.submit(buffer);
        match endpoint.wait_next_complete(Duration::from_secs(2)) {
            Some(done) if done.status.is_ok() => Ok(()),
            Some(done) => Err(format!("{}: {:?}", heading(report), done.status)),
            None => Err(format!("{}: no completion in 2s", heading(report))),
        }
    }

    /// The next report within `timeout`. `None` means the unit was quiet.
    pub fn receive(&mut self, timeout: Duration) -> Option<Packet> {
        self.reports.recv_timeout(timeout).ok()
    }

    /// Throw away whatever is already queued.
    pub fn drain(&mut self) {
        while !matches!(self.reports.try_recv(), Err(TryRecvError::Empty)) {}
    }

    /// Show a whole LED state: bank A, then bank B with the backlight in its 27th byte.
    pub fn send_leds(&self, leds: &crate::leds::Leds) -> Result<(), String> {
        for frame in leds.frames() {
            self.send(&frame)?;
        }
        Ok(())
    }

    /// Ask the controller to start reporting on its own.
    pub fn start_reports(&self) -> Result<(), String> {
        self.send(&AUTO_MSG)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // The readers exit on their next timeout, which leaves the unit claimed until this
        // process ends: nothing else should be opening it anyway.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One endpoint, one thread: the unit is only forthcoming while both are being drained.
fn reader(iface: nusb::Interface, address: u8, name: &'static str, tx: Sender<Packet>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let Ok(mut endpoint) = iface.endpoint::<Bulk, In>(address) else { return };
        while !stop.load(Ordering::Relaxed) {
            endpoint.submit(endpoint.allocate(512));
            let Some(done) = endpoint.wait_next_complete(Duration::from_millis(200)) else { continue };
            if done.status.is_err() || done.actual_len == 0 {
                continue;
            }
            if tx.send(Packet { endpoint: address, data: done.buffer[..done.actual_len].to_vec() }).is_err() {
                return;
            }
        }
        let _ = name;
    });
}

/// `0c 00 …` as `0c 00`, for an error message that names the report it failed on.
fn heading(report: &[u8]) -> String {
    let head: Vec<String> = report.iter().take(2).map(|b| format!("{b:02x}")).collect();
    format!("write {}", head.join(" "))
}
