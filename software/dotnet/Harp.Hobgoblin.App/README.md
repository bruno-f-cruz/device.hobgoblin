# Harp Hobgoblin dashboard

Run from the repository root with the .NET 8 SDK.

```sh
dotnet run --project software/dotnet/Harp.Hobgoblin.App
```

Open the printed localhost URL in desktop Chrome or Edge. Select **Connect**, then choose the Hobgoblin USB serial port. The app checks the device identity and switches it to Active mode.

The browser session uses the generated `Harp.Hobgoblin` bindings for all device payloads and Web Serial for transport. The shared app design and the browser Harp transport come from [the Commutator app](https://github.com/harp-tech/device.commutator/tree/091f37e9354aef30d59c75408e94495633de7061/software/dotnet/Harp.Commutator.App). The transport originated in [Harp Toolkit Web](https://github.com/harp-tech/toolkit-web). The published app includes the [shared MIT notice](wwwroot/licenses/Harp-MIT.txt).

The documentation build publishes the app under `/app/` using `docs/publish-app.ps1`. The published site requires HTTPS or localhost for Web Serial.

## First bench check

Use the Rust firmware build for the connected Pico or Pico 2. Connect in the dashboard and check that the analog traces begin streaming. Drive a digital input high and low and confirm that both the indicator and timeline change. On an unloaded output, click the output tile to toggle it high and low. In Advanced, run three pulses using a 10,000 µs width and 50,000 µs period. Expect three High pulses on the output trace before it returns Low. Disable pulse-start reporting for that output, select **Apply reporting**, and repeat to check the reporting control. Start and stop a continuous train, then verify the output returns to its sampled level. Unplug and reconnect the device to check that Active mode and streaming resume in a fresh timeline.
