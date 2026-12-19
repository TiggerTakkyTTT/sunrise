#!/usr/bin/env python3
"""Frosted Ice (26.4 #8108) state-change vibration parity.

Compares official vanilla 26.4 RC1 dedicated server against Sunrise dedicated
server at deterministic tick checkpoints:
- Intermediate aging (`age=0..2 -> age+1`): emits `minecraft:block_change` (freq 11)
- Final melting (`age=3 -> water`): emits `minecraft:block_destroy` (freq 12)
- Neighbor propagation: `age=3` melting ages adjacent `age=0` frosted ice
- Wool occlusion: a sculk sensor encased behind `white_wool` ignores Frosted Ice vibrations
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
        marker = f'frosted_ice_end_{serial}'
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

        # Scene 1 (z=4): Open sculk sensor at (6, 200, 4) listening to isolated frosted_ice[age=0]
        #   at (4, 200, 4). Distance = 2 blocks (2 ticks travel). No frosted_ice neighbor so
        #   neighborChanged will not melt it prematurely; first scheduled tick fires in 60..120 ticks.
        record('setblock 6 200 4 sculk_sensor', 's1_setup')
        record('setblock 4 200 4 frosted_ice[age=0]', 's1_setup')

        # Scene 2 (z=14): Wool-occluded sculk sensor at (6, 200, 14) completely enclosed in white_wool,
        #   next to isolated frosted_ice[age=0] at (4, 200, 14).
        record('fill 5 199 13 7 201 15 white_wool', 's2_setup')
        record('setblock 6 200 14 sculk_sensor', 's2_setup')
        record('setblock 4 200 14 frosted_ice[age=0]', 's2_setup')

        # Scene 3 (z=24): Final melt via neighborChanged + propagation.
        #   Open sculk sensor at (8, 200, 24), frosted_ice[age=3] at (6, 200, 24),
        #   and frosted_ice[age=0] neighbor at (5, 200, 24).
        record('setblock 8 200 24 sculk_sensor', 's3_setup')
        record('setblock 6 200 24 frosted_ice[age=3]', 's3_setup')
        record('setblock 5 200 24 frosted_ice[age=0]', 's3_setup')

        # Check s3 immediate melt (block_destroy -> freq 12) at tick 10, then step through
        # the 60..120 first-tick aging window for s1/s2 so we observe s1 activate with
        # freq 11 (block_change) while s2 stays wool-occluded (inactive, freq 0).
        checkpoints = (1, 10, 60, 85, 110, 135)
        prev = 0
        for tick in checkpoints:
            advance(tick - prev)
            prev = tick
            t = f't{tick}'
            for name, x, y, z in (
                ('s1_ice', 4, 200, 4),
                ('s2_ice', 4, 200, 14),
                ('s3_ice', 6, 200, 24),
                ('s3_nbr', 5, 200, 24),
            ):
                for st in (
                    'frosted_ice[age=0]',
                    'frosted_ice[age=1]',
                    'frosted_ice[age=2]',
                    'water[level=0]',
                ):
                    record(f'execute if block {x} {y} {z} {st}', f'{t}_{name}')
            for name, x, y, z in (
                ('s1_sensor', 6, 200, 4),
                ('s2_sensor_wool', 6, 200, 14),
                ('s3_sensor', 8, 200, 24),
            ):
                record(
                    f'execute if block {x} {y} {z} sculk_sensor[sculk_sensor_phase=active]',
                    f'{t}_{name}_active',
                )
                record(
                    f'execute if block {x} {y} {z} sculk_sensor[power=12]',
                    f'{t}_{name}_p12',
                )
                record(
                    f'data get block {x} {y} {z} last_vibration_frequency',
                    f'{t}_{name}_freq',
                )

        return records
    finally:
        server.stop()


def summarize(records):
    """Extract RNG-independent vibration outcomes per scene."""
    out = {}
    for name in ('s1_sensor', 's2_sensor_wool', 's3_sensor'):
        freqs = []
        for r in records:
            tag = r['tag'] or ''
            if tag.endswith(f'_{name}_freq'):
                for m in r['messages']:
                    hit = re.search(r'data:\s*(\d+)', m)
                    if hit:
                        val = int(hit.group(1))
                        if val != 0:
                            freqs.append(val)
        activated = any(
            (r['tag'] or '').endswith(f'_{name}_active')
            and any('Test passed' in msg for msg in r['messages'])
            for r in records
        )
        p12 = any(
            (r['tag'] or '').endswith(f'_{name}_p12')
            and any('Test passed' in msg for msg in r['messages'])
            for r in records
        )
        out[name] = {
            'activated': activated,
            'power_12': p12,
            'nonzero_frequencies': sorted(set(freqs)),
        }
    out['s1_aged'] = any(
        (r['tag'] or '').endswith('_s1_ice')
        and 'frosted_ice[age=1]' in r['command']
        and any('Test passed' in msg for msg in r['messages'])
        for r in records
    )
    out['s2_aged'] = any(
        (r['tag'] or '').endswith('_s2_ice')
        and 'frosted_ice[age=1]' in r['command']
        and any('Test passed' in msg for msg in r['messages'])
        for r in records
    )
    out['s3_melted'] = any(
        (r['tag'] or '').endswith('_s3_ice')
        and 'water[level=0]' in r['command']
        and any('Test passed' in msg for msg in r['messages'])
        for r in records
    )
    return out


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
        default=lab.LOCAL / 'frosted-ice-parity',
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
    java_summary = summarize(java_records)
    sunrise_summary = summarize(sunrise_records)
    expected_summary = {
        's1_sensor': {'activated': True, 'power_12': True, 'nonzero_frequencies': [11]},
        's2_sensor_wool': {'activated': False, 'power_12': False, 'nonzero_frequencies': []},
        's3_sensor': {'activated': True, 'power_12': True, 'nonzero_frequencies': [12]},
        's1_aged': True,
        's2_aged': True,
        's3_melted': True,
    }
    if java_summary != sunrise_summary or java_summary != expected_summary:
        print('expected:', json.dumps(expected_summary, indent=2))
        print('java:    ', json.dumps(java_summary, indent=2))
        print('sunrise: ', json.dumps(sunrise_summary, indent=2))
        raise SystemExit('frosted_ice parity failed')
    print(f'frosted_ice parity OK (summary matched vanilla 26.4: {json.dumps(sunrise_summary)})')


if __name__ == '__main__':
    main()
