dotnet tool install --local harp.toolkit --version 0.6.2 --tool-manifest .config/dotnet-tools.json
dotnet harp.toolkit generate interface csharp -o software/dotnet/Harp.Hobgoblin
dotnet harp.toolkit generate interface python --package -o software/python/src/harp/device/hobgoblin
dotnet harp.toolkit generate documentation docfx device.yml -o artifacts/docs/registers
git --no-pager diff main...HEAD -- device.yml firmware/src/main.cpp
git --no-pager diff -- software/dotnet/Harp.Hobgoblin software/python/src/harp/device/hobgoblin/__init__.py
git submodule update --init --recursive
cmake -S firmware -B artifacts/demo-firmware -G Ninja -DPICO_BOARD=pico -DPICO_SDK_PATH=/path/to/pico-sdk
cmake --build artifacts/demo-firmware
uv run --with ./software/python --with harp-serial python demo/hello_world.py COM3
