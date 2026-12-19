"""Bounded lab test. Quit Walkie first. Only the aggregate meter reaches stdout."""
import argparse
import os
from pathlib import Path
import select
import subprocess
import termios
import time
import tty

ROOT = Path(__file__).resolve().parents[1]


def definitions():
    source = (ROOT / "src/monitor/walkie_reader.py").read_text()
    for section in source.strip().split("\n\n"):
        lines = [line for line in section.splitlines() if not line.lstrip().startswith("#")]
        yield "\n".join(" " * ((len(x) - len(x.lstrip())) // 4) + x.lstrip() for x in lines)


def run(fd, count, wait_grip=False):
    def write(command):
        data = (command + "\r").encode()
        while data:
            if not select.select([], [fd], [], 1)[1]:
                raise TimeoutError("USB write")
            data = data[os.write(fd, data):]

    pending = bytearray()

    def receive(deadline):
        if time.monotonic() > deadline or not select.select([fd], [], [], 2)[0]:
            raise TimeoutError("USB read")
        chunk = os.read(fd, 16384)
        if not chunk:
            raise EOFError("USB disconnected")
        pending.extend(chunk)

    def prompt():
        deadline = time.monotonic() + 3
        while not pending.endswith(b">>> "):
            receive(deadline)
            if len(pending) > 32768:
                raise ValueError("unexpected console response")
        response = bytes(pending)
        pending.clear()
        if b"Traceback" in response or b"SyntaxError:" in response:
            raise RuntimeError("device rejected reader")
        return response

    write("print('_walkie_lab' not in globals())")
    if b"\r\nTrue\r\n" not in prompt():
        raise RuntimeError("existing lab namespace")
    write("_walkie_lab=dict(ui=ui,fx_pos=fx_pos,sam_pos=sam_pos)")
    prompt()
    idle = True
    try:
        for definition in definitions():
            write(f"exec({definition!r},_walkie_lab)")
            prompt()
        if wait_grip:
            print("Waiting for grip", flush=True)
            until = time.monotonic() + 120
            while time.monotonic() < until:
                write("print(ui.handle_raw()>0.3)")
                if b"\r\nTrue\r\n" in prompt():
                    break
                time.sleep(.04)
            else:
                print("No grip detected")
                return
        binary = ROOT / "target/debug/examples/walkie_probe"
        with subprocess.Popen([binary, str(count)], stdin=subprocess.PIPE) as meter:
            idle = False
            write(f"_walkie_lab['stream']({count})")
            deadline = time.monotonic() + 5 + count * .003
            while b"\r\n" not in pending:
                receive(deadline)
            del pending[:pending.index(b"\r\n")+2]
            remaining = count * 288
            window = bytearray()
            while remaining:
                if not pending:
                    receive(deadline)
                if pending.startswith(b"Traceback"):
                    raise RuntimeError("device stopped early")
                size = min(remaining, len(pending))
                if wait_grip:
                    window.extend(pending[:size])
                meter.stdin.write(pending[:size])
                del pending[:size]
                remaining -= size
            meter.stdin.close()
            trailer = prompt()
            idle = True
            if f"WALKIE_DONE {count} True".encode() not in trailer:
                raise RuntimeError("reader cleanup unconfirmed")
            if wait_grip:
                import math
                import struct
                for start in range(0, len(window), 2197 * 288):
                    chunk = window[start:start+2197*288]
                    peak = max(abs(v[0]) for v in struct.iter_unpack("<h", b"".join(
                        chunk[i+j:i+j+64] for i in range(0,len(chunk),288) for j in (20,88,156,224))))
                    print("5s peak dBFS",round(20*math.log10(max(1,peak)/32768),1),
                          "grip max",max(chunk[10::288]),flush=True)
            if meter.wait(timeout=3):
                raise RuntimeError("meter failed")
    finally:
        if not idle:
            # Drain a bounded stream even if the host meter rejected a packet.
            deadline = time.monotonic() + 65
            while not pending.endswith(b">>> "):
                receive(deadline)
                del pending[:-512]
            pending.clear()
        write("del _walkie_lab")
        prompt()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("device", type=Path)
    parser.add_argument("--packets", type=int, default=128)
    parser.add_argument("--wait-grip", action="store_true")
    args = parser.parse_args()
    if not 1 <= args.packets <= 26367:
        parser.error("packet count out of range")
    info = subprocess.check_output(["/usr/sbin/ioreg", "-r", "-n", "EP-2350 1.1.2", "-l", "-w0"], text=True)
    if (args.device.parent != Path("/dev") or not args.device.name.startswith("cu.usbmodemEP")
            or f'"IOCalloutDevice" = "{args.device}"' not in info
            or '"idVendor" = 9063' not in info or '"idProduct" = 1568' not in info):
        parser.error("EP-2350 1.1.2 required")
    fd = os.open(args.device, os.O_RDWR | os.O_NONBLOCK | os.O_NOCTTY | os.O_NOFOLLOW)
    original = termios.tcgetattr(fd)
    try:
        tty.setraw(fd)
        run(fd, args.packets, args.wait_grip)
    finally:
        termios.tcsetattr(fd, termios.TCSANOW, original)
        os.close(fd)
