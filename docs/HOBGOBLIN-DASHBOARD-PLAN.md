# Hobgoblin dashboard plan

## 1. Reuse the Commutator app shell

Create `software/dotnet/Harp.Hobgoblin.App` as a .NET 8 Blazor WebAssembly project. Reuse the Harp header, Basic and Advanced navigation, connection bar, cards, responsive layout, and light and dark themes. Put the live timeline in the main panel where the Commutator has its rotor view. Use the same browser USB workflow with `BFC.WebSerial`, desktop Chrome or Edge, and HTTPS or localhost. Preserve the license notices for reused code and assets. [Commutator app at `091f37e`](https://github.com/harp-tech/device.commutator/tree/091f37e9354aef30d59c75408e94495633de7061/software/dotnet/Harp.Commutator.App)

## 2. Connect through the generated C# interface

- Add a project reference to `Harp.Hobgoblin`. Adapt the Commutator’s `HarpConnection` and `AsyncHarpStreamReader` for browser transport and frame handling. Use `Device.Generated.cs` for register addresses and types, typed payloads and masks, `FromPayload` for writes, and `GetPayload` or `GetTimestampedPayload` for reads and events. `AsyncDevice.Generated.cs` uses the desktop serial transport, so the browser session will use the generated message helpers over Web Serial. Check that the project reference builds and publishes for WebAssembly before developing the dashboard.
- Handle core Harp registers internally. Assert DTR when opening the port and verify `Device.WhoAmI` before issuing Harp writes. Subscribe to incoming messages, then set `OperationControl` to Active with events and command replies enabled on every successful connection. Wait for activation before marking the dashboard ready and initialize it using typed readbacks. Represent missing readings as unknown until data arrives. Keep a readback from replacing a newer event.
- Use one session and one set of generated bindings for both firmware implementations. Base dashboard behavior on the Hobgoblin register contract.
- Serialize commands, surface device rejections and timeouts, and refresh affected state after an ambiguous result. Avoid automatically retrying commands such as Toggle or Start after a timeout. Cancel pending work and close the port on disconnect, clear the live state, and start a fresh timeline on reconnect.

## 3. Organize controls by task

| View | What the operator sees or does | Generated register classes |
| --- | --- | --- |
| Basic · Digital inputs | Live High or Low indicators for GP2, GP3, GP12, GP13 and GP14 | `DigitalInputState` |
| Basic · Analog inputs | Latest 12-bit ADC counts and live traces for GP26–GP28 (ADC 0–2) | `AnalogData` |
| Basic · Digital outputs | Toggle each of GP15–GP22 from its state tile. Seed and refresh output levels from device readback and show when a train is active. | `DigitalOutputToggle`, `DigitalOutputState` |
| Advanced · Pulse trains | Select an output, enter width and period in microseconds, choose a finite count or Continuous, then Start or Stop. Show the confirmed configuration and when the train stops. A Stop sends zero width with the current period and count. | `PulseTrainGP15` through `PulseTrainGP22` |
| Advanced · Pulse reporting | Choose which channels report pulse starts and apply the mask in one write. | `PulseEventEnable` |

Validate numeric bounds, width relative to period, and the documented timing and reporting limits. Account for the fast continuous mode on GP18, GP20 and GP22 with reporting disabled and the device-wide pulse-event rate limit. Keep the device’s reply authoritative and preserve the confirmed state when a write is rejected. See [the device guide](articles/device.md) and [the register schema](../device.yml).

## 4. Plot device events on a shared timeline

- Use Harp timestamps across all lanes. Plot the three ADC channels as line traces and the five digital inputs as steps. Use a timestamped input snapshot to initialize steps when available.
- Show output readbacks as High/Low steps. On each reported pulse start, draw a High step for the configured width. Use stop notifications and confirmed output levels to end the trace early when a pulse train is interrupted. Indicate when start reporting is disabled and leave gaps across interrupted sessions or clock resets.
- Provide channel visibility, a rolling window, and pause and resume. Keep time-bounded buffers with a hard size limit, batch chart redraws independently of serial ingestion, and preserve visible analog peaks and brief digital changes when rendering a dense window. Pausing the view will keep acquisition running.

## 5. Verify and publish

- Check the UI against Commutator at desktop and narrow widths in both themes. Verify the static publish under the docs `/app/` path and add a launch link and connection instructions to the Hobgoblin docs.
- Exercise every mapping with generated Harp messages, including combined masks, rejected writes, and command replies arriving alongside events. Test timeline ordering, clock discontinuities, and sustained input at 250 ADC samples per second plus pulse events near the firmware’s reporting limit.
- Bench-test activation and event delivery on connect and reconnect, each digital and analog input, each output and the reporting mask write, finite and continuous pulses, and event masking. Compare timestamps and event counts against a known signal and check the published app in Chrome and Edge. Run the same checks on either firmware build available on the bench. Running them on both gives additional coverage of USB lifecycle, timing, and streaming behavior across implementations.

## Proposed first-release scope

Cover Hobgoblin I/O and pulse-train functionality in `device.yml`. Keep common Harp register operations behind the scenes. Start with live inspection in one connected browser session and a bounded in-memory history.
