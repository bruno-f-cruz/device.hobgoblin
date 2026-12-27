#![no_std]
#![no_main]

use panic_halt as _;

// Cortex-M0+ exposes four logical priorities. The Pico 2's Cortex-M33
// exposes sixteen. Give clock capture the highest priority on each board.
macro_rules! firmware {
    ($clock_priority:literal, $timer_interrupt:ident) => {
        #[rtic::app(
            device = embassy_rp::pac,
            peripherals = false,
            dispatchers = [SWI_IRQ_0, SWI_IRQ_1]
        )]
        mod app {
            use embassy_rp::interrupt::typelevel::{Binding, Handler, USBCTRL_IRQ};
            use embassy_rp::pac::{Interrupt, NVIC_PRIO_BITS};
            use embassy_rp::peripherals::USB;
            use embassy_rp::usb::{Driver, InterruptHandler};
            use embassy_time::{Instant, Timer};
            use harp_device::runtime::Device;
            use harp_rp::{DeviceAccess, SyncReceiver, synchronize_now};
            use hobgoblin::{
                Hobgoblin,
                generated::Publish,
                pins::{OutputLevels, Pins},
            };
            use rtic::Mutex;

            const SERVICE_WAIT_US: u64 = 10;

            struct UsbIrq;
            // SAFETY: RTIC binds USBCTRL_IRQ to usb_interrupt, which calls the HAL handler.
            unsafe impl Binding<USBCTRL_IRQ, InterruptHandler<USB>> for UsbIrq {}

            struct DeviceMutex<M>(M);

            impl<M: Mutex<T = Device<Hobgoblin>>> DeviceAccess<Hobgoblin> for DeviceMutex<M> {
                fn with<R>(&mut self, f: impl FnOnce(&mut Device<Hobgoblin>) -> R) -> R {
                    self.0.lock(f)
                }
            }

            #[shared]
            struct Shared {
                device: Device<Hobgoblin>,
            }

            #[local]
            struct Local {
                usb: Option<Driver<'static, USB>>,
                clock: SyncReceiver,
                pins: Pins,
            }

            #[init]
            fn init(mut cx: init::Context) -> (Shared, Local) {
                let (pins, usb, uart, rx) = Pins::new(embassy_rp::init(Default::default()));
                let usb = Driver::new(usb, UsbIrq);
                let clock = SyncReceiver::new(uart, rx);
                let device = Device::new(Instant::now().as_micros());
                // Inputs are polled and ADC reads are blocking, so these HAL
                // interrupt lines have no enabled sources in this firmware.
                embassy_rp::interrupt::InterruptExt::disable(Interrupt::DMA_IRQ_0);
                embassy_rp::interrupt::InterruptExt::disable(Interrupt::IO_IRQ_BANK0);

                // The HAL timer wakes the service and USB workers.
                let alarm_priority = ((1_u8 << NVIC_PRIO_BITS) - 3) << (8 - NVIC_PRIO_BITS);
                // SAFETY: RTIC keeps interrupts disabled in init. The HAL owns this IRQ.
                unsafe {
                    cx.core
                        .NVIC
                        .set_priority(Interrupt::$timer_interrupt, alarm_priority)
                };

                service::spawn().unwrap();
                usb_worker::spawn().unwrap();
                (
                    Shared { device },
                    Local {
                        usb: Some(usb),
                        clock,
                        pins,
                    },
                )
            }

            #[task(binds = UART1_IRQ, priority = $clock_priority, local = [clock])]
            fn clock_interrupt(cx: clock_interrupt::Context) {
                cx.local.clock.on_interrupt();
            }

            #[task(binds = USBCTRL_IRQ, priority = 2)]
            fn usb_interrupt(_: usb_interrupt::Context) {
                // SAFETY: This function runs only as the bound USBCTRL_IRQ handler.
                unsafe { <InterruptHandler<USB> as Handler<USBCTRL_IRQ>>::on_interrupt() };
            }

            #[task(priority = 2, shared = [device], local = [pins])]
            async fn service(mut cx: service::Context) {
                let pins = cx.local.pins;
                loop {
                    let (outputs, sample_due) = cx.shared.device.lock(|device| {
                        let now = synchronize_now(device);
                        let inputs = pins.inputs();
                        device.service(now, |app, events| {
                            let sample_due = app.service_io(events, inputs);
                            (OutputLevels::from_outputs(&app.outputs), sample_due)
                        })
                    });
                    pins.drive(outputs);

                    if sample_due {
                        let captured = cx.shared.device.lock(|device| {
                            let now = synchronize_now(device);
                            device.capture(now)
                        });
                        let samples = pins.sample();
                        cx.shared.device.lock(|device| {
                            let now = synchronize_now(device);
                            device.service(now, |_, events| {
                                let _ = events.at(captured).analog_data(samples);
                            });
                        });
                    }
                    Timer::after_micros(SERVICE_WAIT_US).await;
                }
            }

            #[task(priority = 1, shared = [device], local = [usb])]
            async fn usb_worker(cx: usb_worker::Context) {
                let usb = cx.local.usb.take().unwrap();
                harp_rp::run_usb_with(usb, DeviceMutex(cx.shared.device)).await;
            }
        }
    };
}

#[cfg(feature = "rp2040")]
firmware!(4, TIMER_IRQ_0);
#[cfg(feature = "rp2350")]
firmware!(16, TIMER0_IRQ_0);
