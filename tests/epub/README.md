# EPUB fixture

`book/` is a small unpacked EPUB 3 written for the tests, with an EPUB 2 table of contents beside
the EPUB 3 one. The Rust and end-to-end tests pack it with `bsdtar`. The browser check serves its
chapters from a mocked API. `hostile.xhtml` holds what a malicious book might try.
