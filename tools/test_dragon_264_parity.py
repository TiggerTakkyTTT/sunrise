#!/usr/bin/env python3
"""Focused Vanilla 26.4 RC1 differential parity for Ender Dragon batch (#8217, #8218, #8243).

Compares official vanilla 26.4 RC1 dedicated server against Sunrise dedicated
server at deterministic tick checkpoints:
- #8217: Ender Dragon Landing phase vertical velocity & descent (ydd * 0.1).
- #8218: Dragon fireball owned by the dragon ignores its owner dragon's parts
  during flight (no self-collision cloud), reaches a stone wall behind it and
  spawns an area_effect_cloud there; a non-owner fireball at the same spot hits
  the dragon part immediately.
- #8243: AbstractHurtingProjectile upper vertical bound (`blockY > maxY + 30`,
  349.5 survives vs 350.5 discarded/exploded in Overworld) and lower bound
  (`y < minY - 64`, -127.5 survives vs -128.5 discarded) across dragon_fireball,
  small_fireball, fireball (LargeFireball), wither_skull, and wind_charge.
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
        marker = f'dragon264_end_{serial}'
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
        reply('forceload add -16 -16 31 31')
        deadline = time.monotonic() + 300
        while True:
            remaining = deadline - time.monotonic()
            assert remaining > 0, f'{label}: scene chunks did not load'
            ready = [
                reply(f'execute if loaded {x} 100 {z}', remaining)
                for x in (-16, 0, 16)
                for z in (-16, 0, 16)
            ]
            if all(any('Test passed' in m for m in msgs) for msgs in ready):
                break

        for text in (
            'gamerule minecraft:random_tick_speed 0',
            'gamerule minecraft:spawn_mobs false',
            'gamerule minecraft:mob_griefing false',
            'fill -4 64 -4 4 64 4 end_stone',
            'fill 28 96 12 28 106 20 stone',
        ):
            record(text, 'setup')

        # --- #8217: Ender Dragon Landing dive vertical acceleration (ydd * 0.1) ---
        reply('kill @e[type=minecraft:ender_dragon]')
        reply('summon minecraft:ender_dragon 8.5 130.0 8.5 {DragonPhase:3,Rotation:[0.0f,0.0f]}')
        advance(1)
        record('data get entity @e[type=minecraft:ender_dragon,limit=1] Pos[1] 1000', '8217_landing_y_t1')
        record('data get entity @e[type=minecraft:ender_dragon,limit=1] Motion[1] 1000', '8217_landing_vy_t1')
        advance(9)
        record('data get entity @e[type=minecraft:ender_dragon,limit=1] Pos[1] 1000', '8217_landing_y_t10')
        record('data get entity @e[type=minecraft:ender_dragon,limit=1] Motion[1] 1000', '8217_landing_vy_t10')
        reply('kill @e[type=minecraft:ender_dragon]')

        # --- #8218: Dragon fireball ignores owner dragon parts during flight ---
        reply('kill @e[type=minecraft:dragon_fireball]')
        reply('kill @e[type=minecraft:area_effect_cloud]')
        # SittingScanning (DragonPhase:6) keeps the dragon stationary while ticking all 8 parts into place.
        reply('summon minecraft:ender_dragon 16.5 100.0 16.5 {DragonPhase:6,UUID:[I;1,2,3,4],Rotation:[0.0f,0.0f]}')
        advance(1)
        # Owner-matched fireball launched from x=13.5 straight through the dragon's body part at x=16.5 toward wall x=28.
        reply('summon minecraft:dragon_fireball 13.5 102.0 16.5 {Owner:[I;1,2,3,4],Motion:[1.0d,0.0d,0.0d],acceleration_power:0.1d}')
        advance(4)
        record('execute if entity @e[type=minecraft:dragon_fireball]', '8218_owner_alive_t4')
        record('execute if entity @e[type=minecraft:area_effect_cloud]', '8218_owner_no_cloud_t4')
        advance(16)
        record('execute if entity @e[type=minecraft:dragon_fireball]', '8218_owner_hit_wall_t20')
        record('execute if entity @e[type=minecraft:area_effect_cloud]', '8218_owner_cloud_at_wall_t20')
        # Control: non-owner fireball at the exact same spot hits the dragon part and spawns a cloud.
        reply('kill @e[type=minecraft:dragon_fireball]')
        reply('kill @e[type=minecraft:area_effect_cloud]')
        reply('summon minecraft:dragon_fireball 13.5 102.0 16.5 {Motion:[1.0d,0.0d,0.0d],acceleration_power:0.1d}')
        advance(4)
        record('execute if entity @e[type=minecraft:dragon_fireball]', '8218_non_owner_hit_dragon_t4')
        record('execute if entity @e[type=minecraft:area_effect_cloud]', '8218_non_owner_cloud_t4')
        reply('kill @e[type=minecraft:ender_dragon]')
        reply('kill @e[type=minecraft:dragon_fireball]')
        reply('kill @e[type=minecraft:area_effect_cloud]')

        # --- #8243: Hurting projectile vertical bounds (Overworld maxY=319 -> 349.5 ok, 350.5 kill; minY=-64 -> -127.5 ok, -128.5 kill) ---
        kinds = [
            ('dragon_fireball', 'minecraft:dragon_fireball', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d}'),
            ('small_fireball', 'minecraft:small_fireball', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d}'),
            ('large_fireball', 'minecraft:fireball', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d,ExplosionPower:1b}'),
            ('wither_skull', 'minecraft:wither_skull', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d}'),
            ('wind_charge', 'minecraft:wind_charge', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d}'),
            ('breeze_wind_charge', 'minecraft:breeze_wind_charge', '{Motion:[0.0d,0.0d,0.0d],acceleration_power:0.0d}'),
        ]
        for short, entity_id, nbt in kinds:
            for case, y in (
                ('top_inside', '349.5'),
                ('top_above', '350.5'),
                ('bot_inside', '-127.5'),
                ('bot_below', '-128.5'),
            ):
                reply(f'kill @e[type={entity_id}]')
                reply(f'summon {entity_id} 8.5 {y} 8.5 {nbt}')
                advance(1)
                record(f'execute if entity @e[type={entity_id}]', f'8243_{short}_{case}')
                reply(f'kill @e[type={entity_id}]')

        # --- #8243 killFromHeight effect witnesses at y=350.5 (explosion vs wind burst vs clean discard) ---
        for short, entity_id, nbt in kinds:
            reply('kill @e[type=minecraft:pig]')
            reply('kill @e[type=minecraft:area_effect_cloud]')
            reply(f'kill @e[type={entity_id}]')
            reply('summon minecraft:pig 9.0 350.5 8.5 {NoGravity:1b,NoAI:1b}')
            reply(f'summon {entity_id} 8.0 350.5 8.5 {nbt}')
            advance(1)
            record('data get entity @e[type=minecraft:pig,limit=1] Health 10', f'8243_fx_{short}_hp')
            record('data get entity @e[type=minecraft:pig,limit=1] Motion[0] 1000', f'8243_fx_{short}_vx')
            if short == 'dragon_fireball':
                record('execute if entity @e[type=minecraft:area_effect_cloud]', '8243_fx_dragon_fireball_cloud')
            reply('kill @e[type=minecraft:pig]')
            reply('kill @e[type=minecraft:area_effect_cloud]')
            reply(f'kill @e[type={entity_id}]')
    finally:
        server.stop()

    (out / f'{label}.json').write_text(json.dumps(records, indent=2) + '\n')
    return records


def parse_scaled_int(messages):
    for msg in messages:
        m = re.search(r'is:?\s+(-?\d+)', msg)
        if m:
            return int(m.group(1))
    return None


def passed(messages):
    return any('Test passed' in m for m in messages)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--binary', type=Path, default=None)
    parser.add_argument('--work-dir', type=Path, default=lab.LOCAL / 'dragon-264-parity')
    args = parser.parse_args()

    lock, jars, libraries = base.verify_artifacts()
    build = args.work_dir.resolve()
    build.mkdir(parents=True, exist_ok=True)
    binary = args.binary.resolve() if args.binary is not None else None
    if binary is None:
        metadata = json.loads(subprocess.check_output(
            ['cargo', 'metadata', '--no-deps', '--format-version', '1'],
            cwd=lab.ROOT, text=True,
        ))
        binary = Path(metadata['target_directory']) / 'fast' / (
            'sunrise-client.exe' if os.name == 'nt' else 'sunrise-client'
        )
    assert binary.exists(), f'sunrise-client binary not found: {binary}'

    dependencies = os.pathsep.join(map(str, [jars['server'], *libraries]))
    vanilla_cmd = ['java', '-Xmx2g', '-Duser.timezone=UTC', '-cp', dependencies, 'net.minecraft.server.Main', 'nogui']
    sunrise_cmd = [str(binary), '--resources', str(lab.RESOURCES), '--dedicated', '--nogui']

    vanilla = run_side(vanilla_cmd, build, 'vanilla')
    sunrise = run_side(sunrise_cmd, build, 'sunrise')
    assert len(vanilla) == len(sunrise)

    by_tag_v = {r['tag']: r['messages'] for r in vanilla if r['tag']}
    by_tag_s = {r['tag']: r['messages'] for r in sunrise if r['tag']}

    failures = []
    # #8217 checks: exact integer-scaled Pos[1] and Motion[1] (1/1000 block) and downward dive
    for tag in ('8217_landing_y_t1', '8217_landing_vy_t1', '8217_landing_y_t10', '8217_landing_vy_t10'):
        vv = parse_scaled_int(by_tag_v[tag])
        sv = parse_scaled_int(by_tag_s[tag])
        if vv is None or sv is None or vv != sv:
            failures.append(f'{tag}: vanilla={vv} sunrise={sv} (raw v={by_tag_v[tag]} s={by_tag_s[tag]})')
    if (vy10 := parse_scaled_int(by_tag_v['8217_landing_vy_t10'])) is not None and vy10 >= -100:
        failures.append(f'8217_landing_vy_t10 did not show strong downward dive: {vy10}')

    # #8218 checks: owner fireball passes dragon & hits wall; non-owner fireball hits dragon
    expected_8218 = {
        '8218_owner_alive_t4': True,
        '8218_owner_no_cloud_t4': False,
        '8218_owner_hit_wall_t20': False,
        '8218_owner_cloud_at_wall_t20': True,
        '8218_non_owner_hit_dragon_t4': False,
        '8218_non_owner_cloud_t4': True,
    }
    for tag, want in expected_8218.items():
        vp, sp = passed(by_tag_v[tag]), passed(by_tag_s[tag])
        if vp != want or sp != want:
            failures.append(f'{tag}: want={want} vanilla={vp} sunrise={sp}')

    # #8243 checks: every hurting projectile survives inside bounds and is discarded beyond bounds
    all_kinds = ('dragon_fireball', 'small_fireball', 'large_fireball', 'wither_skull', 'wind_charge', 'breeze_wind_charge')
    for short in all_kinds:
        for case, want in (
            ('top_inside', True),
            ('top_above', False),
            ('bot_inside', True),
            ('bot_below', False),
        ):
            tag = f'8243_{short}_{case}'
            vp, sp = passed(by_tag_v[tag]), passed(by_tag_s[tag])
            if vp != want or sp != want:
                failures.append(f'{tag}: want={want} vanilla={vp} sunrise={sp}')

    # #8243 killFromHeight effect checks: explosion vs wind burst vs clean discard
    fx_report = {}
    for short in all_kinds:
        hp_v = parse_scaled_int(by_tag_v[f'8243_fx_{short}_hp'])
        hp_s = parse_scaled_int(by_tag_s[f'8243_fx_{short}_hp'])
        vx_v = parse_scaled_int(by_tag_v[f'8243_fx_{short}_vx'])
        vx_s = parse_scaled_int(by_tag_s[f'8243_fx_{short}_vx'])
        fx_report[short] = {'hp': {'vanilla': hp_v, 'sunrise': hp_s}, 'vx': {'vanilla': vx_v, 'sunrise': vx_s}}
        if hp_v is None or hp_s is None or hp_v != hp_s:
            failures.append(f'8243_fx_{short}_hp: vanilla={hp_v} sunrise={hp_s}')
        if vx_v is None or vx_s is None or vx_v != vx_s:
            failures.append(f'8243_fx_{short}_vx: vanilla={vx_v} sunrise={vx_s}')
        if short in ('dragon_fireball', 'small_fireball'):
            if hp_v != 100 or vx_v != 0:
                failures.append(f'8243_fx_{short}: expected clean discard (hp=100, vx=0), got hp={hp_v}, vx={vx_v}')
        elif short in ('large_fireball', 'wither_skull'):
            if hp_v is None or hp_v >= 100 or vx_v is None or vx_v <= 0:
                failures.append(f'8243_fx_{short}: expected explosion damage+push, got hp={hp_v}, vx={vx_v}')
        elif short in ('wind_charge', 'breeze_wind_charge'):
            if hp_v != 100 or vx_v is None or vx_v <= 0:
                failures.append(f'8243_fx_{short}: expected wind burst push without damage, got hp={hp_v}, vx={vx_v}')
    cloud_v = passed(by_tag_v['8243_fx_dragon_fireball_cloud'])
    cloud_s = passed(by_tag_s['8243_fx_dragon_fireball_cloud'])
    fx_report['dragon_fireball_cloud'] = {'vanilla': cloud_v, 'sunrise': cloud_s}
    if cloud_v or cloud_s:
        failures.append(f'8243_fx_dragon_fireball_cloud: expected False, got vanilla={cloud_v} sunrise={cloud_s}')

    report = {
        'minecraft': lock['minecraft']['version'],
        'passed': not failures,
        'failures': failures,
        '8217': {
            tag: {'vanilla': parse_scaled_int(by_tag_v[tag]), 'sunrise': parse_scaled_int(by_tag_s[tag])}
            for tag in ('8217_landing_y_t1', '8217_landing_vy_t1', '8217_landing_y_t10', '8217_landing_vy_t10')
        },
        '8218': {
            tag: {'vanilla': passed(by_tag_v[tag]), 'sunrise': passed(by_tag_s[tag])}
            for tag in expected_8218
        },
        '8243': {
            f'{short}_{case}': {
                'vanilla': passed(by_tag_v[f'8243_{short}_{case}']),
                'sunrise': passed(by_tag_s[f'8243_{short}_{case}']),
            }
            for short in all_kinds
            for case in ('top_inside', 'top_above', 'bot_inside', 'bot_below')
        },
        '8243_effects': fx_report,
    }
    (build / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    if failures:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
