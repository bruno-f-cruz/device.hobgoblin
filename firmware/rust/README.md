# Hobgoblin Rust firmware

Experimental firmware for hardware 1.0. The existing C++ build remains available. Keep external loads disconnected until the firmware is qualified on a bench.

## Build

Use stable Rust. Cargo downloads the Harp core from [core.rust](https://github.com/bruno-f-cruz/core.rust), at the revision set in `Cargo.toml`.

From this directory:

```sh
rustup target add thumbv6m-none-eabi thumbv8m.main-none-eabihf
cargo test --locked --lib
cargo build --locked --release --target thumbv6m-none-eabi
cargo build --locked --release --target thumbv8m.main-none-eabihf --no-default-features --features rp2350
```

Each target produces an ELF named `hobgoblin` in its release directory. Choose the matching target for a Pico or Pico 2. Use a debug probe or a compatible UF2 converter. Do not flash a running experiment.

## Firmware CI

The Hobgoblin Rust workflow runs the tests and builds the scope-marker image for Pico and Pico 2. Pushes to the listed branches run the workflow. Manual dispatch becomes available once the workflow is on the default branch.

Firmware uploads require the `PUBLISH_RUST_UF2` Actions variable to be set to `true`. The fork is public, so enable it only when the binaries are ready to share. The workflow packages the two UF2 files and prints checksums even when uploads are disabled.

## Mock-generated API

`src/generated.rs` is hand-written example output for a future C# generator. It contains the register bindings, identity, typed payloads and publishers. The build still computes the interface hash from device.yml. Changes to the schema require updating the bindings by hand.

Implement `DeviceHandlers` in `src/lib.rs`. During each service call, use `Publish` to emit events. These examples assume a service callback with an `events` argument and a result type that can propagate `SendError`.

```rust
events.digital_input_state(inputs)?;
events.analog_data(samples)?;
events.after(500).analog_data(samples)?;
```

The delayed example submits a captured sample for transmission at least 500 us after this poll. It retains the acquisition timestamp. For a sample taken earlier, use `events.at(captured).analog_data(samples)`. Leave ADC acquisition in the service callback so a periodic tick samples fresh values. The core clears pending transmissions on Standby or disconnect and counts queue overflow.

## Device contract

The device reports WhoAmI 123, firmware 0.2.0, hardware 1.0.0, and a SHA-1 of the normalized device.yml. Every application register can be read and appears in a register dump, as in the C++ firmware. Registers 33 through 35 return the last mask written, and register 36 returns the output levels, including running pulse trains. Register 37 returns the latest published sample, or zeros before the first. A pulse train register returns a zero width once its train stops.

| Addresses | Function |
| --- | --- |
| 32 | Input changes on GP2, GP3, GP12, GP13 and GP14 |
| 33-36 | Set, clear, toggle or replace GP15 through GP22. Register 33 also reports pulse starts. |
| 37 | Three 12-bit ADC samples from GP26 through GP28 every 4 ms after an 80 ms startup delay |
| 38-45 | Pulse width, period and count per output. Zero count repeats, zero width stops. Completion reports zero width. |
| 46 | Mask pulse start events, initially enabled on every line |
| 47 | Baud rate of the time code output on GP10, 1000 at power-up. Zero turns it off. |

RTIC schedules UART1 time-code capture on GP5 at the highest configured priority on each chip. GPIO edge interrupts capture a timer timestamp and a snapshot of all five inputs. One timer alarm services outputs and ADC, and a second alarm polls USB at lower priority. ADC conversion and output register writes run after releasing the shared device lock. Standby transitions and disconnects clear outputs and pending events. The queue drops new events when full and counts drops. A connected host that stops reading USB can block command processing while I/O keeps running. Dropping DTR, suspending, or deconfiguring USB cancels the session.

## Time code output

GP10 (physical header pin 14) sends the [Harp Time Code](https://github.com/harp-tech/protocol/blob/main/TimeCode.md): the current Harp second as four bytes at the start of each second. It carries 3.3 V logic levels, not RS-232, and idles high. It runs in Standby and with no host connected.

Write register 47 to change the rate, from 100 to 10000 baud. Zero turns the output off. Other values are rejected. A new rate applies from the next packet, and a packet being sent finishes unchanged. The rate returns to 1000 after a restart, but not on Standby or disconnect.

The C++ firmware has no time code output. There the register reads zero and rejects any other value.

## Scope marker

Build with `alignment-marker` to enable a dedicated 3.3 V output on GP4 (physical header pin 6). It starts low and changes level on each Harp whole-second boundary. The scope should trigger on either edge. GP5 remains the clock input and GP15 through GP22 retain their normal register functions.

```sh
# Pico (RP2040)
cargo build --locked --release --target thumbv6m-none-eabi --features alignment-marker

# Pico 2 (RP2350 ARM)
cargo build --locked --release --target thumbv8m.main-none-eabihf --no-default-features --features rp2350,alignment-marker
```

Connect scope ground to the device ground and probe GP4, the reference device's marker, and the clock signal. The marker runs in Standby and keeps ticking on local time between sync packets. Wait for sync before measuring. A hardware timer alarm schedules the transition using the full microsecond clock mapping. The actual edge includes interrupt and GPIO latency. Discard the startup/reacquisition interval when comparing phase.

## Bench checks still required

Digital input events report the bank snapshot and timestamp captured by the GPIO interrupt. Multiple transitions can coalesce before the interrupt is serviced. ADC samples are taken sequentially using blocking conversions and share a timestamp captured before conversion; DMA and hardware-paced conversion are not implemented. Software pulses use a 500 us minimum period. Actual widths and phase vary with service and pin-write latency. GP18, GP20 and GP22 use hardware PWM for continuous trains below 500 us with pulse events disabled, down to a 10 us period. Check phase, duty cycle, finite counts, output reset, clock alignment, and USB reconnect on both boards before use. Timing and behavior under load have not been measured.

The I/O service waits at least 10 us after each pass. Lock contention and interrupt handling can increase the interval. Short pulses have proportionally larger timing error, and scheduling delays can accumulate across a train. A running fast PWM train must be stopped before enabling its start events. The C++ build can use PWM for some trains that Rust services in software. On a toggle during one of those trains, legacy PWM clears the latch before toggling, while the software train toggles its current level. A new train can supersede a pending stop event. Clock alignment uses 582 us from the receive interrupt for the final byte, as in the C++ receiver. Compare against a reference clock. USB uses development identifiers and requires DTR.

The USB device stack clears software session state on suspend, deconfiguration and DTR drop. The HAL may retain an armed IN packet or endpoint data toggle across deconfiguration or a DTR-only close. Verify repeated close/reopen and SET_CONFIGURATION transitions with pending traffic on the bench before relying on session isolation.
