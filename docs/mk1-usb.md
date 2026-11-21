# Maschine MK1 over USB

Measured on this unit on 2026-11-14 by a throwaway probe (`out/mk1-spike/mk1-probe.rs`,
gitignored: `describe`, `listen`, `leds`, `banks`, `probe3`, `banks-b`, `display`, `screen`,
`screen-swap`). This file is what the driver was built from: `crates/mk1` speaks the USB
layer it specifies (`device`, `reports`), decodes buttons, knobs and pads (`controls`,
`encoders`, `pads`), lights the measured LED slots (`leds`), and packs a page for both
ST7529s (`screens`). `lua-host`'s `mk1-live` joins that to the controller scripts, so an
MK1's pages and lights are driven by the same scripts the MK3's are.

NI's **Maschine 2.18**, the last 2.x, does ship the MK1's controller scripts:
`Scripts/Maschine/Maschine/`, 36 pages, chosen by `Model == "M1"`. The behaviour half is not
something to write — it boots and runs in `crates/lua-host` (`lua-host-run … --controller M1`,
see `out/mk1-res` for the style sheets). Maschine 3 dropped those scripts, which is why the
unit is unsupported today.

## The device

- `0x17cc:0x0808`, "Maschine Controller", bus-powered (280 mA), serial `SN-…`.
- **No HID at all.** hidapi lists only the MK3; the MK1 is one **bulk-only** interface:
  - config 1, interface 0, class `ff/ff/00`, 69-byte raw config, no HID descriptor;
  - alt 0: `0x01` OUT and `0x81` IN; alt 1 adds `0x84` IN and `0x08` OUT (the displays);
  - all bulk, 512-byte packets.
- **macOS leaves it unconfigured** (the active-config read is 0): `set_configuration(1)`
  before claiming, or ioreg shows no interface children at all.
- **Alt 1 is a superset, not a mode.** With it selected the control endpoints keep working —
  `crates/mk1` claims at alt 1, lights LEDs and reads buttons from there — so a driver does
  not have to switch alt settings between the control traffic and a frame.

## Turning something on

- `AUTO_MSG` `0b 01 0a 05` is answered with `0b` on `0x81`, then the controller reports
  spontaneously.
- **LEDs are two banks of 31 brightness bytes**: `0c 00` + 31 for bank A, `0c 1e` + 31 for
  bank B. Both ack. Single-colour blue-white — brightness only, **no colour channel
  exists** in this protocol, so groups cannot be tinted as Maschine's software tints them.
  Seen on the panel: `bank_a[28]` REC, `[29]` PLAY, `[0]` Pad 4; `bank_b[9]` GROUP A;
  a full bank-B sweep lights Restart, both arrow pairs, all eight screen buttons, the
  left-of-screen column and the groups.
- **Back-pressure, not a wrong map:** an LED write can stall silently — USB returns `Ok`
  and nothing lights — when nothing is draining `0x81`. One run lit GROUP A but not
  PLAY/REC for exactly this reason; priming the reads lit all four. **Each bank write is
  acknowledged on `0x81`**, so the reader has to keep running: one priming read gets bank A
  written and then stalls on bank B (`write 0c 1e: no completion`), which is what happened the
  first time `crates/mk1` tried it. A thread per IN endpoint, draining continuously, is the
  shape that works.
- **`bank_b[27]` is the LCD backlight** (default 92). "All LEDs off" as 62 zeroes blinds
  both screens; the driver owns that byte and restores it.

## Input

All observed with the user pressing controls.

- **Buttons `0x04`, 8 bytes.** Idle `04 00 00 00 00 00 40 40` — the seven payload bytes are
  `00 00 00 00 00 40 40`, and those two `0x40`s are a **floor, not noise** (see below). `PLAY` is
  `0x42` in **payload byte 5** (the report's byte 7), `NOTE REPEAT` `0x41` in the same byte;
  `GROUP A` is `0x80` in payload byte 2. An earlier reading put `PLAY` in payload byte 4 and
  called payload byte 5 unstable — both wrong, and zeroing it deleted `PLAY` and `NOTE REPEAT`
  (`reports::AT_REST` is the floor; `reports::pressed` reads above it).

**The floor is the subtlety of the whole button report.** Two bytes rest at `0x40`, which looks
like junk and was treated as such: a control's press sits *on* that bit (`0x40 → 0x42`), so a
parser that clears the byte sees nothing at all, and a learning tool that starts its "held" state
at zeros sees the floor itself as the first press — which is why `CONTROL`, the first control in
the pass, was credited with `0x40` in the wrong byte. Compare against the floor; never clear it.

### The button map

Learned press by press (`mk1-buttons`), 41 for 41, in payload bytes (the report's own byte is two
higher). `crates/mk1/src/controls.rs` is this table, and its test asserts it matches the panel.

| byte | bit 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| 0 | SCENE | PATTERN | PAD MODE | NAVIGATE | DUPLICATE | SELECT | SOLO | MUTE |
| 1 | RESTART | STEP LEFT | STEP RIGHT | GRID | SHIFT | ERASE | REC | — |
| 2 | GROUP A | GROUP B | GROUP C | GROUP D | GROUP H | GROUP G | GROUP F | GROUP E |
| 3 | STEP | SAMPLING | RIGHT ARROW | AUTO WRITE | SNAP | LEFT ARROW | BROWSE | CONTROL |
| 4 | SCREEN 1 | SCREEN 2 | SCREEN 3 | SCREEN 4 | SCREEN 5 | SCREEN 6 | SCREEN 7 | SCREEN 8 |
| 5 | — | `0x40` | — | — | — | — | PLAY | NOTE REPEAT |

Two irregularities worth not re-deriving: **the screen keys run right to left** (SCREEN 1 is bit 7),
and **the groups split A–D on bits 7–4 and E–H on bits 3–0** — the panel's two rows, each read the
same way. Byte 1 bit 0 and byte 6 answer nothing.
- **Knobs `0x02`, 33 bytes** — a report id and a 32-byte body of **sixteen two-byte pairs**, so
  pair `n` is body bytes `2n` and `2n+1`. All eleven knobs learned (`mk1-encoders`), and VOLUME
  landed on pair 8, which is what the earlier probe had recorded independently.

  | pair | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
  |---|---|---|---|---|---|---|---|---|---|---|---|---|
  | knob | SCREEN 8 | SCREEN 4 | SWING | SCREEN 7 | SCREEN 3 | TEMPO | SCREEN 6 | SCREEN 2 | VOLUME | SCREEN 5 | SCREEN 1 | — |

  **The ribbon is carried a column at a time, not a row**: pairs 0–2 are one column (fourth knob of
  each row, then a master knob), 3–5 the next, and so on. Pair 11 answers nothing, and five more are
  spare — the bodies carry sixteen pairs for eleven knobs.

  **Each pair is a 16-bit position, little-endian** — `body[2n+1] << 8 | body[2n]` — and the
  movement between two reports is the difference. Settled by watching one knob (`watch 8`) turn
  this way and that: the two bytes move in **opposite** directions, the first down by three while
  the second climbs by three, and `+3` to the high byte with `-3` to the low one is `+765`, which
  is the step the watch printed. Read big-endian, the same samples jump by hundreds every time the
  first byte crosses zero.

  **The click is one four-bit digit, and the pair is only its carrier.** One click moves the low
  nibble of the pair's **high** byte by one, and the nibble carries upward every sixteenth click.
  That is what Maschine's own driver reads and all it reads (`NIHardwareAgent`,
  `NI::NHL2::SERVER::ControllerBase::processEncoders`): one nibble per encoder, the difference
  against the previous report taken **modulo 16** into `[-7, +8]`, and nothing emitted when the
  digit has not moved. See `encoders::digit` and `encoders::clicks`.

  **A carry is not a turn, and that is the whole decoder.** Reading a *position* instead makes
  every carry look like a jump — one that has to be explained, and every explanation (queues,
  wobble windows, per-knob ends, direction latches) was wrong in a new way. A digit difference
  discards carries by construction, so the reading stays right across a nibble boundary, across the
  16-bit wrap and across the encoder's own dither, with no state but the last digit.

  **The low byte under the digit is dither and is never read.** An idle knob still reports, and its
  pair drifts by a few units; those units are worth less than one click and cannot reach the digit,
  so nothing has to be filtered, thresholded or accumulated.
  **One knob, two digits — and their agreement is the whole filter.** The pair carries the count
  twice, and on this unit the copies disagree whenever the hand is off the knob: turning TEMPO moves
  both (`+3, +3`), while at rest one walks back three and the other forward four every report, with
  the pair's 16-bit value still climbing ~1021 a report. So `encoders::clicks` keeps a turn only
  where the two digits agree in sign (taking the larger), sends the single digit when the other
  stands still, and sends **nothing** when they disagree — measured over one recorded turn, that
  turned 196 phantom reports into none while leaving all 80 motion reports intact. NI's own
  `processEncoders` reads one nibble and ticks continuously on this knob: a defect the reference
  implementation has and this decoder does not.

- **Pads: endpoint `0x84`, and no report id** (the id in the earlier notes was the endpoint).
  A transfer is 64 bytes — sixteen entries, twice. Each entry is two bytes, little-endian,
  with the position in the top nibble and the pressure in the low twelve bits. Untouched, the
  stream cycles positions `0`–`F` at pressure 0 (`00 00 00 10 00 20 … 00 f0`, twice); a hard
  hit on pad 13 reads position 0 at `0x0c1c` — 3100 — and decays across transfers, which is
  the "index 0 at ~3100–3200" the probe recorded.
  **Which position is which pad is not known**: the pressed pad lands at position 0, so the
  positions are a scan order rather than the panel's numbers. The 256 and 128 light-touch
  thresholds are also unmeasured.

### What a turn is, and why the panel's bounce is not the decoder's problem

This section replaced a much longer one that had it wrong. The belief was that the counter **turned
round** at each end of a revolution, so that a decoder reading its 16-bit difference read every
second leg backwards; the response was a measured table of per-knob ends and a latch for which leg
the hand was on. None of it was needed, and the reasoning is worth keeping only as a warning:

- the "reversal at `121` and `63_609`" was **a carry leaving the click digit**, seen through a
  16-bit subtraction that could not tell one click from sixty-three thousand units;
- the knob's own dither (±4 units on an idle pair) and its occasional mid-turn bounce are in the
  **low** byte, below the digit, and are invisible to a nibble difference;
- a decoder with no position has nothing to lose track of, so there is no leg to latch, no end to
  measure, and no startup direction to guess.

The one thing the digit does **not** hide is genuine hardware chatter: three times in the captured
steady turn the counter walked back a few clicks and overshot (`25_875 → 24_590 → 27_405`). Those
are real clicks in the report, and `mk1_live` sends them out as such — see the `STEADY_TURN` test.
Smoothing them is a product decision about the panel, not a decoding one, and nothing in `crates/mk1`
pretends otherwise.

## The panel's inventory

**A script is not the arbiter of what a panel has; the panel's own template is.** The MK1's pages
inherit from a base class shared with the MK2 and the Studio, so `HardwareControllerBase.lua`
registers handlers for `BUTTON_ALL`, `BUTTON_SHIFT`, `BUTTON_SNAP`, `BUTTON_ENTER` and
`BUTTON_WHEEL` — controls an MK1 does not have — while saying nothing usable about the ones it
does. Read off those tables, a learning pass asks a person to press buttons that are not there and
silently skips a third of the panel.

The Controller Editor ships a template per device: an XML MIDI map listing every physical switch,
at `~/Library/Application Support/Native Instruments/Controller Editor/<device>.ncs`. **`Maschine.ncs`
is the MK1's** — 38 switches, in `crates/mk1/src/panel.rs`:

| region | controls |
|---|---|
| groups | `A`–`H` (silkscreened GROUP A–H) |
| screens | `Button1`–`Button8` |
| browser / modes | BROWSE, CONTROL, NAVIGATE, SCENE, PATTERN, STEP, GRID, MUTE, SOLO, SELECT, DUPLICATE, SAMPLE, KEYBOARD |
| transport | PLAY, RECORD, PREV, NEXT, LOOP, ERASE, REPEAT |
| function | F1, F2 |

`MaschineMK2.ncs` is what the difference looks like from the other side: 45 switches, including
ALL, SHIFT, SNAP, ENTER, TEMPO, SWING, VOLUME, MASTER L/R and a `Dial`. So the presence of a name
in the scripts proves nothing and its absence proves nothing either — the `.ncs` file is the list,
and the silkscreen agrees with it.

**The template over-lists too, so it is a starting list and not the last word.** `Maschine.ncs`
carries a `KEYBOARD` switch an MK1 does not have, and nothing in the file marks it absent — it has
CC 114 assigned like every other control. Only a person at the panel can strike a control off, so
the learned list is the template's minus what the silkscreen refuses.

The templates carry MIDI assignments as well, which is a cross-check for Controller Editor mode:
each switch maps to a note or a CC, and its `behavior`/`reaction` say whether it toggles or reads
on press.

**A learning tool must read the report raw.** `reports::buttons` zeroes payload byte 5 (report byte
7) because it was seen to change without a press — and if a control lives in that byte, the press
is deleted before any tool can see it, which is one way a button "does not register". So
`reports::buttons_raw` clears nothing and the learning pass uses it; the press is a question for
the unit, not for the doc. `MK1_BUTTONS_TRACE=1` prints every payload, and a control that answers
nothing prints what the unit did say while the prompt was up — a claim about a bit that is already
someone else's is the other way a press goes missing, and the tool says which.

## Pads

`0x84` has no report id: the transfer is the pad state, 64 bytes, **sixteen entries twice**, each
entry two bytes little-endian with a scan position in the top nibble and pressure in the low
twelve (0–4095).

**The positions are a scan order, not pad numbers, and the scan starts at the top row.** All
sixteen pads pressed in turn, one run of `mk1-pads`, named the map — `position = (4 − row) × 4 +
column`, rows counted up from the bottom:

| pad | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| position | 12 | 13 | 14 | 15 | 8 | 9 | 10 | 11 | 4 | 5 | 6 | 7 | 0 | 1 | 2 | 3 |

A press arrives in the **second copy**, at the entry whose index is its position (all sixteen read
`entry = position + 16`), so `pads::state` folds both copies rather than trusting either.

**A press is an edge, not a pressure.** A hit decays across several transfers and its release can
carry its own burst, so a tool that tests "is anything above the threshold" on the next read gets
the previous press — the mapping run first answered each pad for the one after it. Between two
presses there is a gap, and only the gap separates them: wait for quiet, and never accept the
slot the previous pad answered with.

## Displays

ST7529 framing: 22 init steps and 24 frame chunks per display, all acking. A display takes
**10880 bytes** — 64 rows × 85 three-pixel groups × 2 — sent in 502-byte chunks with `LASET`
and `CASET` ahead of them; each transfer is `display << 1`, a two-byte big-endian length, and
the payload, with the low bit of that first byte set on every chunk after the first.

**Levels are five bits per pixel: `0` is the dark state and `31` the lit one.** A patterned
frame first suggested the other way round — "filled" on a `0x00` panel was taken for white —
and that reading was wrong. A rendered page settled it: sent with its ink at 31 it came back
with light ink. So the rule is the page, not the probe: **a fill with no visible structure
cannot tell you which extreme you are looking at.**

**Packing is `[p0:5 p1_hi:3] [p1_lo:2 _:1 p2:5]`** — three five-bit pixels in two bytes,
matching `~/encdr`'s driver for these same 255-wide panels. `crates/mk1::screens::pack_mono`
turns a one-bit-per-pixel bitmap into those bytes, which is the shape DECKARD's renderer
produces.

**Single pixels are addressable**: a frame of one-pixel lines every three pixels came out one
pixel wide, so there is no interleaving or doubling to work around. Text is a matter of what
DECKARD renders into the bitmap, not of the transport.

**The panel shows the page as a positive: light paper, dark ink.** Which extreme a page's paper
takes is a third fact again, and the stylesheet is what says it: `Label.BlackLine` is a black
one-pixel rule and `Label.Spacer3px` a *white* four-pixel spacer, both meant to be seen, and a
white spacer is invisible on a dark field. So a page maps to panel bytes as the canvas shows it
— paper → `31` (lit), ink → `0` — and the unit agreed: the light-paper frame is the one that
reads. `--panels ink` sends the inverse for a board that argues otherwise.

That makes the app's path one line of bookkeeping: render the page at 510 × 64 on a white
canvas, set the bits where the canvas has its paper, and `screens::halves` packs the two panels.
`lua-host-run --panels` does it end to end — the scripts' own page on the glass.

## The join: `mk1-live`

The protocol is closed, so the loop is assembly: **packets in, the scripts' own calls out, the page
and the lights back.** `crates/lua-host/src/bin/mk1-live.rs` runs it on the unit, and
`crates/lua-host/src/mk1_live.rs` holds everything it does that can be tested without one.

Three things live in the module rather than in the binary, because each goes wrong quietly:

- **Each knob's first report is a baseline, not a turn.** The pair is an angle, so the first one says
  where the knob already is: taken as movement it would swing every parameter at boot.
- **A pad's edges are crossings of a threshold, not the pressure itself.** A hit decays across
  transfers and a release can carry its own burst, so a level test reads the previous press. The
  threshold is `pads::TOUCH` — provisional, and the last unmeasured number in the input path.
- **A redraw is worth sending only when the bytes changed.** A full frame is 24 transfers a display,
  so the loop keeps what each panel already shows and compares.

**Names, not labels.** The panel prints `PLAY`, `SAMPLING`, `REC`; the scripts key their handlers by
`BUTTON_TRANSPORT_PLAY`, `BUTTON_SAMPLE`, `BUTTON_TRANSPORT_RECORD`. `controls::CONTROLS` and
`encoders::ENCODERS` now carry the name beside the bit and the silkscreen, and a test asserts each
one is a name the MK1's own pages register. Three names are **inferred** rather than read — the
scripts register no handler for `RESTART` or the two step arrows — and are named as such in the
table.

## The LED map: 57 lights, learned byte by byte

NI keeps this table in its driver rather than in its scripts — the Controller Editor's `.ncs` is a
*MIDI* map, so there is nothing to read it out of — so **the panel was asked**. `mk1-leds` lights one
byte at a time and you press the control that lit; one pass named every one of them:

- **The panel has 57 lights in 60 light bytes.** Sixteen pads (bank A 0–15), then bank A's 16–29 for
  the column beside the pads and the transport, then bank B's 0–26 for the top row, the master and
  the screen keys.
- **Three bytes light nothing**: bank A's 30th, and bank B's 28th and 29th. They stay out of the map
  rather than being guessed at — a byte that lit no control is not a control.
- **No control has two bytes**, and the map covers the panel exactly: 41 switches and 16 pads.

**The byte order is the layout, not the button report's order, and the two disagree by design.**

| panel | byte | order |
| --- | --- | --- |
| pads | bank A 0–15 | **backwards through the scan**: byte 0 is pad 4, byte 15 is pad 13 — `byte = 15 − position` |
| pads' column | bank A 16–23 | **up** the panel: MUTE lowest … SCENE highest — the report's byte 0 runs the other way |
| transport | bank A 24–29 | SHIFT, ERASE, GRID, STEP RIGHT, REC, PLAY |
| top row | bank B 0–26 | STEP LEFT, RESTART, groups H G D C F E B A, AUTO WRITE, SNAP, RIGHT, LEFT, SAMPLING, BROWSE, STEP, CONTROL, SCREEN 8…1, NOTE REPEAT |

So the groups and the screen keys both run right-to-left and out of bit order, and only the pads have
a formula. A driver must never derive one order from the other — that is what the pass was for.

**The pass found a bug in the driver, not just in the map.** The guard that keeps the backlight out
of reach refused *every* bank B byte from 27 up, so bytes 28 and 29 — two ordinary lights — could
never be set. A byte a driver cannot set is a light nobody can find out about; `set`/`get` now refuse
exactly `== BACKLIGHT`.

## In the app

`apps/viewer/src/mk1_io.rs` runs the panel the way `mk3_io` and `jam_io` run theirs: one thread
opens the unit, brings both displays up, reads packets and writes the lights and the page. What the
packets *mean* is `deckard_lua_host::mk1_live`'s, and the scripts that answer them are the app's own
`Controller` — the same one the on-screen panel uses, so there is one script state, not two.

- **The panel's packets go to the app, not to the thread.** `mk1_io` passes `(endpoint, bytes)`
  through and the app decodes them, because the decoders hold state that has to outlive a frame
  (where each knob already is, which pads were down) and the scripts live on the app's thread.
- **The MK1's script set is `M1`.** The model is `Scripts/Maschine/Controllers.lua`'s own word, and
  `M2` shares its pages. With any other model the packets go nowhere: an MK3 script set registers
  none of these switches, so a panel beside one stays dark and quiet rather than being sent
  strangers.
- **Its own style sheet and its own paper.** `Look::mk1` reads
  `Maschine/HW/MaschineMK1/MaschineMK1Styles.txt`, and the look is built `on_paper(WHITE)` because
  the MK1's pages are drawn for a **light** field — its `Label.Spacer3px` is white and only a spacer
  if it can be seen. The panels take one bit per pixel (255 × 64 each); the MK3's 960 × 272 colour
  picture is a different question with its own answer.
- **`screens::bring_up()` is shared.** The bench tool and the app send the same 44 transfers, so a
  page that works in `mk1-live` works in the app.

What is left is `pads::TOUCH` (a comfort setting, not a protocol fact) and the LED brightness curve
(`0x30` is visibly dim; the top of the range is still unmeasured).

## What this costs

Rote, roughly 1–2 days: USB bring-up (`set_configuration`, alt switching), the `0x04` and
`0x02` parsers, the LED banks with the backlight byte owned separately, and the ST7529
init/chunking (portable from `~/encdr/encdr/src/screen/protocol.rs`).

Done since this was written: bring-up (`crates/mk1`), the LED banks with the backlight owned
separately, the `0x04` button report shape, the pad transfer decode, and the ST7529
init/chunking with its polarity and packing.

Research still open: where a pad counts as hit (`pads::TOUCH`), which is now the only unmeasured
number in the whole path. The pads' positions, the knob decode, the button map and the LED map are
all measured, and every light on the panel is addressable.

Behaviour is not a cost any more: Maschine 2.18 ships the MK1's 36 controller pages, and they
run in `crates/lua-host`.
