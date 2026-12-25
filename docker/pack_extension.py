#!/usr/bin/env python3
"""Packs the extension as a CRX3 and writes what Chromium needs to install it.

Usage: pack_extension.py SOURCE VERSION OUT. The signing key lives only for the
length of this run, so every image has its own extension id."""
import hashlib
import io
import json
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

HOST = "io.doghot.browser"


def field(number, data):
    """A length-delimited protobuf field."""
    out = b""
    for value in ((number << 3) | 2, len(data)):
        while value > 127:
            out += bytes([value & 127 | 128])
            value >>= 7
        out += bytes([value])
    return out + data


def openssl(*args, data=None):
    return subprocess.run(["openssl", *args], input=data, check=True, capture_output=True).stdout


def pack(files):
    """The CRX3 of `files` and the id Chromium gives it."""
    body = io.BytesIO()
    with zipfile.ZipFile(body, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data in sorted(files.items()):
            archive.writestr(name, data)
    with tempfile.TemporaryDirectory() as folder:
        key = str(Path(folder) / "key.pem")
        openssl("genrsa", "-out", key, "2048")
        public = openssl("rsa", "-in", key, "-pubout", "-outform", "DER")
        raw = hashlib.sha256(public).digest()[:16]
        signed = field(1, raw)
        message = b"CRX3 SignedData\0" + struct.pack("<I", len(signed)) + signed + body.getvalue()
        signature = openssl("dgst", "-sha256", "-sign", key, data=message)
    header = field(2, field(1, public) + field(2, signature)) + field(10000, signed)
    crx = b"Cr24" + struct.pack("<II", 3, len(header)) + header + body.getvalue()
    return crx, "".join(chr(ord("a") + int(digit, 16)) for digit in raw.hex())


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n")


def main(source, version, out):
    source, out = Path(source), Path(out)
    files = {path.name: path.read_bytes() for path in source.iterdir() if path.is_file()}
    manifest = json.loads(files["manifest.json"])
    manifest["version"] = version
    files["manifest.json"] = json.dumps(manifest).encode()
    crx, ident = pack(files)
    packed = out / "usr/share/doghot/extension.crx"
    packed.parent.mkdir(parents=True, exist_ok=True)
    packed.write_bytes(crx)
    write(out / f"usr/share/chromium/extensions/{ident}.json",
          {"external_crx": "/usr/share/doghot/extension.crx", "external_version": version})
    write(out / f"etc/chromium/native-messaging-hosts/{HOST}.json",
          {"name": HOST, "description": "doghot", "path": "/usr/local/bin/doghot", "type": "stdio",
           "allowed_origins": [f"chrome-extension://{ident}/"]})
    write(out / "etc/chromium/extension-policy.json",
          {"ExtensionInstallAllowlist": [ident], "NativeMessagingAllowlist": [HOST],
           # Typing an address must not load it ahead or send it to the search engine.
           "NetworkPredictionOptions": 2, "SearchSuggestEnabled": False})
    print(ident)


if __name__ == "__main__":
    main(*sys.argv[1:])
