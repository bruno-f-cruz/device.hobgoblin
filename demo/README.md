dotnet tool install --local harp.toolkit --version 0.6.2 --tool-manifest .config/dotnet-tools.json
dotnet harp.toolkit generate interface csharp -o software/dotnet/Harp.Hobgoblin
dotnet harp.toolkit generate interface python --package -o software/python/src/harp/device/hobgoblin

dotnet harp.toolkit generate documentation docfx device.yml -o artifacts/docs/registers

uv run --with ./software/python --with harp-serial python demo/hello_world.py COM3
