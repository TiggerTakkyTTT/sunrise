#!/usr/bin/env python3
"""Brittle Ice (26.4) cracking, propagation, formation, exemptions, and loot parity.

Compares official vanilla 26.4 dedicated server against Sunrise dedicated server
at deterministic tick checkpoints:
- Living entity stepOn cracking & 24-tick per-block cooldown (`age=0..3` -> air)
- Non-recursive 6-direction neighbor crack propagation when `age=3` breaks
- `mob_griefing` false vs true for mobs, armor stands, and down-attached shulkers
- Exempt `#minecraft:does_not_break_brittle_ice` mobs (`frostbite`, `stray`)
- Water + horizontal Blue Ice formation (source & flowing) vs vertical non-formation
- Lily pad survival on Brittle Ice
- Silk Touch vs plain pickaxe block loot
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
        marker = f'brittle_ice_end_{serial}'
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

    def check_age(x, y, z, expected_ages, tag):
        for state in expected_ages:
            record(f'execute if block {x} {y} {z} {state}', tag)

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
            'gamerule minecraft:mob_griefing true',
            'fill 0 198 0 31 199 31 stone',
            'fill 0 200 0 31 206 31 air',
        ):
            record(text, 'setup')

        # Helper: enclose a mob at (x, 201..202, z) so it stays on (x, 200, z) and out of sunlight
        def pen(x, z, tag):
            for dx, dz in ((-1, 0), (1, 0), (0, -1), (0, 1)):
                record(f'setblock {x + dx} 201 {z + dz} stone', tag)
                record(f'setblock {x + dx} 202 {z + dz} stone', tag)
            record(f'setblock {x} 203 {z} stone', tag)

        # Scene 1 (x=2..4, z=2): Live Zombie cracking + 24-tick cooldown + 6-dir propagation
        # Center (3, 200, 2) starts at age=0, east neighbor (4, 200, 2) age=0, west (2, 200, 2) age=3
        record('setblock 3 200 2 brittle_ice[age=0]', 's1_setup')
        record('setblock 4 200 2 brittle_ice[age=0]', 's1_setup')
        record('setblock 2 200 2 brittle_ice[age=3]', 's1_setup')
        record('setblock 1 200 2 brittle_ice[age=0]', 's1_setup')  # should NOT be touched (non-recursive)
        record('setblock 3 199 2 air', 's1_setup')
        pen(3, 2, 's1_setup')
        record(
            'summon minecraft:zombie 3.5 201.0 2.5 {PersistenceRequired:1b}',
            's1_summon',
        )

        # Scene 2 (x=8, z=2): Live exempt Frostbite
        record('setblock 8 200 2 brittle_ice[age=0]', 's2_setup')
        pen(8, 2, 's2_setup')
        record(
            'summon minecraft:frostbite 8.5 201.0 2.5 {PersistenceRequired:1b}',
            's2_summon',
        )

        # Scene 3 (x=11, z=2): Live exempt Stray
        record('setblock 11 200 2 brittle_ice[age=0]', 's3_setup')
        pen(11, 2, 's3_setup')
        record(
            'summon minecraft:stray 11.5 201.0 2.5 {PersistenceRequired:1b}',
            's3_summon',
        )

        # Scene 4 (x=14, z=2): Down-attached Shulker cracks brittle ice below it
        record('setblock 14 200 2 brittle_ice[age=0]', 's4_setup')
        record(
            'summon minecraft:shulker 14.5 201.0 2.5 {NoAI:1b,PersistenceRequired:1b}',
            's4_summon',
        )

        # Scene 5 (x=17, z=2): Armor stand cracks brittle ice (LivingEntity)
        record('setblock 17 200 2 brittle_ice[age=0]', 's5_setup')
        record(
            'summon minecraft:armor_stand 17.5 201.0 2.5 {PersistenceRequired:1b}',
            's5_summon',
        )

        # Scene 6 (x=20, z=2): Lily pad survives on brittle ice
        record('setblock 20 200 2 brittle_ice[age=0]', 's6_setup')
        record('setblock 20 201 2 lily_pad', 's6_setup')

        # Scene 7 (x=2..8, z=10): Water + Blue Ice horizontal formation vs vertical non-formation
        # Horizontal: place blue_ice then water next to it -> brittle_ice[age=0]
        record('setblock 2 200 10 blue_ice', 's7_setup')
        record('setblock 3 200 10 water[level=0]', 's7_setup')
        # Horizontal flowing water: water[level=1] next to blue_ice -> brittle_ice[age=0]
        record('setblock 5 200 10 blue_ice', 's7_setup')
        record('setblock 6 200 10 water[level=1]', 's7_setup')
        # Vertical (above/below blue_ice): must remain water and spread normally (no secondary sources)
        record('setblock 8 199 10 blue_ice', 's7_setup')
        record('setblock 8 200 10 water[level=0]', 's7_setup')
        record('setblock 8 201 10 blue_ice', 's7_setup')

        # Check immediate formation & lily pad before stepping
        record('execute if block 3 200 10 brittle_ice[age=0]', 't0_water_horiz_src')
        record('execute if block 6 200 10 brittle_ice[age=0]', 't0_water_horiz_flow')
        record('execute if block 8 200 10 water[level=0]', 't0_water_vert_stays')
        record('execute if block 20 201 2 lily_pad', 't0_lily_pad')

        # Step through cracking timeline:
        # Tick 1: first crack (age=1), cooldown 24 ticks
        # Tick 24: still age=1 (cooldown active)
        # Tick 25: age=2
        # Tick 49: age=3
        # Tick 73: center breaks -> air; east (4,200,2) -> age=1; west (2,200,2) -> air; far-west (1,200,2) stays age=0
        checkpoints = (1, 24, 25, 49, 73, 74, 98)
        prev = 0
        for tick in checkpoints:
            advance(tick - prev)
            prev = tick
            t = f't{tick}'
            check_age(3, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]', 'brittle_ice[age=2]', 'brittle_ice[age=3]', 'air'), f'{t}_zombie_center')
            check_age(4, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]', 'air'), f'{t}_zombie_east')
            check_age(2, 200, 2, ('brittle_ice[age=3]', 'air'), f'{t}_zombie_west')
            check_age(1, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]'), f'{t}_zombie_far_west')
            check_age(8, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]'), f'{t}_frostbite')
            check_age(11, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]'), f'{t}_stray')
            check_age(14, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]', 'brittle_ice[age=2]', 'brittle_ice[age=3]', 'air'), f'{t}_shulker')
            check_age(17, 200, 2, ('brittle_ice[age=0]', 'brittle_ice[age=1]', 'brittle_ice[age=2]', 'brittle_ice[age=3]', 'air'), f'{t}_armor_stand')
            record('execute if block 20 201 2 lily_pad', f'{t}_lily_pad')
        # Verify uncontained water from (8, 200, 10) spread normally without secondary sources
        # and turned flowing water adjacent to (5, 200, 10) blue_ice into brittle_ice.
        record('execute if block 7 200 9 water[level=2]', 't98_water_diag_flowing')
        record('execute if block 8 200 3 water[level=7]', 't98_water_edge_7')
        record('execute if block 8 200 2 air', 't98_water_past_7_air')
        record('execute if block 5 200 9 brittle_ice[age=0]', 't98_water_spread_to_blue_ice')

        # Scene 8: mob_griefing false prevents live zombie, shulker, and armor stand cracking
        record('gamerule minecraft:mob_griefing false', 's8_setup')
        record('setblock 3 200 18 brittle_ice[age=0]', 's8_setup')
        pen(3, 18, 's8_setup')
        record('summon minecraft:zombie 3.5 201.0 18.5 {PersistenceRequired:1b}', 's8_setup')
        record('setblock 6 200 18 brittle_ice[age=0]', 's8_setup')
        record('summon minecraft:shulker 6.5 201.0 18.5 {NoAI:1b,PersistenceRequired:1b}', 's8_setup')
        record('setblock 9 200 18 brittle_ice[age=0]', 's8_setup')
        record('summon minecraft:armor_stand 9.5 201.0 18.5 {PersistenceRequired:1b}', 's8_setup')
        advance(5)
        record('execute if block 3 200 18 brittle_ice[age=0]', 's8_zombie_no_grief')
        record('execute if block 6 200 18 brittle_ice[age=0]', 's8_shulker_no_grief')
        record('execute if block 9 200 18 brittle_ice[age=0]', 's8_stand_no_grief')

        # Scene 9: Loot table — Silk Touch drops brittle_ice, plain pickaxe drops nothing
        record('setblock 14 200 18 brittle_ice[age=0]', 's9_setup')
        record('setblock 14 201 18 chest', 's9_setup')
        record('loot insert 14 201 18 mine 14 200 18 minecraft:diamond_pickaxe', 's9_plain_loot')
        record('setblock 16 201 18 chest', 's9_setup')
        record(
            'loot insert 16 201 18 mine 14 200 18 minecraft:diamond_pickaxe[minecraft:enchantments={"minecraft:silk_touch":1}]',
            's9_silk_loot',
        )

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
        default=lab.LOCAL / 'brittle-ice-parity',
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
        raise SystemExit(f'brittle_ice parity failed with {len(diffs)} diff(s)')
    print(f'brittle_ice parity OK ({len(java_records)} commands matched)')


if __name__ == '__main__':
    main()
