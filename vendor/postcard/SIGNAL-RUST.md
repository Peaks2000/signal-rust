# Signal Rust patch

This is the crates.io source for postcard 1.2.0. The manifest disables the default heapless integration. The phone-number library uses postcard to read and write its bundled metadata through the standard library and does not use heapless containers.
