import sys

from harp import serial
from harp.device import client, hobgoblin

with serial.open_device(client.Device, port=sys.argv[1]) as device:
    print(device.read(hobgoblin.HelloWorld).payload)
