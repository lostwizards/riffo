# Security

## Reporting a problem

Please report security issues privately through GitHub: on this repository, go to **Security → Report a vulnerability**. Don't open a public issue for them. You'll get an answer as soon as possible, and a fix will be released before details are made public.

The same channel can be used for legal or rights concerns you'd rather not raise in public.

## How riff.o handles untrusted input

riff.o opens files and web pages you give it, so it treats them all as untrusted:

- Files are checked by type and size before they are read (25 MB at most), and archives are checked before unpacking (a 64 MB limit per entry), so a crafted file can't exhaust memory.
- All parsers are memory-safe Rust, with no `unsafe` code in riff.o's own crates. A damaged or hostile file is refused with an error message, never executed.
- Link import only contacts the addresses of the sources it supports, over HTTPS (rustls), with time limits. It sends no cookies, accounts or personal data.
- Nothing is uploaded: there is no telemetry, and the library, practice log and settings stay in a local folder.
- Progress and settings files are written atomically (temp file, then rename), and a damaged progress file is set aside, never overwritten.
- The tuner only listens while its page is open, and only to the input you pick.
