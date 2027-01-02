#!/usr/bin/env python3
"""Which block changes a server sends a player from chunks past the simulation distance, against the pinned 26.3 jar.

`Level.setBlock` and `ChunkHolder.blockChanged` go by the chunk's own status (its loading ticket), so a change in any
chunk the player tracks is sent; the simulation distance only decides what ticks. The jar generates a flat world, then
the jar and Sunrise's dedicated server serve copies of it with view distance 8 and simulation distance 3 to one
recording client (`test_chunk_send_parity`'s). The console changes blocks 1 to 11 chunks away, straight and diagonally:
one block (/setblock), then two of a section (/fill), a command at a time. The ClientboundBlockUpdate and
ClientboundSectionBlocksUpdate packets must be the same, byte for byte and in order, and the jar's must include one
past the simulation distance and none past the view.

    python3 tools/test_distant_block_parity.py
    python3 tools/test_distant_block_parity.py --keep     # the captures and logs stay in .local/distant-block-parity
"""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lab  # noqa: E402
import oracle_harness as oh  # noqa: E402
import test_chunk_send_parity as send  # noqa: E402
import test_rust_parity as base  # noqa: E402
from test_dedicated_server_parity import Server, free_port  # noqa: E402

NAME = 'distant-block-parity'
VIEW, SIMULATION, FARTHEST = 8, 3, 11
PROPERTIES = dict(send.PROPERTIES, **{'view-distance': str(VIEW), 'simulation-distance': str(SIMULATION)})
CHUNKS = [(d, 0) for d in range(1, FARTHEST + 1)] + [(-d, -d) for d in range(1, FARTHEST + 1)]
Y = send.FLOOR_Y + 8
# Between two commands, so that each has ticks of its own.
COMMAND_S = 0.3
PACKETS = ('block_update', 'section_blocks_update')


def generate(build, vanilla_server):
    """The world both servers serve: every chunk the commands reach, generated and saved by the jar, none left forced."""
    directory = build / 'generate'
    send.write_dir(directory, free_port(), properties=PROPERTIES)
    server = Server(vanilla_server, directory, 'generate')
    try:
        server.wait_for(r'Done \(')
        for rule in send.RULES:
            server.console(f'gamerule {rule} false')
        server.console('gamerule respawn_radius 0')
        server.console('gamerule random_tick_speed 0')
        server.console('setworldspawn 8 -60 8')
        lo, hi = -(FARTHEST + 1) * 16, (FARTHEST + 1) * 16 + 15
        for x0, x1 in ((lo, -1), (0, hi)):
            for z0, z1 in ((lo, -1), (0, hi)):
                server.console(f'forceload add {x0} {z0} {x1} {z1}')
        server.console('say forced')
        server.wait_for(r'\[Server\] forced')
        server.console('forceload remove all')
        server.console('save-all flush')
        server.wait_for(r'Saved the game')
    finally:
        server.stop()
    return directory / 'world'


def block_packets(path):
    """[(name, body)] of the capture's block changes, in order."""
    data, out, i = path.read_bytes(), [], 0
    while i + 12 <= len(data):
        _, pid, n = struct.unpack_from('<IiI', data, i)
        body = data[i + 12:i + 12 + n]
        i += 12 + n
        if 0 <= pid < len(send.CLIENTBOUND) and send.CLIENTBOUND[pid] in PACKETS and len(body) == n:
            out.append((send.CLIENTBOUND[pid], body))
    return out


def chunk_of(packet):
    """The chunk a block change is in, from its packed BlockPos or SectionPos: x is the top 26 or 22 bits, z the next
    26 or 22."""
    name, body = packet
    packed = struct.unpack_from('>q', body)[0]
    bits = 26 if name == 'block_update' else 22
    x, z = packed >> (64 - bits), packed >> (64 - 2 * bits) & (1 << bits) - 1
    z -= (z >> (bits - 1)) << bits
    return (x >> 4, z >> 4) if name == 'block_update' else (x, z)


def run_side(label, command, build, world, bots):
    directory, port = build / label, free_port()
    send.write_dir(directory, port, world, properties=PROPERTIES)
    capture = build / f'{label}.bin'
    server = Server(command, directory, label)
    client = None
    try:
        server.wait_for(r'Done \(')
        client = subprocess.Popen(
            # Idle hovers and never claims the ground, so no block under it is sent again (forceSendPlayerSupportBlocks).
            [str(bots), '--server', f'127.0.0.1:{port}', '--bots', '1', '--behaviour', 'idle', '--ack-mode', '64',
             '--view-distance', str(VIEW), '--name', send.PLAYER[:-1], '--seconds', '600', '--capture', str(capture)],
            stdout=(build / f'{label}-client.log').open('w'), stderr=subprocess.STDOUT)
        server.wait_for(rf'{send.PLAYER} joined the game', timeout=120)
        server.console(f'tp {send.PLAYER} 8 {send.FLOOR_Y} 8')
        send.wait_until(capture, client, lambda ps: any(k == 'batch' for k, _ in ps), 'first finished batch')
        send.wait_quiet(capture, client)
        for cx, cz in CHUNKS:
            x, z = cx * 16 + 5, cz * 16 + 9
            for change in (f'setblock {x} {Y} {z} minecraft:gold_block',
                           f'fill {x} {Y + 1} {z} {x + 1} {Y + 1} {z} minecraft:stone'):
                server.console(change)
                time.sleep(COMMAND_S)
        time.sleep(send.SETTLE_S)
        send.alive(client, capture)
    finally:
        if client is not None:
            client.terminate()
            client.wait(timeout=30)
        server.stop()
    return block_packets(capture)


def compare(vanilla, sunrise):
    problems = []
    reached = {max(map(abs, chunk_of(p))) for p in vanilla}
    if not reached or not SIMULATION + 1 < max(reached) <= VIEW + 1:
        problems.append(f'the jar sent changes from {sorted(reached)} chunks away: the scene does not reach past the '
                        f'simulation distance {SIMULATION}, or passes the view {VIEW}')
    if vanilla != sunrise:
        k = next((i for i, (a, b) in enumerate(zip(vanilla, sunrise)) if a != b), min(len(vanilla), len(sunrise)))
        show = lambda ps: [(name, chunk_of((name, body)), body.hex()) for name, body in ps[k:k + 2]]
        problems.append(f'{len(vanilla)} vanilla packets, {len(sunrise)} sunrise; they part at {k}: '
                        f'vanilla {show(vanilla)} sunrise {show(sunrise)}')
        chunks = lambda ps: {chunk_of(p) for p in ps}
        problems.append(f'chunks only vanilla {sorted(chunks(vanilla) - chunks(sunrise))}, only sunrise '
                        f'{sorted(chunks(sunrise) - chunks(vanilla))}')
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--keep', action='store_true', help='keep the work folder')
    args = parser.parse_args()
    _, jars, libraries = base.verify_artifacts()
    build = lab.LOCAL / NAME
    shutil.rmtree(build, ignore_errors=True)
    build.mkdir(parents=True)
    # `--bin` applies to every package named, so each package names its own.
    oh.run_logged(['cargo', 'build', '--profile', 'fast', '-p', 'sunrise-game', '--bin', 'sunrise-client',
                   '-p', 'sunrise-bots', '--bin', 'sunrise-bots', *lab.VANILLA_GAME], build, 'compile-rust')
    exe = '.exe' if os.name == 'nt' else ''
    fast = lab.cargo_target() / 'fast'
    dependencies = os.pathsep.join(map(str, [jars['server'], *libraries]))
    vanilla_server = ['java', '-Xmx2g', '-Duser.timezone=UTC', '-cp', dependencies, 'net.minecraft.server.Main', 'nogui']
    sunrise_server = [fast / f'sunrise-client{exe}', '--resources', lab.RESOURCES, '--dedicated', '--nogui']
    bots = fast / f'sunrise-bots{exe}'
    world = generate(build, vanilla_server)
    vanilla = run_side('vanilla', vanilla_server, build, world, bots)
    sunrise = run_side('sunrise', sunrise_server, build, world, bots)
    problems = compare(vanilla, sunrise)
    print(f'vanilla sent {len(vanilla)} block changes, up to {max((max(map(abs, chunk_of(p))) for p in vanilla), default=0)} '
          f'chunks away; sunrise {len(sunrise)}')
    for p in problems:
        print('DIFFERS', p)
    if not args.keep:
        shutil.rmtree(build, ignore_errors=True)
    print('distant-block parity:', 'pass' if not problems else f'{len(problems)} differences')
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main())
