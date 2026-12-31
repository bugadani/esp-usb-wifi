# esp-usb-wifi

Firmware that turns an ESP32 board into a USB Wi-Fi adapter. The computer sees a USB network card
(CDC-NCM) and gets its address directly from the Wi-Fi network. Windows 11, Linux and macOS have a
driver for it.

The firmware is written in Rust, with [esp-hal](https://github.com/esp-rs/esp-hal) and
[Embassy](https://github.com/embassy-rs/embassy).

## Status

This project is new. The firmware builds, but it has not run on a board yet.

| Chip | USB | Wi-Fi | Status |
| --- | --- | --- | --- |
| ESP32-S3 | Full Speed, 12 Mbit/s | built in | in development |
| ESP32-S31 | High Speed, 480 Mbit/s | built in | planned |
| ESP32-P4 with ESP32-C6 | High Speed, 480 Mbit/s | ESP32-C6 with ESP-Hosted | planned |

## Flash

You need the [Xtensa Rust toolchain](https://docs.espressif.com/projects/rust/book/) and
[espflash](https://github.com/esp-rs/espflash). Connect the UART port of the board, then:

```
cd firmware
cargo esp32s3 -- --port <port>
```

Then connect the native USB port (GPIO19 and GPIO20) to the computer. The log stays on the UART.

A board without a UART port can be flashed over the native USB port. Hold BOOT while you press
RESET, because the running firmware uses this port.

## Join a network

The adapter also has a serial port for its settings. Open it with any terminal program, at any baud
rate, and press Enter:

```
> scan
 -48 dBm  secure  "My phone"
 -71 dBm  secure  "Neighbour"
> join "My phone" "my password"
joined
```

`help` lists the other commands. The adapter remembers the last 8 networks and joins them again
after a reset. The most recent one goes first.

The passwords are in the flash of the board without encryption. No command shows them, but a person
with the board can read them.

## Limits

- Networks can be open or use WPA2 or WPA3 with a password. Enterprise networks are not supported.
- The computer is not told when the Wi-Fi connection goes down. After you join a different network,
  renew the address on the computer or reconnect the adapter.
- The USB vendor and product ID are the [pid.codes](https://pid.codes/1209/0001/) test ID.

## Layout

- `adapter-core`: the frame bridge, the commands and the list of networks. It runs on any target.
  Test it with `cargo test -p adapter-core`.
- `firmware`: the drivers and tasks of the chip.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
