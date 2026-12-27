#![no_std]
#![no_main]

use embassy_executor::Spawner;
use hobgoblin::{Hobgoblin, pins::Pins};
use panic_halt as _;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let (mut pins, usb, uart, rx) = Pins::new(embassy_rp::init(Default::default()));
    harp_rp::run_synced::<Hobgoblin>(usb, uart, rx, 10, |device, events| {
        device.service(events, pins.inputs(), || pins.sample());
        pins.drive(&device.outputs);
    })
    .await;
}
