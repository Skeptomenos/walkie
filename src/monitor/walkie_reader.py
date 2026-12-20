# EP-2350 1.1.2 only. Shared by Walkie and the offline lab harness.
# Load the definitions into a temporary namespace in RAM.
# RP2350 DMA register aliases: pico-sdk hardware_regs/include/hardware/regs/dma.h.
# Output ring geometry and sample rate: FX-USB docs/how-it-works.md.
import micropython, rp2, uctypes, struct, time, sys
# Reserve the aligned DMA ring's backing store before repeated REPL sensor
# queries fragment the heap. The temporary namespace owns it until teardown.
try:
    buffers = [bytearray(16383), bytearray(255), bytearray(15)]
    bits = 13
except MemoryError:
    buffers = [bytearray(8191), bytearray(127), bytearray(15)]
    bits = 12

@micropython.viper
def restore(control: int):
    ptr32(0x50000000)[4] = control

@micropython.viper
def attach(table: int, channel: int) -> int:
    engine = ptr32(0x50000000)
    control = int(engine[3])
    if control & 0x1ff01 != 0x901:
        return 0
    phase = int(engine[0]) & 256
    for i in range(60000):
        cursor = int(engine[0])
        if (cursor & 256) != phase:
            if (cursor >> 9) != (0x20008c00 >> 9):
                return 0
            # Alternate the two source addresses. The destination wraps
            # independently in a contiguous power-of-two ring.
            addresses = ptr32(table)
            addresses[0] = 0x20008c00 + phase
            addresses[1] = 0x20008d00 - phase
            engine[4] = (control & 0xffffff) | (channel << 13)
            return 1
    return 0

@micropython.viper
def pack_four(samples: int, clock: int, slot: int, packet) -> int:
    pcm = ptr32(samples)
    times = ptr32(clock)
    dst = ptr16(packet)
    for k in range(4):
        idx = slot + k
        stamp = int(times[idx])
        offset = 8 + k * 34
        dst[offset] = stamp & 65535
        dst[offset+1] = stamp >> 16
        for n in range(32):
            dst[offset+2+n] = pcm[idx*64+n*2] >> 16
        if int(times[idx]) != stamp:
            return 0
    return 1

@micropython.viper
def available_blocks(cursor: int, stamps: int, slot: int, wrap: int) -> int:
    return (((int(ptr32(cursor)[0])-stamps) >> 2)-slot) & wrap

@micropython.viper
def pwm_mask() -> int:
    # RP2350 PWM slice CC registers, five words apart. No verified FX 1 mapping.
    cc = ptr32(0x400a800c)
    bits = 0
    if int(cc[20]) & 65535:
        bits |= 2
    if int(cc[5]) & 65535:
        bits |= 4
    if int(cc[0]) >> 16:
        bits |= 8
    if int(cc[0]) & 65535:
        bits |= 16
    if int(cc[15]) & 65535:
        bits |= 32
    if int(cc[10]) & 65535:
        bits |= 64
    if int(cc[10]) >> 16:
        bits |= 128
    return bits

def stream(limit, push=False, latched=False, latch_mask=0, led=None, fx_pos=fx_pos, sam_pos=sam_pos, debug=False):
    base = 0x50000000
    def reg(addr):
        return struct.unpack('<I', uctypes.bytes_at(addr, 4))[0]
    saved = reg(base+12) & 0xffffff
    if limit < 0 or (not limit and not push) or saved & 0x1ff01 != 0x901:
        raise ValueError('control')
    if reg(base+4) != 0x50200010 or reg(base) >> 9 != 0x20008c00 >> 9:
        raise ValueError('source')
    # Keep every allocation alive until all three DMA channels have stopped.
    wrap = (1 << (bits-8))-1
    audio, stamps, table = [(uctypes.addressof(b)+a-1) & -a for b,a in zip(buffers,(1<<bits,1<<(bits-6),8))]
    pkt = bytearray(288)
    pkt[:4] = b'WL01'
    channels = []
    armed = False
    lighting = False
    try:
        for _ in range(3):
            ch = rp2.DMA()
            channels.append(ch)
            if ch.channel < 2:
                raise ValueError('reserved')
        select, copy, tick = channels
        tick.config(read=0x400b0028, write=stamps, count=1, ctrl=tick.pack_ctrl(inc_read=False, ring_sel=True, ring_size=bits-6, irq_quiet=True), trigger=False)
        copy.config(read=0x20008c00, write=audio, count=64, ctrl=copy.pack_ctrl(ring_sel=True, ring_size=bits, chain_to=tick.channel, irq_quiet=True), trigger=False)
        select.config(read=table, write=base+64*copy.channel+60, count=1, ctrl=select.pack_ctrl(inc_write=False, ring_size=3, irq_quiet=True), trigger=False)
        cursor = base+64*tick.channel+4
        send = sys.stdout.buffer.write
        ticks = time.ticks_ms
        diff = time.ticks_diff
        start = ticks()
        slot = 0
        sent = 0
        released = False
        prior_keys = 0
        step = 0
        previous = -1
        next_light = 0
        mask = 0
        armed = True
        if not attach(table, select.channel):
            raise ValueError('phase')
        while not limit or sent < limit:
            if diff(ticks(), start) > 1000:
                raise ValueError('deadline')
            available = available_blocks(cursor, stamps, slot, wrap)
            if available < 4:
                continue
            if not pack_four(audio, stamps, slot, pkt):
                raise ValueError('overrun')
            slot = (slot+4) & wrap
            struct.pack_into('<I', pkt, 4, sent)
            if sent % 10 == 0:
                start = ticks()
                keys = (1-ui.sw(0)) + 2*(1-ui.sw(1)) + 4*(1-ui.sw(2))
                struct.pack_into('<HBBBB', pkt, 8, ui.adc()[3], min(255,max(0,int(ui.handle_raw()*255))), keys, fx_pos+1, sam_pos)
                if push:
                    if keys & ~prior_keys & latch_mask:
                        latched = True
                    prior_keys = keys
                    pkt[14] = int(latched)
                    if led and previous != latched:
                        previous = latched
                        frames, pace, level = led[int(latched)]
                        step = 0
                        next_light = sent
                        lighting = bool(frames)
                        if lighting:
                            ui.led_control(0)
                        else:
                            ui.led_control(1)
                            ui.leds(fx_pos,sam_pos)
                            pkt[15] = 0
                    if lighting:
                        if sent >= next_light and available < 8:
                            mask = frames[step]
                            for lamp in range(8):
                                ui.led_level(lamp, level if mask & (1 << lamp) else 0)
                            step = (step+1) % len(frames)
                            next_light = sent + pace*10
                        pkt[15] = 128 | (mask & 15)
                        pkt[13] = sam_pos | (mask & 240)
                    if debug:
                        pkt[14] |= pwm_mask()
                    if pkt[10] < 25:
                        released = True
                        if not latched:
                            break
                    elif released and pkt[10] >= 77:
                        break
            if send(pkt) != 288:
                raise ValueError('short write')
            sent += 1
    except KeyboardInterrupt:
        if not push:
            raise
    finally:
        if armed:
            restore(saved)
            time.sleep_us(100)
        for ch in channels:
            ch.close()
        # Walkie's next sensor query takes over the last frame. Restoring
        # the firmware display here briefly lights the selected white SAM.
    print('WALKIE_DONE',sent,reg(base+12)&0x1ffff == saved&0x1ffff)
