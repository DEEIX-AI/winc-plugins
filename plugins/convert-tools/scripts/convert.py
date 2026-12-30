#!/usr/bin/env python3
import base64
import binascii
import datetime as _dt
import hashlib
import html
import re
import sys
import urllib.parse


def _read() -> str:
    return sys.stdin.read()


def _write(value: str) -> None:
    sys.stdout.write(value)


def _as_bytes(text: str) -> bytes:
    return text.encode("utf-8")


def url_encode(text: str) -> str:
    return urllib.parse.quote(text, safe="")


def url_decode(text: str) -> str:
    return urllib.parse.unquote(text)


def url_encode_url(text: str) -> str:
    return urllib.parse.quote(text, safe=":/?#[]@!$&'()*+,;=%")


def form_url_encode(text: str) -> str:
    return urllib.parse.quote_plus(text, safe="")


def form_url_decode(text: str) -> str:
    return urllib.parse.unquote_plus(text)


def base64_encode(text: str) -> str:
    return base64.b64encode(_as_bytes(text)).decode("ascii")


def base64_decode(text: str) -> str:
    raw = "".join(text.split())
    raw += "=" * (-len(raw) % 4)
    try:
        data = base64.b64decode(raw, validate=False)
    except binascii.Error as exc:
        raise SystemExit(f"base64 decode failed: {exc}")
    return data.decode("utf-8", errors="replace")


def digest(text: str, algorithm: str) -> str:
    return hashlib.new(algorithm, _as_bytes(text)).hexdigest()


def unix_timestamp_to_datetime(text: str) -> str:
    values = re.findall(r"[-+]?\d+(?:\.\d+)?", text.strip())
    if not values:
        raise SystemExit("no unix timestamp found")

    out = []
    for value in values:
        ts = float(value)
        magnitude = abs(ts)
        if magnitude >= 1_000_000_000_000_000_000:
            ts /= 1_000_000_000
        elif magnitude >= 1_000_000_000_000_000:
            ts /= 1_000_000
        elif magnitude >= 1_000_000_000_000:
            ts /= 1_000
        dt = _dt.datetime.fromtimestamp(ts, _dt.datetime.now().astimezone().tzinfo)
        out.append(dt.isoformat(sep=" ", timespec="seconds"))
    return "\n".join(out)


def datetime_to_unix_timestamp(text: str) -> str:
    value = text.strip()
    if not value:
        raise SystemExit("empty datetime")

    normalized = value.replace("Z", "+00:00")
    dt = None
    try:
        dt = _dt.datetime.fromisoformat(normalized)
    except ValueError:
        pass

    if dt is None:
        for fmt in (
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%d %H:%M",
            "%Y-%m-%d",
            "%Y/%m/%d %H:%M:%S",
            "%Y/%m/%d %H:%M",
            "%Y/%m/%d",
        ):
            try:
                dt = _dt.datetime.strptime(value, fmt)
                break
            except ValueError:
                continue

    if dt is None:
        raise SystemExit("datetime parse failed; try 2026-12-30 20:00:00 or ISO-8601")

    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=_dt.datetime.now().astimezone().tzinfo)
    return str(int(dt.timestamp()))


def hex_encode(text: str) -> str:
    return _as_bytes(text).hex()


def hex_decode(text: str) -> str:
    raw = re.sub(r"(?:0x|\\x|[^0-9a-fA-F])", "", text)
    if len(raw) % 2:
        raw = "0" + raw
    try:
        return bytes.fromhex(raw).decode("utf-8", errors="replace")
    except ValueError as exc:
        raise SystemExit(f"hex decode failed: {exc}")


def unicode_escape(text: str) -> str:
    return text.encode("unicode_escape").decode("ascii")


def unicode_unescape(text: str) -> str:
    return text.encode("utf-8").decode("unicode_escape")


OPS = {
    "url-encode": url_encode,
    "url-decode": url_decode,
    "url-encode-url": url_encode_url,
    "form-url-encode": form_url_encode,
    "form-url-decode": form_url_decode,
    "base64-encode": base64_encode,
    "base64-decode": base64_decode,
    "md5": lambda text: digest(text, "md5"),
    "sha256": lambda text: digest(text, "sha256"),
    "unix-to-datetime": unix_timestamp_to_datetime,
    "datetime-to-unix": datetime_to_unix_timestamp,
    "hex-encode": hex_encode,
    "hex-decode": hex_decode,
    "html-escape": html.escape,
    "html-unescape": html.unescape,
    "unicode-escape": unicode_escape,
    "unicode-unescape": unicode_unescape,
}


def main() -> None:
    if len(sys.argv) != 2 or sys.argv[1] not in OPS:
        names = ", ".join(sorted(OPS))
        raise SystemExit(f"usage: convert.py <operation>; operations: {names}")
    _write(OPS[sys.argv[1]](_read()))


if __name__ == "__main__":
    main()
