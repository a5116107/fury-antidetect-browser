# Native resource-policy fixture

`bipbop_short_vp8.webm` is the unmodified Firefox media test fixture, containing
VP8 video and Vorbis audio. Source: Mozilla Firefox 159.0 source archive,
`dom/media/test/bipbop_short_vp8.webm`, as verified for the prepared Camoufox
snapshot `f24d59ce091bb6a8abdb69a9a1943cba501020e9`.

- Source browser: https://searchfox.org/firefox-main/source/dom/media/test/bipbop_short_vp8.webm
- Pinned source archive: https://archive.mozilla.org/pub/firefox/releases/159.0/source/firefox-159.0.source.tar.xz
- Archive SHA-512: `669241f3fc672d8240ddc4158b6125e5c2566bd0013a0a96a3874ee17bf0d9b3d91c842e653cb35eab0921829ce3660e9d795900b3c3a5488cd6020f85a0aac3`
- License: Mozilla Public License 2.0 (the source distribution's default license).
- License text: https://www.mozilla.org/MPL/2.0/
- SHA-256: `90c398fd74200a9efbb15dcabdee061a3b90f6b4288c292c5bd950f5f20fec78`
- Size: 48,942 bytes.

The original policy verifier uses this single fixture on both platforms, plus
in-memory BMP and silent PCM/WAV generated with the Python standard library.
No downloaded codec, external media service or per-run fixture copy is needed.
