#!/usr/bin/env python3
"""Generates the PDF test fixtures in this directory.

Run from anywhere: `python3 tests/fixtures/make_fixtures.py`. The output is
deterministic, so re-running it leaves the committed files unchanged.

- three-pages.pdf: three pages, each with a large filled square in the middle
  of the page (red, green, blue) and a "Page N" label. Pages 1 and 2 are US
  Letter portrait; page 3 is a Letter page with /Rotate 90, so it displays as
  landscape (792 x 612 points).
- encrypted.pdf: one page protected with the standard security handler
  (RC4, 40-bit, revision 2); user password "secret", owner password "owner".

Only the Python standard library is used.
"""

import hashlib
from pathlib import Path

HERE = Path(__file__).resolve().parent

LETTER = (612, 792)

# (fill colour as RGB 0..1, rotation) for each page of three-pages.pdf.
PAGES = [((1, 0, 0), 0), ((0, 0.6, 0), 0), ((0, 0, 1), 90)]

PADDING = bytes.fromhex(
    "28bf4e5e4e758a4164004e56fffa01082e2e00b6d0683e802f0ca9fe6453697a"
)


def page_content(number, rgb):
    """A content stream: a square centred on the Letter page, plus a label."""
    width, height = LETTER
    side = 300
    x = (width - side) / 2
    y = (height - side) / 2
    r, g, b = rgb
    return (
        f"{r} {g} {b} rg\n"
        f"{x:g} {y:g} {side} {side} re f\n"
        "0 0 0 rg\n"
        "BT /F1 36 Tf 72 700 Td "
        f"(Page {number}) Tj ET\n"
    ).encode("ascii")


def build(objects, trailer_extra=b""):
    """Serialises numbered objects (1-based) into a PDF with a valid xref."""
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode("ascii") + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n".encode("ascii")
    out += b"0000000000 65535 f \n"
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode("ascii")
    out += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R ".encode("ascii")
        + trailer_extra
        + f">>\nstartxref\n{xref}\n%%EOF\n".encode("ascii")
    )
    return bytes(out)


def stream(data):
    return f"<< /Length {len(data)} >>\nstream\n".encode("ascii") + data + b"\nendstream"


def three_pages():
    # 1 catalog, 2 pages, 3 font, then (page, content) pairs.
    count = len(PAGES)
    kids = " ".join(f"{4 + 2 * i} 0 R" for i in range(count))
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {count} >>".encode("ascii"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for i, (rgb, rotate) in enumerate(PAGES):
        page = (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {LETTER[0]} {LETTER[1]}] "
            f"/Rotate {rotate} /Resources << /Font << /F1 3 0 R >> >> "
            f"/Contents {5 + 2 * i} 0 R >>"
        ).encode("ascii")
        objects += [page, stream(page_content(i + 1, rgb))]
    return build(objects)


def rc4(key, data):
    s = list(range(256))
    j = 0
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) % 256
        s[i], s[j] = s[j], s[i]
    i = j = 0
    out = bytearray()
    for byte in data:
        i = (i + 1) % 256
        j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        out.append(byte ^ s[(s[i] + s[j]) % 256])
    return bytes(out)


def pad(password):
    return (password.encode("latin-1") + PADDING)[:32]


def encrypted():
    """Standard security handler, revision 2 (PDF 1.7 spec, 7.6.3)."""
    user, owner = "secret", "owner"
    permissions = -44
    file_id = hashlib.md5(b"mahku-docs encrypted fixture").digest()

    owner_key = hashlib.md5(pad(owner)).digest()[:5]
    o_value = rc4(owner_key, pad(user))
    key = hashlib.md5(
        pad(user)
        + o_value
        + permissions.to_bytes(4, "little", signed=True)
        + file_id
    ).digest()[:5]
    u_value = rc4(key, PADDING)

    def object_key(number):
        return hashlib.md5(key + number.to_bytes(3, "little") + b"\0\0").digest()[:10]

    content = rc4(object_key(5), page_content(1, (1, 0, 0)))
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [4 0 R] /Count 1 >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {LETTER[0]} {LETTER[1]}] "
            "/Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R >>"
        ).encode("ascii"),
        stream(content),
        (
            f"<< /Filter /Standard /V 1 /R 2 /O <{o_value.hex()}> "
            f"/U <{u_value.hex()}> /P {permissions} >>"
        ).encode("ascii"),
    ]
    trailer = f"/Encrypt 6 0 R /ID [<{file_id.hex()}> <{file_id.hex()}>] ".encode("ascii")
    return build(objects, trailer)


def main():
    for name, data in [("three-pages.pdf", three_pages()), ("encrypted.pdf", encrypted())]:
        (HERE / name).write_bytes(data)
        print(f"wrote {HERE / name} ({len(data)} bytes)")


if __name__ == "__main__":
    main()
