import sys, pathlib

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
what = ["ships to Lisbon on Monday morning", "waits for a new delivery address", "was refunded in full yesterday",
        "needs a signature at the door", "is packed and ready for pickup", "was delayed by a customs check",
        "has two items out of stock", "goes to Ljubljana by train", "was paid with a gift card",
        "asks for plain brown paper", "left the warehouse at noon", "returns because of a wrong size",
        "costs forty two euros total", "is a birthday present for June", "was split into three parcels",
        "uses the slower green route", "has a damaged outer box", "waits for the blue variant",
        "arrives before the holidays", "was moved to next week", "includes a printed invoice",
        "is held at the post office", "goes out with the evening van", "was closed without any issue"]
lines = [f"Order {4101 + i} {w}" for i, w in enumerate(what)]

(out / "doc.txt").write_text("\n".join(lines) + "\n")
p = lambda xs: "".join(f"<p>{x}</p>" for x in xs)
(out / "page.html").write_text(
    '<!doctype html><meta charset="utf-8"><title>Shipping board</title>'
    '<style>body{font:17px -apple-system,sans-serif;margin:20px}p{margin:8px 0}td{padding:4px 12px 4px 0}</style>'
    '<h1>Shipping board</h1><p><input value="Search orders"> <input type="password" value="SECRETPW9931"> '
    '<a href="#t">Track the parcel</a> <button>Approve refund</button></p>'
    + p(lines[:8]) + "<ul>" + "".join(f"<li>{x}</li>" for x in lines[8:12]) + "</ul><table>"
    + "".join(f"<tr><td>{x}</td><td>open</td></tr>" for x in lines[12:18]) + "</table>" + p(lines[18:]))
(out / "mail.eml").write_text(
    "From: Ana Novak <ana@mail.test>\nTo: Sam <sam@mail.test>\nSubject: Shipping board\n"
    "Date: Wed, 23 Dec 2026 10:00:00 +0000\nMIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8\n\n"
    + "\n".join(lines) + "\n")

# a folder an IDE shows as one long tree, and the same as a Swift package for Xcode
big = out / "big" / "Sources" / "Big"
big.mkdir(parents=True, exist_ok=True)
for i in range(1, 3001):
    (big / f"File{i:04d}.swift").write_text(f"let value{i:04d} = {i}\n")
(out / "big" / "Package.swift").write_text(
    '// swift-tools-version:5.9\nimport PackageDescription\nlet package = Package(name: "Big", targets: [.target(name: "Big")])\n')
