use super::*;
use harp_device::runtime::Device;
use harp_protocol::{Frame, MessageKind, decode_prefix};

type Link = Device<Hobgoblin>;

fn exchange<'a>(device: &'a mut Link, request: &[u8]) -> Frame<'a> {
    let mut sum = 0u8;
    for &byte in request {
        sum = sum.wrapping_add(byte);
        assert!(device.receive(byte, 0).is_none());
    }
    decode_prefix(device.receive(sum, 0).unwrap()).unwrap().0
}

fn tick(device: &mut Link, now: u64, inputs: u8) {
    device.service(now, |app, events| {
        app.service(events, inputs, || [1, 2, 4095])
    });
}

fn event(device: &mut Link, address: u8) -> Frame<'_> {
    let frame = decode_prefix(device.next_event(0).unwrap()).unwrap().0;
    assert_eq!(frame.message_type.kind, MessageKind::Event);
    assert_eq!(frame.address, address);
    frame
}

#[test]
fn reports_identity_and_obeys_declared_access() {
    let mut device = Link::new(0);
    let id = exchange(&mut device, &[1, 4, 0, 255, 2]);
    assert_eq!(id.payload.as_bytes(), &[123, 0]);
    for address in 32..=46 {
        let ty = match address {
            37 => 2,
            38..=45 => 4,
            _ => 1,
        };
        assert!(
            exchange(&mut device, &[1, 4, address, 255, ty])
                .message_type
                .error
        );
    }
    assert!(
        exchange(&mut device, &[2, 5, 32, 255, 1, 1])
            .message_type
            .error
    );
    for (addr, mask, expected) in [(36, 3, 3), (33, 4, 7), (34, 1, 6), (35, 2, 4)] {
        let reply = exchange(&mut device, &[2, 5, addr, 255, 1, mask]);
        assert_eq!(reply.payload.as_bytes(), &[mask]);
        assert_eq!(device.app().outputs.level(), expected);
    }
}

#[test]
fn captures_inputs_and_analog_then_clears_on_standby() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    tick(&mut device, 0, 0);
    tick(&mut device, 79_999, 17);
    assert_eq!(event(&mut device, 32).payload.as_bytes(), &[17]);
    assert!(device.next_event(0).is_none());
    tick(&mut device, 80_000, 17);
    assert_eq!(
        event(&mut device, 37).payload.as_bytes(),
        &[1, 0, 2, 0, 255, 15]
    );
    tick(&mut device, 84_000, 17);
    exchange(&mut device, &[2, 5, 36, 255, 1, 255]);
    exchange(&mut device, &[2, 5, 10, 255, 1, 0]);
    assert_eq!(device.app().outputs.level(), 0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    assert!(device.next_event(0).is_none());
}

#[test]
fn pulse_reports_rise_and_completion_and_direct_writes_cancel() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    let start = [2, 16, 45, 255, 4, 100, 0, 0, 0, 232, 3, 0, 0, 1, 0, 0, 0];
    assert_eq!(
        exchange(&mut device, &start).payload.as_bytes(),
        &start[5..]
    );
    tick(&mut device, 0, 0);
    assert_eq!(event(&mut device, 33).payload.as_bytes(), &[128]);
    tick(&mut device, 100, 0);
    assert_eq!(
        event(&mut device, 45).payload.as_bytes(),
        &[0, 0, 0, 0, 232, 3, 0, 0, 1, 0, 0, 0]
    );
    exchange(&mut device, &[2, 5, 46, 255, 1, 0]);
    exchange(&mut device, &start);
    tick(&mut device, 101, 0);
    assert!(device.next_event(101).is_none());
    exchange(&mut device, &[2, 5, 34, 255, 1, 128]);
    tick(&mut device, 102, 0);
    assert_eq!(event(&mut device, 45).payload.as_bytes()[0], 0);
    device.disconnect();
    assert_eq!(device.app().outputs.level(), 0);
}

#[test]
fn delayed_delivery_preserves_capture_time_and_is_cancelled_by_disconnect() {
    let mut device = Device::<Hobgoblin, 2>::new(0);
    for byte in [2, 5, 10, 255, 1, 1, 18] {
        device.receive(byte, 0);
    }
    device.service(32, |_, events| {
        events.after(500).analog_data([4, 5, 6]).unwrap();
        events.digital_input_state(3).unwrap();
        assert!(events.digital_input_state(4).is_err());
    });
    assert_eq!(device.dropped_events(), 1);
    assert_eq!(
        decode_prefix(device.next_event(32).unwrap())
            .unwrap()
            .0
            .address,
        32
    );
    device.synchronize(100, 99);
    assert!(device.next_event(531).is_none());
    let frame = decode_prefix(device.next_event(532).unwrap()).unwrap().0;
    assert_eq!(frame.address, 37);
    assert_eq!(frame.timestamp.unwrap().ticks, 1);
    assert_eq!(frame.timestamp.unwrap().seconds, 0);
    assert_eq!(frame.payload.as_bytes(), &[4, 0, 5, 0, 6, 0]);

    device
        .service(600, |_, events| events.after(1).digital_input_state(1))
        .unwrap();
    device.disconnect_at(601);
    for byte in [2, 5, 10, 255, 1, 1, 18] {
        device.receive(byte, 602);
    }
    assert!(device.next_event(603).is_none());
}

#[test]
fn replacement_train_invalidates_a_pending_completion() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    let start = [2, 16, 38, 255, 4, 100, 0, 0, 0, 232, 3, 0, 0, 1, 0, 0, 0];
    exchange(&mut device, &start);
    tick(&mut device, 0, 0);
    tick(&mut device, 100, 0);
    exchange(&mut device, &start);
    assert_eq!(event(&mut device, 33).payload.as_bytes(), &[1]);
    assert!(device.next_event(101).is_none());
}

#[test]
fn captured_and_delayed_events_clear_on_standby() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    let captured = device.capture(32);
    device.service(96, |_, events| {
        events.at(captured).digital_input_state(1).unwrap();
        events.after(500).digital_input_state(2).unwrap();
    });
    assert_eq!(event(&mut device, 32).timestamp, Some(captured));
    exchange(&mut device, &[2, 5, 10, 255, 1, 0]);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    assert!(device.next_event(600).is_none());
}

#[test]
fn first_active_gpio_interrupt_uses_the_standby_baseline() {
    let mut device = Link::new(0);
    device.service(0, |app, events| app.capture_inputs(events, 3));
    device.service(32, |app, events| app.capture_inputs(events, 1));
    assert!(device.next_event(32).is_none());
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    device.service(64, |app, events| app.capture_inputs(events, 5));
    let edge = event(&mut device, 32);
    assert_eq!(edge.timestamp.unwrap().ticks, 2);
    assert_eq!(edge.payload.as_bytes(), &[5]);
}
