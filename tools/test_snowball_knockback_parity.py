#!/usr/bin/env python3
"""Focused 26.4 RC1 verification for #8107 (Snowball knockback hitting players) and 26.4 Login.

Runs:
1. Live Sunrise dedicated server with two real Sunrise clients (`Tester` and `Thrower`)
   to verify end-to-end authoritative server behavior:
   - Survival player hit by `minecraft:snowball`: 0 damage (Health=200),
     knockback in projectile velocity direction (+X).
   - Survival player hit by `minecraft:snowball` with untagged Item (`minecraft:stone`):
     rejected by `#minecraft:knocks_back_players_even_with_zero_damage` (x=8500).
   - Survival player hit by `minecraft:egg`: rejected (x=8500).
   - Creative player hit by `minecraft:snowball`: rejected (x=8500).
   - Multiplayer PvP (`Thrower`-owned snowball hitting `Tester`):
     - `gamerule minecraft:pvp false`: rejected (x=8500).
     - `gamerule minecraft:pvp true`: accepted (Health=200, x > 8600).
   - Blaze hit by `minecraft:snowball`: 3 damage (Health 200 -> 170).
2. Live Vanilla 26.4 RC1 dedicated server (with default `network-compression-threshold=256`):
   - Confirms Sunrise client completes 26.4 Login (`ClientboundSetupCompressionPacket` staging +
     `ClientboundLoginFinishedPacket` `options` byte) and Configuration (`Tester joined the game`).
   - Confirms Blaze 3-damage parity (`170`).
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
VICTIM = 'Tester'
THROWER = 'Thrower'


def make_props(port, compression='256'):
    return {
        'server-ip': '127.0.0.1',
        'server-port': str(port),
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
        'network-compression-threshold': compression,
    }


def setup_dir(directory, port, compression='256'):
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    (directory / 'server.properties').write_text(
        ''.join(f'{k}={escape(v)}\n' for k, v in make_props(port, compression).items()),
        encoding='iso-8859-1',
    )
    (directory / 'eula.txt').write_text('eula=true\n')


def make_console(server, label):
    serial = 0

    def reply(text, timeout=60):
        nonlocal serial
        serial += 1
        marker = f'sb8107_end_{serial}'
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

    def advance(ticks):
        start = game_time(server)
        reply(f'tick step {ticks}')
        deadline = time.monotonic() + 60
        while game_time(server) < start + ticks:
            assert time.monotonic() < deadline, f'{label}: tick step stalled'
        assert game_time(server) == start + ticks

    return reply, advance


def launch_client(binary, port, name, client_dir, log_path):
    client_dir.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env.update({
        'SUNRISE_HOME': str(client_dir / 'home'),
        'SUNRISE_LAUNCHER_HOME': str(client_dir / 'launcher'),
        'XDG_DATA_HOME': str(client_dir / 'xdg-data'),
        'XDG_CONFIG_HOME': str(client_dir / 'xdg-config'),
        'SUNRISE_LAUNCHER_NO_SELF_UPDATE': '1',
        'SUNRISE_NO_AUDIO': '1',
    })
    log = log_path.open('w')
    proc = subprocess.Popen(
        [
            str(binary),
            '--resources', str(lab.RESOURCES),
            '--offscreen',
            '--game-dir', str(client_dir / 'game'),
            '--home', str(client_dir / 'home'),
            '--server', f'127.0.0.1:{port}',
            '--name', name,
        ],
        cwd=client_dir,
        env=env,
        stdout=log,
        stderr=subprocess.STDOUT,
        text=True,
    )
    return proc, log


def parse_scaled_int(messages):
    for msg in messages:
        m = re.search(r'is:?\s+(-?\d+)', msg)
        if m:
            return int(m.group(1))
    return None


def parse_uuid_array(messages):
    for msg in messages:
        m = re.search(r'(\[I;[^\]]+\])', msg)
        if m:
            return m.group(1)
    return None


def run_sunrise(binary, out):
    directory = out / 'sunrise'
    port = free_port()
    setup_dir(directory, port, compression='-1')
    server = Server([str(binary), '--resources', str(lab.RESOURCES), '--dedicated', '--nogui'], directory, 'sunrise')
    reply, advance = make_console(server, 'sunrise')
    procs, logs, records = [], [], {}

    try:
        server.wait_for(r'Done \(')
        for name in (VICTIM, THROWER):
            p, lg = launch_client(binary, port, name, directory / f'client-{name}', out / f'sunrise-{name}.log')
            procs.append(p)
            logs.append(lg)
            server.wait_for(rf'{name} joined the game', timeout=60)

        reply('gamerule minecraft:spawn_mobs false')
        reply('gamerule minecraft:fall_damage false')
        reply('team add nocollide')
        reply('team modify nocollide collisionRule never')
        reply(f'team join nocollide {VICTIM}')
        reply('fill 4 63 4 14 63 12 stone')
        reply('fill 4 64 4 14 70 12 air')
        reply(f'gamemode survival {VICTIM}')
        reply(f'gamemode survival {THROWER}')
        reply(f'tp {VICTIM} 8.5 64.0 8.5 0 0')
        reply(f'tp {THROWER} 12.5 64.0 8.5 0 0')
        # Wait past ServerPlayer's 60-tick spawnInvulnerableTime.
        time.sleep(3.5)

        thrower_uuid = parse_uuid_array(reply(f'data get entity {THROWER} UUID'))
        assert thrower_uuid, 'failed to read Thrower UUID'

        def fire_and_measure(tag, summon_cmd):
            reply('kill @e[type=minecraft:snowball]')
            reply('kill @e[type=minecraft:egg]')
            reply(f'tp {VICTIM} 8.5 64.0 8.5 0 0')
            time.sleep(0.25)
            reply(summon_cmd)
            time.sleep(0.45)
            records[f'{tag}_hp'] = parse_scaled_int(reply(f'data get entity {VICTIM} Health 10'))
            records[f'{tag}_x'] = parse_scaled_int(reply(f'data get entity {VICTIM} Pos[0] 1000'))

        fire_and_measure('snowball_survival', 'summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')
        time.sleep(0.6)
        fire_and_measure('untagged_snowball', 'summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d],Item:{id:"minecraft:stone",count:1}}')
        fire_and_measure('egg_survival', 'summon minecraft:egg 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')

        reply('gamerule minecraft:pvp false')
        fire_and_measure('pvp_off', f'summon minecraft:snowball 7.8 65.0 8.5 {{Owner:{thrower_uuid},Motion:[1.0d,0.0d,0.0d]}}')

        reply('gamerule minecraft:pvp true')
        fire_and_measure('pvp_on', f'summon minecraft:snowball 7.8 65.0 8.5 {{Owner:{thrower_uuid},Motion:[1.0d,0.0d,0.0d]}}')
        time.sleep(0.6)

        reply(f'gamemode creative {VICTIM}')
        fire_and_measure('snowball_creative', 'summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')

        reply('tick freeze')
        reply('kill @e[type=minecraft:blaze]')
        reply('summon minecraft:blaze 10.5 64.0 8.5 {NoAI:1b,NoGravity:1b}')
        reply('summon minecraft:snowball 9.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')
        advance(2)
        records['snowball_blaze_hp'] = parse_scaled_int(
            reply('data get entity @e[type=minecraft:blaze,limit=1] Health 10')
        )
        reply('kill @e[type=minecraft:blaze]')
    finally:
        for p in procs:
            if p.poll() is None:
                p.kill()
        for lg in logs:
            lg.close()
        server.stop()

    return records


def run_vanilla_oracle(jars, libraries, binary, out):
    directory = out / 'vanilla'
    port = free_port()
    setup_dir(directory, port, compression='256')
    dependencies = os.pathsep.join(map(str, [jars['server'], *libraries]))
    server = Server(
        ['java', '-Xmx2g', '-Duser.timezone=UTC', '-cp', dependencies, 'net.minecraft.server.Main', 'nogui'],
        directory,
        'vanilla',
    )
    reply, advance = make_console(server, 'vanilla')
    result = {}
    proc = lg = None
    try:
        server.wait_for(r'Done \(')
        # Verify 26.4 Login + Configuration handshake with default compression=256.
        proc, lg = launch_client(binary, port, VICTIM, directory / 'client', out / 'vanilla-client.log')
        server.wait_for(rf'{VICTIM} joined the game', timeout=30)
        result['login_compression_256_joined'] = True
        if proc.poll() is None:
            proc.kill()

        reply('tick freeze')
        reply('tick rate 200')
        reply('forceload add 0 0 15 15')
        deadline = time.monotonic() + 60
        while not any('Test passed' in m for m in reply('execute if loaded 8 64 8')):
            assert time.monotonic() < deadline
        reply('gamerule minecraft:spawn_mobs false')
        reply('summon minecraft:blaze 10.5 64.0 8.5 {NoAI:1b,NoGravity:1b}')
        reply('summon minecraft:snowball 9.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')
        advance(2)
        result['snowball_blaze_hp'] = parse_scaled_int(reply('data get entity @e[type=minecraft:blaze,limit=1] Health 10'))
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
        if lg is not None:
            lg.close()
        server.stop()
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--binary', type=Path, default=None)
    parser.add_argument('--work-dir', type=Path, default=lab.LOCAL / 'snowball-knockback-parity')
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

    sunrise = run_sunrise(binary, build)
    vanilla = run_vanilla_oracle(jars, libraries, binary, build)

    failures = []
    if sunrise.get('snowball_survival_hp') != 200 or (sunrise.get('snowball_survival_x') or 0) <= 8600:
        failures.append(f'snowball_survival want hp=200 & x>8600 got {sunrise}')
    if sunrise.get('untagged_snowball_x') != 8500:
        failures.append(f'untagged_snowball should stay at x=8500 got {sunrise.get("untagged_snowball_x")}')
    if sunrise.get('egg_survival_x') != 8500:
        failures.append(f'egg_survival should stay at x=8500 got {sunrise.get("egg_survival_x")}')
    if sunrise.get('pvp_off_x') != 8500:
        failures.append(f'pvp_off should stay at x=8500 got {sunrise.get("pvp_off_x")}')
    if sunrise.get('pvp_on_hp') != 200 or (sunrise.get('pvp_on_x') or 0) <= 8600:
        failures.append(f'pvp_on want hp=200 & x>8600 got {sunrise}')
    if sunrise.get('snowball_creative_x') != 8500:
        failures.append(f'snowball_creative should stay at x=8500 got {sunrise.get("snowball_creative_x")}')
    if not vanilla.get('login_compression_256_joined'):
        failures.append('Vanilla 26.4 RC1 login with compression=256 did not complete')
    if sunrise.get('snowball_blaze_hp') != vanilla.get('snowball_blaze_hp') or vanilla.get('snowball_blaze_hp') != 170:
        failures.append(f'snowball_blaze_hp mismatch: vanilla={vanilla.get("snowball_blaze_hp")} sunrise={sunrise.get("snowball_blaze_hp")}')

    report = {
        'minecraft': lock['minecraft']['version'],
        'passed': not failures,
        'failures': failures,
        'sunrise': sunrise,
        'vanilla': vanilla,
    }
    (build / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    if failures:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
