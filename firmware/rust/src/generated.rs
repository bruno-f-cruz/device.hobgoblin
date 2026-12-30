//! Mock generator output for device.yml, written by hand to exercise the API.
//! Keep board behavior in lib.rs. No generator runs during the build.

use harp_device::events::Event;
use harp_device::identity::{Identity, SemanticVersion, Version};
use harp_device::messages::SendError;
use harp_device::runtime::{Application, Events, Message, State};
use harp_device::timing::HasClock;
use harp_device::{Applied, Handlers, Register, device_registers};
use harp_protocol::{Error, Timestamp};

use crate::Hobgoblin;

type Board = State<Hobgoblin>;

#[derive(Clone, Copy)]
pub struct PulseTrain {
    pub width_us: u32,
    pub period_us: u32,
    pub count: u32,
}

impl From<[u32; 3]> for PulseTrain {
    fn from([width_us, period_us, count]: [u32; 3]) -> Self {
        Self {
            width_us,
            period_us,
            count,
        }
    }
}

impl From<PulseTrain> for [u32; 3] {
    fn from(value: PulseTrain) -> Self {
        [value.width_us, value.period_us, value.count]
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Output {
    GP15,
    GP16,
    GP17,
    GP18,
    GP19,
    GP20,
    GP21,
    GP22,
}

impl Output {
    pub const ALL: [Self; 8] = [
        Self::GP15,
        Self::GP16,
        Self::GP17,
        Self::GP18,
        Self::GP19,
        Self::GP20,
        Self::GP21,
        Self::GP22,
    ];

    pub fn mask(self) -> u8 {
        1 << self as u8
    }
}

/// Callbacks for the application registers. Every register can be read.
/// A write callback that returns false rejects the write.
pub trait DeviceHandlers {
    fn read_digital_input_state(&self) -> u8;
    fn read_digital_output_set(&self) -> u8;
    fn read_digital_output_clear(&self) -> u8;
    fn read_digital_output_toggle(&self) -> u8;
    fn read_digital_output_state(&self) -> u8;
    fn read_analog_data(&self) -> [u16; 3];
    fn read_pulse_train(&self, line: Output) -> PulseTrain;
    fn read_pulse_event_enable(&self) -> u8;
    fn digital_output_set(&mut self, mask: u8);
    fn digital_output_clear(&mut self, mask: u8);
    fn digital_output_toggle(&mut self, mask: u8);
    fn digital_output_state(&mut self, mask: u8);
    fn pulse_train(&mut self, line: Output, value: PulseTrain, now_us: u64) -> bool;
    fn pulse_event_enable(&mut self, mask: u8) -> bool;
    fn mode_changed(&mut self, active: bool, now_us: u64);
    fn is_current(&self, message: &Notification, tag: u32) -> bool;
}

pub enum Notification {
    DigitalInputState(u8),
    DigitalOutputSet(u8),
    AnalogData([u16; 3]),
    PulseTrain(Output, PulseTrain),
}

impl Message for Notification {
    fn encode(self, timestamp: Timestamp, output: &mut [u8]) -> Result<usize, Error> {
        match self {
            Self::DigitalInputState(value) => Event {
                address: 32,
                timestamp,
                value,
            }
            .encode(output),
            Self::DigitalOutputSet(value) => Event {
                address: 33,
                timestamp,
                value,
            }
            .encode(output),
            Self::AnalogData(value) => Event {
                address: 37,
                timestamp,
                value,
            }
            .encode(output),
            Self::PulseTrain(line, train) => Event {
                address: 38 + line as u8,
                timestamp,
                value: <[u32; 3]>::from(train),
            }
            .encode(output),
        }
    }
}

/// Typed publishers work with immediate, captured and deferred delivery.
pub trait Publish {
    fn digital_input_state(&mut self, bits: u8) -> Result<(), SendError>;
    fn digital_output_set(&mut self, bits: u8) -> Result<(), SendError>;
    fn analog_data(&mut self, samples: [u16; 3]) -> Result<(), SendError>;
    fn pulse_train(&mut self, line: Output, value: PulseTrain) -> Result<(), SendError>;
}

impl<const N: usize> Publish for Events<'_, Notification, N> {
    fn digital_input_state(&mut self, bits: u8) -> Result<(), SendError> {
        self.send(Notification::DigitalInputState(bits))
    }

    fn digital_output_set(&mut self, bits: u8) -> Result<(), SendError> {
        self.send(Notification::DigitalOutputSet(bits))
    }

    fn analog_data(&mut self, samples: [u16; 3]) -> Result<(), SendError> {
        self.send(Notification::AnalogData(samples))
    }

    fn pulse_train(&mut self, line: Output, value: PulseTrain) -> Result<(), SendError> {
        self.send(Notification::PulseTrain(line, value))
    }
}

fn read_train<const I: usize>(state: &mut Board) -> Applied<[u32; 3]> {
    <[u32; 3]>::from(state.app.read_pulse_train(Output::ALL[I])).into()
}

fn train<const I: usize>(state: &mut Board, value: [u32; 3]) -> Applied<[u32; 3]> {
    let now = state.counter_us();
    if state.app.pulse_train(Output::ALL[I], value.into(), now) {
        value.into()
    } else {
        Applied::error()
    }
}

macro_rules! output {
    ($addr:literal, $read:ident, $method:ident) => {
        Register::new(
            $addr,
            const {
                &Handlers::new(
                    Some(|s: &mut Board| s.app.$read().into()),
                    Some(|s: &mut Board, mask: u8| {
                        s.app.$method(mask);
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
            const { &Handlers::new(Some(read_train::<$index>), Some(train::<$index>)) },
        )
    };
}

fn enable(state: &mut Board, mask: u8) -> Applied<u8> {
    if state.app.pulse_event_enable(mask) {
        mask.into()
    } else {
        Applied::error()
    }
}

/// The core validates the rate and applies it from the next packet.
fn time_code_baud_rate(state: &mut Board, rate: u32) -> Applied<u32> {
    match state.set_time_code_baud_rate(rate) {
        Ok(()) => rate.into(),
        Err(_) => Applied::error(),
    }
}

impl Application for Hobgoblin {
    type Message = Notification;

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
        Register::new(
            32,
            const {
                &Handlers::new(
                    Some(|s: &mut Board| s.app.read_digital_input_state().into()),
                    None,
                )
            }
        ),
        output!(33, read_digital_output_set, digital_output_set),
        output!(34, read_digital_output_clear, digital_output_clear),
        output!(35, read_digital_output_toggle, digital_output_toggle),
        output!(36, read_digital_output_state, digital_output_state),
        Register::new(
            37,
            const { &Handlers::new(Some(|s: &mut Board| s.app.read_analog_data().into()), None) }
        ),
        pulse_train!(0),
        pulse_train!(1),
        pulse_train!(2),
        pulse_train!(3),
        pulse_train!(4),
        pulse_train!(5),
        pulse_train!(6),
        pulse_train!(7),
        Register::new(
            46,
            const {
                &Handlers::new(
                    Some(|s: &mut Board| s.app.read_pulse_event_enable().into()),
                    Some(enable),
                )
            }
        ),
        Register::new(
            47,
            const {
                &Handlers::new(
                    Some(|s: &mut Board| s.time_code_baud_rate().into()),
                    Some(time_code_baud_rate),
                )
            }
        ),
    ];

    fn mode_changed(&mut self, active: bool, now: u64) {
        DeviceHandlers::mode_changed(self, active, now);
    }

    fn is_current(&self, message: &Notification, tag: u32) -> bool {
        DeviceHandlers::is_current(self, message, tag)
    }
}
