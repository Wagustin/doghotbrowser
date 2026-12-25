"""Packs an extension as CRX3 with a new key; returns its id."""
import base64
import hashlib
import io
import json
import struct
import subprocess
import zipfile


def field(number, data):
    out = b""
    for value in ((number << 3) | 2, len(data)):
        while value > 127:
            out += bytes([value & 127 | 128])
            value >>= 7
        out += bytes([value])
    return out + data


def pack(files, manifest, crx, folder, key):
    subprocess.run(["openssl", "genrsa", "-out", key, "2048"], check=True, capture_output=True)
    public = subprocess.run(["openssl", "rsa", "-in", key, "-pubout", "-outform", "DER"],
                            check=True, capture_output=True).stdout
    raw = hashlib.sha256(public).digest()[:16]
    files = {**files, "manifest.json": json.dumps({**manifest, "key": base64.b64encode(public).decode()})}
    folder.mkdir(parents=True)
    body = io.BytesIO()
    with zipfile.ZipFile(body, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, text in files.items():
            archive.writestr(name, text)
            (folder / name).write_text(text)
    signed = field(1, raw)
    message = b"CRX3 SignedData\0" + struct.pack("<I", len(signed)) + signed + body.getvalue()
    signature = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key], input=message,
                               check=True, capture_output=True).stdout
    header = field(2, field(1, public) + field(2, signature)) + field(10000, signed)
    crx.write_bytes(b"Cr24" + struct.pack("<II", 3, len(header)) + header + body.getvalue())
    return "".join(chr(ord("a") + int(c, 16)) for c in raw.hex())
