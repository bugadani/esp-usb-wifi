# esp-usb-wifi

Firmware that turns an ESP32 board into a USB Wi-Fi adapter. The computer sees a USB network card
(CDC-NCM) and gets its address directly from the Wi-Fi network. Windows 11, Linux and macOS have a
driver for it.

The firmware is written in Rust, with [esp-hal](https://github.com/esp-rs/esp-hal) and
[Embassy](https://github.com/embassy-rs/embassy).

## Supported chips

| Chip | Wi-Fi | USB |
| --- | --- | --- |
| ESP32-S3 | built in, 2.4 GHz | Full Speed, 12 Mbit/s |
| ESP32-P4 | ESP32-C6 co-processor, 2.4 GHz | High Speed, 480 Mbit/s |

The ESP32-P4 firmware uses the wiring of the ESP32-P4-Function-EV-Board.

## Flash

You need the [Xtensa Rust toolchain](https://docs.espressif.com/projects/rust/book/) and
[espflash](https://github.com/esp-rs/espflash). Run the commands in the `firmware` folder.

### ESP32-S3

Connect the UART port of the board, then:

```
cargo esp32s3 -- --port <port>
```

Then connect the native USB port (GPIO19 and GPIO20) to the computer. The log stays on the UART.

A board without a UART port can be flashed over the native USB port. Hold BOOT while you press
RESET, because the running firmware uses this port.

### ESP32-P4

The ESP32-C6 needs the co-processor firmware of
[ESP-Hosted MCU](https://github.com/espressif/esp-hosted-mcu). That firmware talks over half-duplex
SPI or over SDIO, and the ESP32-P4 must use the same one. Connect the USB Serial/JTAG port of the
board, then run one of these:

```
cargo esp32p4-spi -- --port <port>
cargo esp32p4-sdio -- --port <port>
```

When you don't know which one the ESP32-C6 has, try one. If it is wrong, the log says that the
co-processor does not answer, and the computer does not see an adapter. For SDIO, build the
co-processor firmware in packet mode and with the SDIO payload checksum.

Then connect the High Speed USB port to the computer. The log stays on the Serial/JTAG port.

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
- The ESP32-P4 only joins networks that have a password.
- The computer is not told when the Wi-Fi connection goes down. After you join a different network,
  renew the address on the computer or reconnect the adapter.
- The USB vendor and product ID are the [pid.codes](https://pid.codes/1209/0001/) test ID.

## Layout

- `adapter-core`: the frame bridge, the commands and the list of networks. It runs on any target.
  Test it with `cargo test -p adapter-core`.
- `firmware`: the drivers and tasks of the chip.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
