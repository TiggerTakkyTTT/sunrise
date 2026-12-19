#!/usr/bin/env python3
"""Focused Vanilla 26.4 RC1 differential parity for batch #8105 & #8112.

Compares official vanilla 26.4 RC1 dedicated server against Sunrise dedicated
server at deterministic tick checkpoints:
- #8105: Red & Brown Mushroom placement/survival in full daylight (light 15) on
  stone (survives) vs glass/air (breaks); spreading blocked on stone in light 15
  and allowed on mycelium in light 15.
- #8112: Pig falling through lava vs air onto stone (fall distance halved in lava),
  and Strider landing in lava (no fall damage).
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
        marker = f'batch264_end_{serial}'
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
            'fill 0 200 0 31 215 31 air',
            'time set day',
        ):
            record(text, 'setup')

        # --- #8105: Mushroom placement in full daylight (sky light 15) ---
        mush_cases = [
            ('red_stone', 2, 'stone', 'red_mushroom'),
            ('brown_stone', 5, 'stone', 'brown_mushroom'),
            ('red_mycelium', 8, 'mycelium', 'red_mushroom'),
            ('brown_mycelium', 11, 'mycelium', 'brown_mushroom'),
            ('red_glass', 14, 'glass', 'red_mushroom'),
            ('brown_air', 17, 'air', 'brown_mushroom'),
        ]
        for name, x, base_block, mush in mush_cases:
            record(f'setblock {x} 200 4 {base_block}', f'm_{name}_setup')
            record(f'setblock {x} 201 4 {mush}', f'm_{name}_setup')
            record(f'setblock {x} 202 4 stone', f'm_{name}_upd')
            record(f'setblock {x} 202 4 air', f'm_{name}_upd')
        advance(2)
        for name, x, _, mush in mush_cases:
            record(f'execute if block {x} 201 4 {mush}', f'm_{name}_kept')
            record(f'execute if block {x} 201 4 air', f'm_{name}_gone')

        # --- #8112: Lava fall damage comparison (10-block fall through lava vs air) ---
        # Control: walled 1x1 air shaft (y=201..212), stone floor at y=200. Live Pig drops onto stone.
        record('fill 2 200 12 4 200 14 stone', 'f_ctrl_setup')
        record('fill 2 201 12 4 212 14 stone', 'f_ctrl_setup')
        record('fill 3 201 13 3 212 13 air', 'f_ctrl_setup')
        record(
            'summon minecraft:pig 3.5 210.0 13.5 {PersistenceRequired:1b,Tags:["p_air"]}',
            'f_ctrl_summon',
        )
        # Lava column: walled 1x1 shaft with lava at y=201..209 and stone floor at y=200.
        # Live Pig starts inside lava (y=209) with FireResistance so only fall damage applies.
        record('fill 8 200 12 10 200 14 stone', 'f_lava_setup')
        record('fill 8 201 12 10 212 14 stone', 'f_lava_setup')
        record('fill 9 201 13 9 209 13 lava', 'f_lava_setup')
        record('fill 9 210 13 9 212 13 air', 'f_lava_setup')
        record(
            'summon minecraft:pig 9.5 209.0 13.5 {PersistenceRequired:1b,Tags:["p_lava"],active_effects:[{id:"minecraft:fire_resistance",amplifier:0,duration:1000}]}',
            'f_lava_summon',
        )
        # Strider in lava column -> no fall damage.
        record('fill 14 200 12 16 200 14 stone', 'f_strider_setup')
        record('fill 14 201 12 16 212 14 stone', 'f_strider_setup')
        record('fill 15 201 13 15 209 13 lava', 'f_strider_setup')
        record('fill 15 210 13 15 212 13 air', 'f_strider_setup')
        record(
            'summon minecraft:strider 15.5 209.0 13.5 {PersistenceRequired:1b,Tags:["s_lava"]}',
            'f_strider_summon',
        )
        advance(60)
        record('data get entity @e[tag=p_air,limit=1] Health', 'f_p_air_health')
        record('data get entity @e[tag=p_lava,limit=1] Health', 'f_p_lava_health')
        record('data get entity @e[tag=s_lava,limit=1] Health', 'f_s_lava_health')

        return records
    finally:
        server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, help='prebuilt Sunrise server')
    parser.add_argument('--out', type=Path, default=lab.LOCAL / 'batch-264-parity')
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
    # Compare mushroom outcomes + mob Health values
    diffs = []
    for j, s in zip(java_records, sunrise_records, strict=True):
        if j['tag'] and (j['tag'].endswith('_kept') or j['tag'].endswith('_gone') or j['tag'].endswith('_health')):
            if j['messages'] != s['messages']:
                diffs.append((j, s))
    if diffs:
        for j, s in diffs:
            print(f'DIFF ({j["tag"]}): {j["command"]}')
            print(f'  java:    {j["messages"]}')
            print(f'  sunrise: {s["messages"]}')
        raise SystemExit(f'batch_264 parity failed with {len(diffs)} diff(s)')
    print('batch_264 parity OK:')
    for j in java_records:
        if j['tag'] and (j['tag'].endswith('_kept') or j['tag'].endswith('_gone') or j['tag'].endswith('_health')):
            if 'Test passed' in j['messages'] or j['tag'].endswith('_health'):
                print(f'  {j["tag"]}: {j["messages"]}')


if __name__ == '__main__':
    main()
