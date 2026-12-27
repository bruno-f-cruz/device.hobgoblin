# Hobgoblin Rust firmware

Experimental firmware for hardware 1.0. The existing C++ build remains available. Keep external loads disconnected until the firmware is qualified on a bench.

## Build

Use stable Rust 2024 and an authorized private `rust-core` checkout alongside `device.hobgoblin`. The core needs the generic `harp_device::runtime` and `harp_pico::run` APIs. Cargo resolves the sibling paths in the manifest. No access tokens or private sources belong in this repository.

From this directory run

```sh
rustup target add thumbv6m-none-eabi thumbv8m.main-none-eabihf
cargo test --locked --lib
cargo build --locked --release --target thumbv6m-none-eabi
cargo build --locked --release --target thumbv8m.main-none-eabihf --no-default-features --features rp2350
```

Each target produces an ELF named `hobgoblin` in its release directory. Choose the matching target for a Pico or Pico 2. Use a debug probe or a compatible UF2 converter. Do not flash a running experiment.

## Device contract

The device reports WhoAmI 123, firmware 0.2.0, hardware 1.0.0, and a SHA-1 of the normalized device.yml. Application access follows device.yml. Event-only and write-only registers do not appear in a register dump.

| Addresses | Function |
| --- | --- |
| 32 | Input changes on GP2, GP3, GP12, GP13 and GP14 |
| 33-36 | Set, clear, toggle or replace GP15 through GP22. Register 33 also reports pulse starts. |
| 37 | Three 12-bit ADC samples from GP26 through GP28 every 4 ms after an 80 ms startup delay |
| 38-45 | Pulse width, period and count per output. Zero count repeats, zero width stops. Completion reports zero width. |
| 46 | Mask pulse start events, initially enabled on every line |

The UART1 receiver on GP5 accepts Harp time codes. Standby transitions and disconnects clear outputs and pending events. The input and output service loop runs concurrently with USB. The queue drops new events when full and counts drops. USB backpressure can delay new commands.

## Bench checks still required

Polling may miss short input transitions. ADC snapshots are sequential. Software pulses use a 500 us minimum period and may stretch under load. GP18, GP20 and GP22 use hardware PWM for continuous trains below 500 us with pulse events disabled, down to a 10 us period. Check phase, duty cycle, finite counts, output reset, clock alignment, and USB reconnect on both boards before use. Timing and behavior under load have not been measured.

The software loop sleeps at least 10 us per pass. Shorter pulses will stretch and scheduling delays can accumulate across a train. A running fast PWM train must be stopped before enabling its start events. A new train can supersede a pending stop event. Clock alignment uses 672 us from the task reading the last byte. Compare against a reference clock because the C++ receiver compensates for 90 us of UART transmission and timestamps in an interrupt. USB uses development identifiers and requires DTR.
