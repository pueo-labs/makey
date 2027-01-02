"""Stand-ins for the chips Makey's Raspberry Pi drivers talk to, one class a chip.

They sit below the real libraries: smbus2's own messages arrive here as bytes on a
wire. Each fake follows its chip's datasheet, including what it refuses, and works
out its registers from a physical value and from how the driver configured it. A
driver that sets a wrong range or skips a start command gets wrong numbers.
"""
import random
import struct
import time

I2C_M_RD = 1


def nack():
    raise OSError(121, "Remote I/O error")


def crc8(data):
    """Sensirion's checksum."""
    crc = 0xFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc << 1 ^ 0x31 if crc & 0x80 else crc << 1) & 0xFF
    return crc


def words(*values):
    return b"".join((w := struct.pack(">H", v)) + bytes([crc8(w)]) for v in values)


class FakeSMBus:
    """Takes the place of smbus2.SMBus."""

    chips = {}  # address -> chip
    can_ask = True  # False on a Pi 5, whose I2C cannot send an empty message
    glitches = 0  # how many of the next messages get lost
    messages = 0

    def __init__(self, bus):
        assert bus == 1
        import smbus2

        self.funcs = smbus2.I2cFunc.I2C | (smbus2.I2cFunc.SMBUS_QUICK if self.can_ask else 0)

    def _chip(self, address):
        FakeSMBus.messages += 1
        if FakeSMBus.glitches:
            FakeSMBus.glitches -= 1
            nack()
        return self.chips.get(address) or nack()

    def write_quick(self, address):
        assert self.can_ask, "a Pi 5 would wait a second and fail here"
        self._chip(address)

    def i2c_rdwr(self, *messages):
        for m in messages:
            assert m.len > 0, "an empty message does not work on a Pi 5"
            chip = self._chip(m.addr)
            if m.flags & I2C_M_RD:
                data = chip.read(m.len)
                assert len(data) == m.len
                for i, b in enumerate(data):
                    m.buf[i] = b
            else:
                chip.write(bytes(m))


class Registers:
    """A chip with 8-bit registers and a pointer that moves on by itself."""

    def __init__(self, **values):
        self.r = bytearray(256)
        self.at = 0
        for k, v in values.items():
            self.r[int(k[1:], 16)] = v

    def write(self, data):
        self.at = data[0]
        for i, value in enumerate(data[1:]):
            self.put((self.at + i) & 0xFF, value)

    def read(self, n):
        return bytes(self.get((self.at + i) & 0xFF) for i in range(n))

    def put(self, reg, value):
        self.r[reg] = value

    def get(self, reg):
        return self.r[reg]


class SHT4x:
    """Silent unless asked for a measurement, and while it measures."""

    def __init__(self, celsius, humidity):
        self.values = round((celsius + 45) / 175 * 65535), round((humidity + 6) / 125 * 65535)
        self.ready_at = None

    def write(self, data):
        if data == b"\x94":
            self.ready_at = None
        elif data == b"\xfd":
            self.ready_at = time.monotonic() + 0.0083
        else:
            nack()

    def read(self, n):
        if self.ready_at is None or time.monotonic() < self.ready_at:
            nack()
        self.ready_at = None
        return words(*self.values)[:n]


class SCD4x:
    def __init__(self, ppm, celsius, humidity, every=0.3):
        self.values = ppm, round((celsius + 45) / 175 * 65535), round(humidity / 100 * 65535)
        self.every, self.measuring, self.next, self.answer = every, False, 0, None

    def write(self, data):
        command = data.hex()
        self.answer = None
        ready = self.measuring and time.monotonic() >= self.next
        if command == "3f86":
            self.measuring = False
        elif command == "21b1" and not self.measuring:
            self.measuring, self.next = True, time.monotonic() + self.every
        elif command == "e4b8":
            self.answer = words(0x8006 if ready else 0x8000)
        elif command == "ec05" and ready:
            self.answer = words(*self.values)
            self.next = time.monotonic() + self.every
        else:
            nack()

    def read(self, n):
        return self.answer[:n] if self.answer else nack()


class VEML7700:
    """16-bit registers, low byte first. Starts switched off."""

    def __init__(self, lux):
        self.lux, self.r, self.at = lux, [0x0001, 0, 0, 0, 0, 0, 0, 0xC481], 0

    def write(self, data):
        self.at = data[0]
        if len(data) == 3:
            self.r[self.at] = data[1] | data[2] << 8

    def read(self, n):
        value = self.r[self.at]
        if self.at == 4:
            config = self.r[0]
            gain = (1, 2, 1 / 8, 1 / 4)[config >> 11 & 3]
            ms = {0xC: 25, 8: 50, 0: 100, 1: 200, 2: 400, 3: 800}[config >> 6 & 15]
            per_count = 0.0042 * (800 / ms) * (2 / gain)
            value = 0 if config & 1 else min(65535, round(self.lux / per_count))
        return struct.pack("<H", value)[:n]


class LTR390(Registers):
    """Reading the status clears its "new reading" bit."""

    def __init__(self, count):
        super().__init__(r06=0xB2, r04=0x22, r05=0x01, r07=0x20)
        self.count, self.next = count, 0

    def get(self, reg):
        if reg == 0x07:
            uv_mode_on = self.r[0] & 0x0A == 0x0A
            fresh = uv_mode_on and time.monotonic() >= self.next
            if fresh:
                self.next = time.monotonic() + 0.1
            return 0x08 if fresh else 0
        if 0x10 <= reg <= 0x12:
            bits = {0: 20, 1: 19, 2: 18, 3: 17, 4: 16, 5: 13}[self.r[4] >> 4 & 7]
            gain = (1, 3, 6, 9, 18)[self.r[5] & 7]
            # `count` is what the ESP32 library's settings give: 18 bits, gain 3.
            value = round(self.count * 2.0 ** (bits - 18) * gain / 3)
            return value >> 8 * (reg - 0x10) & 0xFF
        return super().get(reg)


class DS3231(Registers):
    def __init__(self, when=None):
        """when: a datetime it kept, or None for a dead battery."""
        super().__init__(r0e=0x1C, r0f=0x00 if when else 0x88, r03=1, r04=1, r05=1)
        if when:
            bcd = [int(f"{v:02}", 16) for v in (when.second, when.minute, when.hour, when.isoweekday(), when.day, when.month, when.year % 100)]
            self.r[0:7] = bytes(bcd)


class LSM6DSOX(Registers):
    def __init__(self, g, dps):
        super().__init__(r0f=0x6C, r12=0x04)
        self.g, self.dps = g, dps

    def put(self, reg, value):
        if reg == 0x12 and value & 1:  # software reset
            self.__init__(self.g, self.dps)
        else:
            super().put(reg, value)

    def get(self, reg):
        if 0x28 <= reg < 0x2E:
            mg = (0.061, 0.488, 0.122, 0.244)[self.r[0x10] >> 2 & 3]
            return self._out(self.g, 1000 / mg, self.r[0x10], reg - 0x28)
        if 0x22 <= reg < 0x28:
            mdps = 4.375 if self.r[0x11] & 2 else (8.75, 17.5, 35, 70)[self.r[0x11] >> 2 & 3]
            return self._out(self.dps, 1000 / mdps, self.r[0x11], reg - 0x22)
        return super().get(reg)

    def _out(self, xyz, scale, control, i):
        value = round(xyz[i // 2] * scale) if control >> 4 else 0
        return struct.pack("<h", value)[i % 2]


class LIS3DH(Registers):
    """Moves its pointer on only when the top bit of the register number is set."""

    def __init__(self, g):
        super().__init__(r0f=0x33, r20=0x07)
        self.g = g

    def write(self, data):
        self.step = data[0] >> 7
        super().write(bytes([data[0] & 0x7F]) + data[1:])

    def read(self, n):
        return bytes(self.get(self.at + i * self.step) for i in range(n))

    def get(self, reg):
        if 0x28 <= reg < 0x2E and self.r[0x20] >> 4 and self.r[0x20] & 7 == 7:
            # 1 mg a step in high resolution at 2 g, in the top 12 of 16 bits.
            assert self.r[0x23] & 0x08, "not in high resolution"
            steps = 1000 / (1, 2, 4, 12)[self.r[0x23] >> 4 & 3]
            return struct.pack("<h", round(self.g[(reg - 0x28) // 2] * steps) << 4)[reg % 2]
        return super().get(reg)


class DRV2605(Registers):
    def __init__(self):
        super().__init__(r00=0xE0, r01=0x40)
        self.played = []

    def put(self, reg, value):
        super().put(reg, value)
        if reg == 0x0C and value & 1 and self.r[1] == 0:
            assert self.r[3] == 1, "no effect library chosen"
            self.played.append(bytes(self.r[4:12]).split(b"\0")[0])


class Seesaw:
    """Adafruit's knob. Turning clockwise counts down; the button needs its pull-up."""

    def __init__(self):
        self.count, self.down = 0, False
        self._reset()

    def _reset(self):
        self.pulled_up, self.offset = 0, self.count
        self.asked, self.asked_at = None, 0

    def write(self, data):
        where, value = data[:2], data[2:]
        if where == b"\x00\x7f":
            self._reset()
        elif value:
            pins = struct.unpack(">I", value)[0]
            if where == b"\x01\x0b":
                self.pulled_up |= pins
            elif where == b"\x11\x30":  # set the count
                self.offset = self.count - struct.unpack(">i", value)[0]
            elif where not in (b"\x01\x03", b"\x01\x05"):
                nack()
        self.asked, self.asked_at = where, time.monotonic()

    def read(self, n):
        assert time.monotonic() - self.asked_at >= 0.00025, "read before the chip had an answer"
        high = self.pulled_up & ~(1 << 24 if self.down else 0)
        answers = {
            b"\x00\x01": b"\x55",
            b"\x00\x02": struct.pack(">HH", 4991, 0x1234),
            b"\x01\x04": struct.pack(">I", high),
            b"\x11\x30": struct.pack(">i", self.count - self.offset),
        }
        return answers[self.asked][:n]


class APDS9960(Registers):
    def __init__(self):
        super().__init__(r92=0xAB)
        self.fifo = []
        self.endless = None

    def wave(self, *frames):
        """What the four light sensors (up, down, left, right) see go past."""
        if self.r[0x80] & 0x45 == 0x45:  # power, proximity and gestures on
            self.fifo += frames

    def put(self, reg, value):
        if reg == 0xAB and value & 4:
            self.fifo.clear()
            value &= ~4
        super().put(reg, value)

    def read(self, n):
        if self.at == 0xFC:
            frames, self.fifo = self.fifo[: n // 4], self.fifo[n // 4 :]
            return b"".join(map(bytes, frames)).ljust(n, b"\0")
        return super().read(n)

    def get(self, reg):
        if self.endless:
            self.fifo = [self.endless] * 8
        if reg == 0xAE:
            return min(32, len(self.fifo))
        if reg == 0x93:
            return 4 if self.fifo else 0
        return super().get(reg)


class VL53L1X:
    """16-bit register numbers. Measures only after being told to start."""

    def __init__(self, mm):
        self.r = bytearray(0x200)
        self.r[0x10F:0x112] = b"\xea\xcc\x10"
        self.r[0x4B] = 0x0A
        self.mm, self.at, self.next = mm, 0, None

    def write(self, data):
        self.at = data[0] << 8 | data[1]
        for i, value in enumerate(data[2:]):
            reg = self.at + i
            self.r[reg] = value
            if reg == 0x87:
                self.next = time.monotonic() + 0.05 if value & 0x40 else None
            if reg == 0x86 and value & 1 and self.next:
                self.next = time.monotonic() + 0.05

    def read(self, n):
        ready = self.next is not None and time.monotonic() >= self.next
        active_high = not self.r[0x30] & 0x10
        self.r[0x31] = self.r[0x31] & 0xFE | (ready == active_high)
        self.r[0x89] = 0x09 if self.mm is not None else 0x07
        self.r[0x96:0x98] = struct.pack(">H", self.mm or 0)
        return bytes(self.r[self.at : self.at + n])


class SSD1306:
    """Follows the commands and keeps the picture memory. Starts full of noise."""

    ARGUMENTS = {0x20: 1, 0x21: 2, 0x22: 2, 0x81: 1, 0x8D: 1, 0xA8: 1, 0xAD: 1, 0xD3: 1, 0xD5: 1, 0xD9: 1, 0xDA: 1, 0xDB: 1}

    def __init__(self):
        self.ram = bytearray(random.Random(1).randbytes(1024))
        self.set, self.pending, self.on, self.flipped = {0x20: [2]}, [], False, set()
        self.column, self.page, self.bytes_in = 0, 0, 0

    def write(self, data):
        self.bytes_in += len(data)
        if data[0] == 0x40:
            for b in data[1:]:
                self._pixel_byte(b)
        else:
            assert data[0] in (0x00, 0x80)
            for b in data[1:]:
                self._command(b)

    def read(self, n):
        return bytes(n)

    def _command(self, b):
        self.pending.append(b)
        name, args = self.pending[0], self.pending[1:]
        if len(args) < self.ARGUMENTS.get(name, 0):
            return
        self.pending = []
        self.set[name] = args
        if name == 0x21:
            self.column = args[0]
        elif name == 0x22:
            self.page = args[0]
        elif name in (0xAE, 0xAF):
            self.on = name == 0xAF
        elif name in (0xA0, 0xA1, 0xC0, 0xC8):
            self.flipped -= {0xA0, 0xA1} if name < 0xC0 else {0xC0, 0xC8}
            self.flipped.add(name)

    def _pixel_byte(self, b):
        assert self.set[0x20] == [0], "not in the mode that fills row after row"
        self.ram[self.page * 128 + self.column] = b
        (left, right), (top, bottom) = self.set[0x21], self.set[0x22]
        self.column += 1
        if self.column > right:
            self.column = left
            self.page = top if self.page == bottom else self.page + 1

    def lit(self, x, y):
        """What a person sees on Adafruit's boards, or None while it is dark."""
        assert self.flipped == {0xA1, 0xC8}, "the picture would be upside down or mirrored"
        assert self.set[0x8D] == [0x14], "no power for the pixels"
        return bool(self.on and self.ram[y // 8 * 128 + x] >> y % 8 & 1)


class FakeSpi:
    """Takes the place of spidev.SpiDev."""

    sent = []
    missing = False

    def open(self, bus, device):
        if self.missing:
            raise FileNotFoundError(2, "No such file or directory")
        assert (bus, device) == (0, 0)

    def writebytes2(self, data):
        assert self.mode == 0
        FakeSpi.sent.append((self.max_speed_hz, bytes(data)))

    def close(self):
        pass


def see_leds(speed, data):
    """Reads the wire as WS2812B LEDs do: how long each pulse is high and low."""
    assert len(data) <= 4096, "spidev would cut this in two, and the gap would reset the strip"
    ns = 1e9 / speed
    bits = "".join(f"{b:08b}" for b in data)
    start, end = bits.index("1") if "1" in bits else len(bits), bits.rfind("1") + 1
    assert start * ns >= 80_000, "no rest before the data"
    out, i = "", start
    while i < end:
        high = len(bits[i:]) - len(bits[i:].lstrip("1"))
        low = len(bits[i + high :]) - len(bits[i + high :].lstrip("0"))
        assert 200 <= high * ns <= 1000, f"a pulse of {high * ns:.0f} ns"
        assert low * ns >= 450, "too short a gap"
        assert i + high + low >= end or 1100 <= (high + low) * ns <= 1400, "wrong speed"
        out += "1" if high * ns > 500 else "0"
        i += high + low
    assert (len(bits) - end) * ns >= 280_000, "no rest after the data"
    assert len(out) % 24 == 0
    colours = [int(out[i : i + 24], 2) for i in range(0, len(out), 24)]
    return [(c >> 8 & 255, c >> 16 & 255, c & 255) for c in colours]  # sent as green, red, blue


def all_chips():
    """One of each, at its usual address."""
    from datetime import datetime

    return {
        0x10: VEML7700(537.6),
        0x18: LIS3DH((0, 0.5, 1)),
        0x29: VL53L1X(742),
        0x36: Seesaw(),
        0x39: APDS9960(),
        0x3D: SSD1306(),
        0x44: SHT4x(21.5, 48),
        0x53: LTR390(1234),
        0x5A: DRV2605(),
        0x62: SCD4x(812, 22.5, 45),
        0x68: DS3231(datetime(2030, 1, 2, 3, 4, 5)),
        0x6A: LSM6DSOX((0.5, 0, 1), (90, 0, -45)),
    }


def install(present=True, can_ask=True):
    """Puts the fakes where the real libraries look for the hardware."""
    import sys
    import types

    import smbus2

    FakeSMBus.chips = all_chips() if present else {}
    FakeSMBus.can_ask = can_ask
    smbus2.SMBus = FakeSMBus
    FakeSpi.missing = not present
    sys.modules["spidev"] = types.SimpleNamespace(SpiDev=FakeSpi)
    if present:
        from gpiozero import Device
        from gpiozero.pins.mock import MockFactory, MockPWMPin

        Device.pin_factory = MockFactory(pin_class=MockPWMPin)
