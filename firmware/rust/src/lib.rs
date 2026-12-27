#![cfg_attr(not(test), no_std)]

//! Hobgoblin application registers and captured events for hardware 1.0.

use harp_device::events::{Event, EventQueue};
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::runtime::{Application, State};
use harp_device::timing::ClockRegisters;
use harp_device::{Applied, Handlers, Register, device_registers};

#[cfg(target_os = "none")]
pub mod pins;
pub mod pulse;
#[cfg(any(test, target_os = "none"))]
pub mod sync;

type Board = State<Hobgoblin>;

enum Sample {
    Digital(Event<u8>),
    Analog(Event<[u16; 3]>),
    Stop(Event<[u32; 3]>, u32),
}

pub struct Hobgoblin {
    pub outputs: pulse::Outputs,
    queue: EventQueue<Sample, 64>,
    active: bool,
    inputs: Option<u8>,
    next_sample: u64,
    pub dropped: u32,
}

impl Default for Hobgoblin {
    fn default() -> Self {
        Self {
            outputs: pulse::Outputs::new(),
            queue: EventQueue::new(),
            active: false,
            inputs: None,
            next_sample: 0,
            dropped: 0,
        }
    }
}

fn train<const I: usize>(state: &mut Board, value: [u32; 3]) -> Applied<[u32; 3]> {
    if state.app.outputs.train(I, value, state.counter) {
        value.into()
    } else {
        Applied::error()
    }
}

macro_rules! output {
    ($addr:literal, $method:ident) => {
        Register::new(
            $addr,
            const {
                &Handlers::new(
                    None,
                    Some(|s: &mut Board, mask: u8| {
                        s.app.outputs.$method(mask);
                        mask.into()
                    }),
                )
            },
        )
    };
}

macro_rules! pulse_train {
    ($index:literal) => {
        Register::new(
            38 + $index,
            const { &Handlers::new(None, Some(train::<$index>)) },
        )
    };
}

fn enable(state: &mut Board, mask: u8) -> Applied<u8> {
    if state.app.outputs.enable(mask) {
        mask.into()
    } else {
        Applied::error()
    }
}

impl Application for Hobgoblin {
    const NAME: &'static str = "Hobgoblin";
    const IDENTITY: Identity = {
        let mut version = Version::new(
            SemanticVersion::new(2, 0, 0),
            SemanticVersion::new(0, 2, 0),
            SemanticVersion::new(1, 0, 0),
            *b"RST",
        );
        version.interface_hash = *include_bytes!(concat!(env!("OUT_DIR"), "/interface.bin"));
        Identity::new(123, version)
    };
    const REGISTERS: &'static [Register<'static, Board>] = &device_registers![
        Register::new(32, const { &Handlers::<Board, u8>::new(None, None) }),
        output!(33, set),
        output!(34, clear),
        output!(35, toggle),
        output!(36, state),
        Register::new(37, const { &Handlers::<Board, [u16; 3]>::new(None, None) }),
        pulse_train!(0),
        pulse_train!(1),
        pulse_train!(2),
        pulse_train!(3),
        pulse_train!(4),
        pulse_train!(5),
        pulse_train!(6),
        pulse_train!(7),
        Register::new(46, const { &Handlers::new(None, Some(enable)) }),
    ];

    fn mode_changed(&mut self, active: bool, now: u64) {
        self.active = active;
        self.inputs = None;
        self.next_sample = now + 80_000;
        if !active {
            self.outputs = pulse::Outputs::new();
            self.queue = EventQueue::new();
        }
    }

    fn next_event(&mut self, output: &mut [u8]) -> Option<usize> {
        loop {
            return match self.queue.pop()? {
                Sample::Digital(event) => event.encode(output).ok(),
                Sample::Analog(event) => event.encode(output).ok(),
                Sample::Stop(event, generation) => {
                    let index = usize::from(event.address - 38);
                    if self.outputs.hardware_generation(index) != generation {
                        continue;
                    }
                    event.encode(output).ok()
                }
            };
        }
    }
}

impl Hobgoblin {
    /// Service outputs regardless of mode. Drop new events under USB backpressure.
    pub fn service(
        &mut self,
        clock: &ClockRegisters,
        now: u64,
        inputs: u8,
        adc: impl FnOnce() -> [u16; 3],
    ) {
        let mut emit = |sample| {
            if self.active && self.queue.push(sample).is_err() {
                self.dropped = self.dropped.saturating_add(1);
            }
        };
        self.outputs.update(now, |index, time| {
            emit(Sample::Digital(Event {
                address: 33,
                timestamp: clock.capture(time),
                value: 1 << index,
            }));
        });
        while let Some((index, value, time)) = self.outputs.take_timed_stop() {
            emit(Sample::Stop(
                Event {
                    address: 38 + index as u8,
                    timestamp: clock.capture(time.unwrap_or(now)),
                    value,
                },
                self.outputs.hardware_generation(index),
            ));
        }
        if !self.active {
            return;
        }
        if self
            .inputs
            .replace(inputs)
            .is_some_and(|last| last != inputs)
        {
            emit(Sample::Digital(Event {
                address: 32,
                timestamp: clock.capture(now),
                value: inputs,
            }));
        }
        if now >= self.next_sample {
            self.next_sample += ((now - self.next_sample) / 4_000 + 1) * 4_000;
            emit(Sample::Analog(Event {
                address: 37,
                timestamp: clock.capture(now),
                value: adc(),
            }));
        }
    }
}

#[cfg(test)]
mod tests;
