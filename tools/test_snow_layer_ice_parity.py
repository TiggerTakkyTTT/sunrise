#!/usr/bin/env python3
"""Snow Layers on Packed Ice & ice variants (26.4 #8106) parity harness.

Compares official vanilla 26.4 RC1 dedicated server against Sunrise dedicated
server for Snow Layer survival, stacking, and support removal across:
- packed_ice, packed_ice_bricks, chiseled_packed_ice, blue_ice, frosted_ice, brittle_ice (supported)
- ice, barrier (refused by #minecraft:cannot_support_snow_layer)
- snow[layers=8] (supported) vs snow[layers=7] (refused)
- removing packed_ice below snow[layers=1] destroys the snow layer
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, test_rust_parity as base
from tools.test_dedicated_server_parity import Server, free_port, game_time
from tools.test_server_world_gen_parity import escape

MESSAGE = re.compile(r'\[Server thread/INFO\]: (?:System chat: )?(.*)$')


def run_side(command, out, label):
    directory = out / label
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    props = {
        'server-ip': '127.0.0.1',
        'server-port': str(free_port()),
        'online-mode': 'false',
        'white-list': 'false',
        'level-type': 'minecraft:flat',
        'generate-structures': 'false',
        'level-seed': '42',
        'view-distance': '2',
        'simulation-distance': '2',
        'spawn-protection': '0',
        'pause-when-empty-seconds': '-1',
        'max-tick-time': '-1',
    }
    (directory / 'server.properties').write_text(
        ''.join(f'{k}={escape(v)}\n' for k, v in props.items()),
        encoding='iso-8859-1',
    )
    (directory / 'eula.txt').write_text('eula=true\n')
    server = Server(command, directory, label)
    serial, records = 0, []

    def reply(text, timeout=180):
        nonlocal serial
        serial += 1
        marker = f'snow_layer_end_{serial}'
        start = len(server.lines)
        server.console(text)
        server.console(f'say {marker}')
        server.wait_for(re.escape(f'[Server] {marker}') + '$', timeout=timeout)
        return [
            m.group(1)
            for line in server.lines[start:]
            if (m := MESSAGE.search(line))
            and not m.group(1).endswith(f'[Server] {marker}')
        ]

    def record(text, tag=None):
        records.append({'command': text, 'tag': tag, 'messages': reply(text)})

    def advance(ticks):
        start = game_time(server)
        reply(f'tick step {ticks}')
        deadline = time.monotonic() + 180
        while game_time(server) < start + ticks:
            assert time.monotonic() < deadline, f'{label}: tick step stalled'
        assert game_time(server) == start + ticks

    try:
        server.wait_for(r'Done \(')
        reply('tick freeze')
        reply('tick rate 200')
        reply('forceload add 0 0 31 31')
        deadline = time.monotonic() + 300
        while True:
            remaining = deadline - time.monotonic()
            assert remaining > 0, f'{label}: scene chunks did not load'
            ready = [
                reply(f'execute if loaded {x} 200 {z}', remaining)
                for x in (0, 16)
                for z in (0, 16)
            ]
            if all(any('Test passed' in m for m in msgs) for msgs in ready):
                break

        for text in (
            'gamerule minecraft:random_tick_speed 0',
            'gamerule minecraft:spawn_mobs false',
            'gamerule minecraft:mob_griefing false',
            'fill 0 198 0 31 199 31 stone',
            'fill 0 200 0 31 206 31 air',
        ):
            record(text, 'setup')

        cases = [
            ('packed_ice', 'packed_ice', 2),
            ('packed_ice_bricks', 'packed_ice_bricks', 5),
            ('chiseled_packed_ice', 'chiseled_packed_ice', 8),
            ('blue_ice', 'blue_ice', 11),
            ('frosted_ice', 'frosted_ice[age=0]', 14),
            ('brittle_ice', 'brittle_ice[age=0]', 17),
            ('ice', 'ice', 20),
            ('barrier', 'barrier', 23),
            ('snow_8', 'snow[layers=8]', 26),
            ('snow_7', 'snow[layers=7]', 29),
        ]
        # Set support blocks, place snow[layers=1] above, trigger a neighbor update from above.
        for name, block, x in cases:
            record(f'setblock {x} 200 4 {block}', f'{name}_setup')
            record(f'setblock {x} 201 4 snow[layers=1]', f'{name}_setup')
            record(f'setblock {x} 202 4 stone', f'{name}_upd')
            record(f'setblock {x} 202 4 air', f'{name}_upd')

        advance(2)
        for name, _, x in cases:
            record(f'execute if block {x} 201 4 snow[layers=1]', f'{name}_snow1')
            record(f'execute if block {x} 201 4 air', f'{name}_air')

        # Stacking: snow[layers=8] on packed_ice survives, and removing packed_ice destroys snow.
        record('setblock 2 200 10 packed_ice', 'stack_setup')
        record('setblock 2 201 10 snow[layers=8]', 'stack_setup')
        record('setblock 2 202 10 stone', 'stack_upd')
        record('setblock 2 202 10 air', 'stack_upd')
        record('execute if block 2 201 10 snow[layers=8]', 'stack_survives')
        record('setblock 2 200 10 air', 'stack_remove')
        record('execute if block 2 201 10 air', 'stack_removed')

        return records
    finally:
        server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        '--binary',
        type=Path,
        help='prebuilt Sunrise server (otherwise build fast)',
    )
    parser.add_argument(
        '--out',
        type=Path,
        default=lab.LOCAL / 'snow-layer-ice-parity',
    )
    args = parser.parse_args()
    lock, jars, libraries = base.verify_artifacts()
    if args.binary:
        binary = args.binary.resolve(strict=True)
    else:
        subprocess.run(
            [
                'cargo',
                'build',
                '--profile',
                'fast',
                '-p',
                'sunrise-game',
                '--bin',
                'sunrise-client',
                *lab.VANILLA_GAME,
            ],
            cwd=lab.ROOT,
            check=True,
        )
        binary = lab.ROOT / 'target' / 'fast' / 'sunrise-client'
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    cp = os.pathsep.join(map(str, [jars['server'], *libraries]))
    java_cmd = [
        'java',
        '-Xmx2g',
        '-cp',
        cp,
        'net.minecraft.server.Main',
        'nogui',
    ]
    sunrise_cmd = [
        str(binary),
        '--resources',
        str(lab.RESOURCES.resolve()),
        '--dedicated',
        '--nogui',
    ]
    java_records = run_side(java_cmd, out, 'java')
    sunrise_records = run_side(sunrise_cmd, out, 'sunrise')
    (out / 'java.json').write_text(json.dumps(java_records, indent=2))
    (out / 'sunrise.json').write_text(json.dumps(sunrise_records, indent=2))
    diffs = [
        (i, j, s)
        for i, (j, s) in enumerate(zip(java_records, sunrise_records, strict=True))
        if j != s
    ]
    if diffs:
        for i, j, s in diffs[:20]:
            print(f'DIFF #{i} ({j["tag"]}): {j["command"]}')
            print(f'  java:    {j["messages"]}')
            print(f'  sunrise: {s["messages"]}')
        raise SystemExit(f'snow_layer_ice parity failed with {len(diffs)} diff(s)')
    print(f'snow_layer_ice parity OK ({len(java_records)} commands matched)')


if __name__ == '__main__':
    main()
