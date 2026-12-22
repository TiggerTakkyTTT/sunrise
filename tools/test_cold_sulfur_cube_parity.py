#!/usr/bin/env python3
"""Cold Sulfur Cube (26.4, #8104) live movement, Frosted Ice disk, buoyancy, and mob_griefing parity.

Compares official vanilla 26.4 dedicated server against Sunrise dedicated server
at deterministic tick checkpoints:
- Grounded Cold Sulfur Cube (holding `minecraft:blue_ice` in `equipment.body`)
  moving across stone over water leaves a Frosted Ice disk over open source water
  while skipping obstructed water and flowing water.
- Airborne Cold Sulfur Cube does not freeze water underneath.
- Cold Sulfur Cube keeps non-buoyant behavior in deep water.
- `mob_griefing false` prevents Cold Sulfur Cube freezing.
- Clearing the held `minecraft:blue_ice` stops further freezing on movement.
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
        marker = f'cold_sulfur_end_{serial}'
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

    def check_block(x, y, z, states, tag):
        for state in states:
            record(f'execute if block {x} {y} {z} {state}', f'{tag}_{x}_{z}_{state}')

    try:
        server.wait_for(r'Done \(')
        # Wait until the console handler is accepting commands (Sunrise logs Done just before flipping started).
        for attempt in range(40):
            marker = f'console_ready_{attempt}'
            server.console(f'say {marker}')
            try:
                server.wait_for(re.escape(f'[Server] {marker}') + '$', timeout=0.5)
                break
            except AssertionError:
                continue
        else:
            raise AssertionError(f'{label}: console never became ready')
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
            'gamerule minecraft:mob_griefing true',
            'fill 0 195 0 31 198 31 stone',
            'fill 0 199 0 31 208 31 air',
        ):
            record(text, 'setup')

        # --- Scene 1: Grounded Cold Sulfur Cube moving over water ---
        # Water pool at y=199, x=2..10, z=2..10.
        # Stone pads at (4,199,5) and (5,199,5).
        # Obstructed water at (6,199,5) (stone roof at (6,200,5)).
        # Flowing water at (5,199,6) fed by source at (5,199,7), walled at (4,199,6) and (6,199,6).
        record('fill 2 199 2 10 199 10 water[level=0]', 's1_setup')
        record('setblock 4 199 5 stone', 's1_setup')
        record('setblock 5 199 5 stone', 's1_setup')
        record('setblock 6 200 5 stone', 's1_setup')
        record('setblock 4 199 6 stone', 's1_setup')
        record('setblock 6 199 6 stone', 's1_setup')
        record('setblock 5 199 6 air', 's1_setup')
        advance(10)  # let water from (5,199,7) flow into (5,199,6) as level=1
        check_block(5, 199, 6, ('water[level=1]', 'water[level=0]'), 's1_pre_flow')

        record(
            'summon minecraft:sulfur_cube 4.5 200.0 5.5 '
            '{NoAI:1b,PersistenceRequired:1b,equipment:{body:{id:"minecraft:blue_ice",count:1}},Tags:["cold_move"]}',
            's1_summon',
        )
        advance(2)
        # Move grounded cube to (5.5, 200.0, 5.5)
        record('tp @e[tag=cold_move,limit=1] 5.5 200.0 5.5', 's1_move')
        advance(2)

        # Sample key cells of the Frosted Ice footprint around (5,199,5):
        # - Open source water inside disk -> frosted_ice
        # - Obstructed water (6,199,5) -> stays water[level=0]
        # - Flowing water (5,199,6) -> stays water[level=1]
        # - Outside disk (9,199,5) -> stays water[level=0]
        for x, z in (
            (3, 5), (4, 4), (5, 3), (5, 4), (6, 4), (7, 5),
            (6, 5), (5, 6), (8, 5), (9, 5),
        ):
            check_block(
                x, 199, z,
                ('frosted_ice[age=0]', 'water[level=0]', 'water[level=1]', 'stone'),
                's1_check',
            )

        # --- Scene 2: Airborne Cold Sulfur Cube does not freeze water ---
        record('fill 14 199 2 20 199 8 water[level=0]', 's2_setup')
        record(
            'summon minecraft:sulfur_cube 17.5 203.0 5.5 '
            '{NoGravity:1b,NoAI:1b,PersistenceRequired:1b,equipment:{body:{id:"minecraft:blue_ice",count:1}},Tags:["cold_air"]}',
            's2_summon',
        )
        advance(2)
        record('tp @e[tag=cold_air,limit=1] 17.5 201.0 5.5', 's2_move')
        advance(2)
        for x, z in ((17, 5), (16, 5), (18, 5)):
            check_block(x, 199, z, ('water[level=0]', 'frosted_ice[age=0]'), 's2_check')

        # --- Scene 3: Non-buoyancy in deep water ---
        record('fill 24 196 2 28 201 6 stone', 's3_setup')
        record('fill 25 197 3 27 201 5 water[level=0]', 's3_setup')
        record(
            'summon minecraft:sulfur_cube 26.5 200.0 4.5 '
            '{NoAI:1b,PersistenceRequired:1b,equipment:{body:{id:"minecraft:blue_ice",count:1}},Tags:["cold_sink"]}',
            's3_summon',
        )
        advance(40)
        # Check if entity sank below y=198.5 (non-buoyant) vs floated near y=201
        record(
            'execute as @e[tag=cold_sink,limit=1] at @s if entity @s[y=196.5,dy=2.0]',
            's3_check_sank',
        )
        record(
            'execute as @e[tag=cold_sink,limit=1] at @s if entity @s[y=199.5,dy=3.0]',
            's3_check_floated',
        )

        # --- Scene 4: mob_griefing false blocks freezing ---
        record('gamerule minecraft:mob_griefing false', 's4_setup')
        record('fill 2 199 14 10 199 22 water[level=0]', 's4_setup')
        record('setblock 5 199 18 stone', 's4_setup')
        record('setblock 6 199 18 stone', 's4_setup')
        record(
            'summon minecraft:sulfur_cube 5.5 200.0 18.5 '
            '{NoAI:1b,PersistenceRequired:1b,equipment:{body:{id:"minecraft:blue_ice",count:1}},Tags:["cold_nogrief"]}',
            's4_summon',
        )
        advance(2)
        record('tp @e[tag=cold_nogrief,limit=1] 6.5 200.0 18.5', 's4_move')
        advance(2)
        for x, z in ((6, 17), (6, 19), (7, 18), (5, 17)):
            check_block(x, 199, z, ('water[level=0]', 'frosted_ice[age=0]'), 's4_check')

        # --- Scene 5: Clearing held blue_ice stops freezing on subsequent move ---
        record('gamerule minecraft:mob_griefing true', 's5_setup')
        record('fill 14 199 14 24 199 22 water[level=0]', 's5_setup')
        record('setblock 16 199 18 stone', 's5_setup')
        record('setblock 20 199 18 stone', 's5_setup')
        record(
            'summon minecraft:sulfur_cube 16.5 200.0 18.5 '
            '{NoAI:1b,PersistenceRequired:1b,equipment:{body:{id:"minecraft:blue_ice",count:1}},Tags:["cold_swap"]}',
            's5_summon',
        )
        advance(2)
        check_block(16, 199, 17, ('frosted_ice[age=0]', 'water[level=0]'), 's5_before_swap')
        record('item replace entity @e[tag=cold_swap,limit=1] armor.body with minecraft:air', 's5_swap')
        advance(1)
        record('tp @e[tag=cold_swap,limit=1] 20.5 200.0 18.5', 's5_move')
        advance(2)
        for x, z in ((20, 17), (20, 19), (21, 18)):
            check_block(x, 199, z, ('water[level=0]', 'frosted_ice[age=0]'), 's5_after_swap')

        return records
    finally:
        server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, help='prebuilt Sunrise server')
    parser.add_argument('--out', type=Path, default=lab.LOCAL / 'cold-sulfur-cube-parity')
    args = parser.parse_args()
    lock, jars, libraries = base.verify_artifacts()
    if args.binary:
        binary = args.binary.resolve(strict=True)
    else:
        subprocess.run(
            [
                'cargo', 'build', '--profile', 'fast', '-p', 'sunrise-game',
                '--bin', 'sunrise-client', *lab.VANILLA_GAME,
            ],
            cwd=lab.ROOT,
            check=True,
        )
        binary = lab.ROOT / 'target' / 'fast' / 'sunrise-client'
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    cp = os.pathsep.join(map(str, [jars['server'], *libraries]))
    java_cmd = ['java', '-Xmx2g', '-cp', cp, 'net.minecraft.server.Main', 'nogui']
    sunrise_cmd = [str(binary), '--resources', str(lab.RESOURCES.resolve()), '--dedicated', '--nogui']
    java_records = run_side(java_cmd, out, 'java')
    sunrise_records = run_side(sunrise_cmd, out, 'sunrise')
    (out / 'java.json').write_text(json.dumps(java_records, indent=2))
    (out / 'sunrise.json').write_text(json.dumps(sunrise_records, indent=2))
    diffs = []
    for j, s in zip(java_records, sunrise_records, strict=True):
        if j['tag'] and ('_check' in j['tag'] or '_pre_' in j['tag'] or '_before_' in j['tag'] or '_after_' in j['tag']):
            if j['messages'] != s['messages']:
                diffs.append((j, s))
    if diffs:
        for j, s in diffs:
            print(f'DIFF ({j["tag"]}): {j["command"]}')
            print(f'  java:    {j["messages"]}')
            print(f'  sunrise: {s["messages"]}')
        raise SystemExit(f'cold_sulfur_cube parity failed with {len(diffs)} diff(s)')
    print('cold_sulfur_cube parity OK:')
    for j in java_records:
        if j['tag'] and ('_check' in j['tag'] or '_pre_' in j['tag'] or '_before_' in j['tag'] or '_after_' in j['tag']):
            if any('Test passed' in m for m in j['messages']):
                print(f'  {j["tag"]}: {j["messages"]}')


if __name__ == '__main__':
    main()
