//! The original Maschine (MK1, `0x17cc:0x0808`), as DECKARD can drive it.
//!
//! Measured on the unit — see `docs/mk1-usb.md`. It is unlike the MK3 and the Jam in every way
//! that matters to a driver: no HID at all, just one **bulk-only** vendor interface (so no
//! MIDI either), two mono ST7529 displays on a second alt setting, and LEDs that are
//! single-colour brightness — there is no colour channel in this protocol to set.
//!
//! Everything here was measured on the unit, so the crate holds the **facts**:
//!
//! - [`leds`]: the two banks of 31 brightness bytes, the one byte inside bank B that is the
//!   screens' backlight rather than an LED, and [`leds::SLOTS`] — which byte is which of the
//!   panel's 57 lights, learned a byte at a time.
//! - [`controls`]: every switch the panel prints, with its bit, its label and the scripts' names
//!   for the button and the light.
//! - [`reports`]: what comes back on `0x81`, classified — buttons and encoders.
//! - [`pads`]: the `0x84` transfers, which carry no report id: sixteen pad entries, twice.
//! - [`screens`]: the two ST7529 displays on `0x08` — the bring-up both take, the framing, and
//!   the packing that settles their level polarity.
//! - [`encoders`]: the knobs as little-endian angles, one revolution per 16 bits.
//! - [`device`]: the USB side — `set_configuration(1)` before claiming, alt 1 for the pads
//!   and displays, and the reader that must run before any LED write.
//! - [`panel`]: what is printed on the panel, where the silkscreen is the inventory.
//!
//! Joining a panel to its own controller scripts is `deckard_lua_host::mk1_live`; the app drives
//! it through `apps/viewer/src/mk1_io.rs`.

pub mod controls;
pub mod device;
pub mod encoders;
pub mod leds;
pub mod pads;
pub mod panel;
pub mod reports;
pub mod screens;
