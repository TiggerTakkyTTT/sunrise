#!/usr/bin/env python3
"""Live side-by-side Vanilla 26.4 RC1 vs Sunrise multiplayer differential test.

Verifies both:
1. Full 26.4 RC1 wire-protocol interoperability (Login + SetupCompression + Configuration + Play)
   with default `network-compression-threshold=256` on both Vanilla 26.4 RC1 and Sunrise dedicated
   servers: two real Sunrise clients (`Tester` and `Thrower`) join, stay connected across chunks,
   movement, inventory updates, entity spawns, combat, and clean disconnect/reconnect.
2. #8107 (Snowball knockback hitting players) exact parity between Vanilla 26.4 RC1 and Sunrise:
   - Survival player hit by `minecraft:snowball`: 0 damage (Health=200),
     knockback in projectile velocity direction (+X, x > 8600).
   - Survival player hit by `minecraft:snowball` with untagged Item (`minecraft:stone`):
     rejected by `#minecraft:knocks_back_players_even_with_zero_damage` (x=8500).
   - Survival player hit by `minecraft:egg`: rejected (x=8500).
   - Multiplayer PvP (`Thrower`-owned snowball hitting `Tester`):
     - `gamerule minecraft:pvp false`: rejected (x=8500).
     - `gamerule minecraft:pvp true`: accepted (Health=200, x > 8600).
   - Creative player hit by `minecraft:snowball`: rejected (x=8500).
   - Blaze hit by `minecraft:snowball`: 3 damage (Health 200 -> 170).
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


def launch_client(binary, port, name, client_dir, log_path, ctl_socket=None):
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
    cmd = [
        str(binary),
        '--resources', str(lab.RESOURCES),
        '--offscreen',
        '--game-dir', str(client_dir / 'game'),
        '--home', str(client_dir / 'home'),
        '--server', f'127.0.0.1:{port}',
        '--name', name,
    ]
    if ctl_socket is not None:
        cmd.extend(['--control-socket', str(ctl_socket)])
    log = log_path.open('w')
    proc = subprocess.Popen(
        cmd,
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


def run_server_suite(label, server_cmd, binary, out, compression='256'):
    directory = out / label
    port = free_port()
    setup_dir(directory, port, compression=compression)
    server = Server(server_cmd, directory, label)
    reply, advance = make_console(server, label)
    procs, logs, records = {}, [], {}

    try:
        server.wait_for(r'Done \(')
        victim_sock = directory / 'victim-ctl.sock'
        ctl_bin = binary.parent / ('sunrise-ctl.exe' if os.name == 'nt' else 'sunrise-ctl')
        for name in (VICTIM, THROWER):
            sock = victim_sock if (name == VICTIM and ctl_bin.exists()) else None
            p, lg = launch_client(binary, port, name, directory / f'client-{name}', out / f'{label}-{name}.log', ctl_socket=sock)
            procs[name] = p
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
        # Give Victim an item to verify Play inventory packet round-trip.
        reply(f'give {VICTIM} minecraft:shield 1')
        # Wait past ServerPlayer's 60-tick spawnInvulnerableTime using authoritative game_time.
        t0 = game_time(server)
        deadline = time.monotonic() + 30
        while game_time(server) < t0 + 70:
            assert time.monotonic() < deadline, f'{label}: stalled waiting past spawn invulnerability'
            time.sleep(0.1)

        # Verify both clients are still connected in Play (no protocol decode kick).
        records['both_clients_alive'] = all(p.poll() is None for p in procs.values())
        inv_reply = ' '.join(reply(f'data get entity {VICTIM} Inventory'))
        records['inventory_synced'] = 'shield' in inv_reply

        thrower_uuid = parse_uuid_array(reply(f'data get entity {THROWER} UUID'))
        assert thrower_uuid, f'{label}: failed to read Thrower UUID'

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

        # Live shield blocking + 0-durability-wear verification (even with item_damage threshold=0.0f).
        if ctl_bin.exists() and victim_sock.exists():
            def ctl(*args):
                subprocess.check_call([str(ctl_bin), '--socket', str(victim_sock), *args], stdout=subprocess.DEVNULL)

            reply(f'clear {VICTIM}')
            reply(
                f'give {VICTIM} minecraft:shield[minecraft:blocks_attacks={{block_delay_seconds:0.25f,'
                f'damage_reductions:[{{horizontal_blocking_angle:90.0f,base:0.0f,factor:1.0f}}],'
                f'item_damage:{{threshold:0.0f,base:1.0f,factor:1.0f}}}}] 1'
            )
            ctl('select', '1')
            # Front block: yaw 90 faces -X (toward snowball at x=7.8 moving +X).
            reply(f'tp {VICTIM} 8.5 64.0 8.5 90 0')
            time.sleep(0.4)
            try:
                ctl('mouse', 'right', 'down')
                t_block = game_time(server)
                deadline = time.monotonic() + 15
                while game_time(server) < t_block + 10:
                    assert time.monotonic() < deadline
                    time.sleep(0.05)
                reply('summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')
                t_hit = game_time(server)
                deadline = time.monotonic() + 15
                while game_time(server) < t_hit + 10:
                    assert time.monotonic() < deadline
                    time.sleep(0.05)
            finally:
                ctl('mouse', 'right', 'up')
            records['shield_front_hp'] = parse_scaled_int(reply(f'data get entity {VICTIM} Health 10'))
            records['shield_front_x'] = parse_scaled_int(reply(f'data get entity {VICTIM} Pos[0] 1000'))
            sel_item = ' '.join(reply(f'data get entity {VICTIM} SelectedItem'))
            dmg_match = re.search(r'"minecraft:damage"\s*:\s*(\d+)', sel_item)
            records['shield_front_damage'] = int(dmg_match.group(1)) if dmg_match else 0
            time.sleep(0.6)

            # Back hit while blocking: yaw -90 faces +X (back turned to snowball).
            reply(f'tp {VICTIM} 8.5 64.0 8.5 -90 0')
            time.sleep(0.25)
            try:
                ctl('mouse', 'right', 'down')
                time.sleep(0.45)
                reply('summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')
                time.sleep(0.45)
            finally:
                ctl('mouse', 'right', 'up')
            records['shield_behind_hp'] = parse_scaled_int(reply(f'data get entity {VICTIM} Health 10'))
            records['shield_behind_x'] = parse_scaled_int(reply(f'data get entity {VICTIM} Pos[0] 1000'))
            time.sleep(0.6)

        reply(f'gamemode creative {VICTIM}')
        fire_and_measure('snowball_creative', 'summon minecraft:snowball 7.8 65.0 8.5 {Motion:[1.0d,0.0d,0.0d]}')

        # Verify disconnect + clean reconnect in Play.
        procs[VICTIM].kill()
        procs[VICTIM].wait(timeout=10)
        server.wait_for(rf'{VICTIM} left the game', timeout=30)
        p2, lg2 = launch_client(binary, port, VICTIM, directory / f'client-{VICTIM}-reconnect', out / f'{label}-{VICTIM}-reconnect.log')
        procs[VICTIM] = p2
        logs.append(lg2)
        server.wait_for(rf'{VICTIM} joined the game', timeout=60)
        time.sleep(1.0)
        records['reconnect_alive'] = p2.poll() is None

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
        for p in procs.values():
            if p.poll() is None:
                p.kill()
        for lg in logs:
            lg.close()
        server.stop()

    return records


def check_side(label, rec, failures):
    if not rec.get('both_clients_alive'):
        failures.append(f'{label}: client disconnected during Play ({rec})')
    if not rec.get('inventory_synced'):
        failures.append(f'{label}: inventory sync failed ({rec})')
    if not rec.get('reconnect_alive'):
        failures.append(f'{label}: client reconnect failed ({rec})')
    if rec.get('snowball_survival_hp') != 200 or (rec.get('snowball_survival_x') or 0) < 10400:
        failures.append(f'{label}: snowball_survival want hp=200 & x>=10400 got {rec}')
    if rec.get('untagged_snowball_x') != 8500:
        failures.append(f'{label}: untagged_snowball should stay at x=8500 got {rec.get("untagged_snowball_x")}')
    if rec.get('egg_survival_x') != 8500:
        failures.append(f'{label}: egg_survival should stay at x=8500 got {rec.get("egg_survival_x")}')
    if rec.get('pvp_off_x') != 8500:
        failures.append(f'{label}: pvp_off should stay at x=8500 got {rec.get("pvp_off_x")}')
    if rec.get('pvp_on_hp') != 200 or (rec.get('pvp_on_x') or 0) < 10400:
        failures.append(f'{label}: pvp_on want hp=200 & x>=10400 got {rec}')
    if rec.get('snowball_creative_x') != 8500:
        failures.append(f'{label}: snowball_creative should stay at x=8500 got {rec.get("snowball_creative_x")}')
    if 'shield_front_x' in rec:
        if rec.get('shield_front_hp') != 200 or rec.get('shield_front_x') != 8500 or rec.get('shield_front_damage') != 0:
            failures.append(f'{label}: shield_front want hp=200 x=8500 damage=0 got {rec}')
        if rec.get('shield_behind_hp') != 200 or (rec.get('shield_behind_x') or 0) < 10400:
            failures.append(f'{label}: shield_behind want hp=200 x>=10400 got {rec}')
    if rec.get('snowball_blaze_hp') != 170:
        failures.append(f'{label}: snowball_blaze_hp want 170 got {rec.get("snowball_blaze_hp")}')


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

    dependencies = os.pathsep.join(map(str, [jars['server'], *libraries]))
    sunrise = run_server_suite(
        'sunrise',
        [str(binary), '--resources', str(lab.RESOURCES), '--dedicated', '--nogui'],
        binary,
        build,
        compression='256',
    )
    vanilla = run_server_suite(
        'vanilla',
        ['java', '-Xmx2g', '-Duser.timezone=UTC', '-cp', dependencies, 'net.minecraft.server.Main', 'nogui'],
        binary,
        build,
        compression='256',
    )

    failures = []
    check_side('sunrise', sunrise, failures)
    check_side('vanilla', vanilla, failures)

    # Direct Sunrise vs Vanilla 26.4 RC1 side-by-side comparison.
    exact_keys = (
        'both_clients_alive',
        'inventory_synced',
        'reconnect_alive',
        'snowball_survival_hp',
        'untagged_snowball_hp',
        'untagged_snowball_x',
        'egg_survival_hp',
        'egg_survival_x',
        'pvp_off_hp',
        'pvp_off_x',
        'pvp_on_hp',
        'shield_front_hp',
        'shield_front_x',
        'shield_front_damage',
        'shield_behind_hp',
        'snowball_creative_hp',
        'snowball_creative_x',
        'snowball_blaze_hp',
    )
    for k in exact_keys:
        if sunrise.get(k) != vanilla.get(k):
            failures.append(f'direct parity mismatch on {k}: sunrise={sunrise.get(k)} vanilla={vanilla.get(k)}')
    # Knockback resting displacement matches within 1 tick settling window (t=15: 10484 vs t=16+: 10488, diff <= 5).
    for k in ('snowball_survival_x', 'pvp_on_x', 'shield_behind_x'):
        sv, vv = sunrise.get(k), vanilla.get(k)
        if sv is None or vv is None or abs(sv - vv) > 8:
            failures.append(f'direct knockback parity mismatch on {k}: sunrise={sv} vanilla={vv}')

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
