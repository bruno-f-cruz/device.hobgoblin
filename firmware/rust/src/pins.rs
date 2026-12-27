use embassy_rp::adc::{Adc, Blocking, Channel};
use embassy_rp::clocks::clk_sys_freq;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::pac;
use embassy_rp::peripherals::{PIN_5, UART1, USB};
use embassy_rp::pwm::{Config, Pwm, PwmBatch};
use embassy_rp::{Peri, Peripherals};

use crate::pulse::Outputs;

const GPIO_OUTPUT_BITS: [usize; 5] = [0, 1, 2, 4, 6];
const PWM_OUTPUT_BITS: [usize; 3] = [3, 5, 7];
const GPIO_INPUT_PINS: [usize; 5] = [2, 3, 12, 13, 14];

pub struct Pins {
    _digital_inputs: [Input<'static>; 5],
    gpio_outputs: [Output<'static>; 5],
    pwm_outputs: [PwmOutput; 3],
    adc: Adc<'static, Blocking>,
    analog_inputs: [Channel<'static>; 3],
}

impl Pins {
    pub fn new(
        p: Peripherals,
    ) -> (
        Self,
        Peri<'static, USB>,
        Peri<'static, UART1>,
        Peri<'static, PIN_5>,
    ) {
        // Both RP2040 and RP2350A route these pins to the same PWM slices and ADC channels.
        let pins = Self {
            _digital_inputs: [
                Input::new(p.PIN_2, Pull::Down),
                Input::new(p.PIN_3, Pull::Down),
                Input::new(p.PIN_12, Pull::Down),
                Input::new(p.PIN_13, Pull::Down),
                Input::new(p.PIN_14, Pull::Down),
            ],
            gpio_outputs: [
                Output::new(p.PIN_15, Level::Low),
                Output::new(p.PIN_16, Level::Low),
                Output::new(p.PIN_17, Level::Low),
                Output::new(p.PIN_19, Level::Low),
                Output::new(p.PIN_21, Level::Low),
            ],
            pwm_outputs: [
                PwmOutput::new(Pwm::new_output_a(p.PWM_SLICE1, p.PIN_18, static_pwm(false))),
                PwmOutput::new(Pwm::new_output_a(p.PWM_SLICE2, p.PIN_20, static_pwm(false))),
                PwmOutput::new(Pwm::new_output_a(p.PWM_SLICE3, p.PIN_22, static_pwm(false))),
            ],
            adc: Adc::new_blocking(p.ADC, Default::default()),
            analog_inputs: [
                Channel::new_pin(p.PIN_26, Pull::None),
                Channel::new_pin(p.PIN_27, Pull::None),
                Channel::new_pin(p.PIN_28, Pull::None),
            ],
        };
        (pins, p.USB, p.UART1, p.PIN_5)
    }

    pub fn inputs(&self) -> u8 {
        let levels = pac::SIO.gpio_in(0).read();
        let mut bits = 0;
        for (index, pin) in GPIO_INPUT_PINS.into_iter().enumerate() {
            bits |= (((levels >> pin) & 1) as u8) << index;
        }
        bits
    }

    pub fn sample(&mut self) -> [u16; 3] {
        self.analog_inputs
            .each_mut()
            .map(|input| self.adc.blocking_read(input).unwrap_or(0))
    }

    pub fn drive(&mut self, outputs: OutputLevels) {
        for (output, bit) in self.gpio_outputs.iter_mut().zip(GPIO_OUTPUT_BITS) {
            output.set_level(Level::from((outputs.level & (1 << bit)) != 0));
        }
        for (output, waveform) in self.pwm_outputs.iter_mut().zip(outputs.waveforms) {
            output.drive(waveform);
        }
    }
}

/// The pin state for one service pass, copied from the application state.
pub struct OutputLevels {
    level: u8,
    waveforms: [Waveform; 3],
}

impl OutputLevels {
    pub fn from_outputs(outputs: &Outputs) -> Self {
        let level = outputs.level();
        Self {
            level,
            waveforms: PWM_OUTPUT_BITS.map(|bit| match outputs.hardware(bit) {
                Some([width_us, period_us, _]) => Waveform::Train {
                    width_us,
                    period_us,
                    generation: outputs.hardware_generation(bit),
                },
                None => Waveform::Level((level & (1 << bit)) != 0),
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Waveform {
    Level(bool),
    Train {
        width_us: u32,
        period_us: u32,
        generation: u32,
    },
}

struct PwmOutput {
    pwm: Pwm<'static>,
    waveform: Waveform,
}

impl PwmOutput {
    fn new(pwm: Pwm<'static>) -> Self {
        Self {
            pwm,
            waveform: Waveform::Level(false),
        }
    }

    fn drive(&mut self, waveform: Waveform) {
        if self.waveform == waveform {
            return;
        }
        self.waveform = waveform;

        let mut config = match waveform {
            Waveform::Level(high) => static_pwm(high),
            Waveform::Train {
                width_us,
                period_us,
                ..
            } => train_pwm(width_us, period_us),
        };
        config.enable = false;

        // TOP and compare writes take effect immediately while the slice is stopped.
        PwmBatch::set_enabled(false, |batch| batch.enable(&self.pwm));
        self.pwm.set_config(&config);
        self.pwm.set_counter(config.top);
        PwmBatch::set_enabled(true, |batch| batch.enable(&self.pwm));
    }
}

fn static_pwm(high: bool) -> Config {
    let mut config = Config::default();
    config.top = 0;
    config.compare_a = u16::from(high);
    config
}

fn train_pwm(width_us: u32, period_us: u32) -> Config {
    if width_us == 0 || width_us > period_us {
        return static_pwm(false);
    }
    if width_us == period_us {
        return static_pwm(true);
    }

    let clock_hz = u64::from(clk_sys_freq());
    let period_cycles = u64::from(period_us) * clock_hz / 1_000_000;
    // Leave room for TOP + 1 in the 16-bit compare register.
    let divider = period_cycles.div_ceil(u64::from(u16::MAX));
    if divider == 0 || divider > u64::from(u8::MAX) {
        return static_pwm(false);
    }
    let width_cycles = u64::from(width_us) * clock_hz / 1_000_000;
    let mut config = Config::default();
    config.divider = (divider as u8).into();
    config.top = (period_cycles / divider - 1) as u16;
    config.compare_a = (width_cycles / divider) as u16;
    config
}
