# Hello, world register demo (under 10 minutes)

Run from the repository root. The local tool manifest already exists at `.config/dotnet-tools.json`.

```text
dotnet tool install --local harp.toolkit --version 0.6.2 --tool-manifest .config/dotnet-tools.json
dotnet harp.toolkit generate interface csharp -o software/dotnet/Harp.Hobgoblin
dotnet harp.toolkit generate interface python --package -o software/python/src/harp/device/hobgoblin
dotnet harp.toolkit generate documentation docfx device.yml -o artifacts/docs/registers
```

Show the source and generated diffs:

```text
git --no-pager diff main...HEAD -- device.yml firmware/src/main.cpp
git --no-pager diff -- software/dotnet/Harp.Hobgoblin software/python/src/harp/device/hobgoblin/__init__.py
```

To build a Pico UF2 before the talk, initialize the submodule and point CMake at your Pico SDK (use a recent CMake with C++23 support):

```text
git submodule update --init --recursive
cmake -S firmware -B artifacts/demo-firmware -G Ninja -DPICO_BOARD=pico -DPICO_SDK_PATH=/path/to/pico-sdk
cmake --build artifacts/demo-firmware
```

The output is `artifacts/demo-firmware/hobgoblin.uf2`. Flash it, then read the register (replace `COM3` with your port):

```text
uv run --with ./software/python --with harp-serial python demo/hello_world.py COM3
```

The expected output is `hello, world`. Generated interfaces are absent from this branch, so generation creates visible diffs.
