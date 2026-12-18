#!/usr/bin/env python3
"""Chrome native-messaging host forwarding JSON lines to a configured Unix socket."""
import json
import os
import socket
import struct
import sys

SOCKET = os.environ.get("DOGHOT_REST_SOCKET", "/run/doghot/rest.sock")


def read_message():
    size = sys.stdin.buffer.read(4)
    if len(size) != 4:
        return None
    length = struct.unpack("<I", size)[0]
    data = sys.stdin.buffer.read(length)
    return json.loads(data) if len(data) == length else None


def write_message(value):
    data = json.dumps(value).encode()
    sys.stdout.buffer.write(struct.pack("<I", len(data)) + data)
    sys.stdout.buffer.flush()


def main():
    while True:
        message = read_message()
        if message is None:
            return
        try:
            with socket.socket(socket.AF_UNIX) as sock:
                sock.connect(SOCKET)
                sock.sendall(json.dumps(message).encode() + b"\n")
            write_message({"ok": True})
        except OSError as error:
            write_message({"ok": False, "error": str(error)})


if __name__ == "__main__":
    main()
