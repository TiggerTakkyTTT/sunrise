#!/usr/bin/env python3
"""Growing AreaEffectCloud vs entity water-splash differential witness (26.4, #8259 / MC-270414).

Compares official vanilla 26.4 dedicated server against Sunrise dedicated server
with a live protocol observer client and server-side sculk sensors:
- Control scene: an ordinary entity (`minecraft:pig`) drops into water -> emits
  `GameEvent.SPLASH` (triggers adjacent `sculk_sensor` to `power=3`) and sends
  clientbound `minecraft:entity.generic.splash` / `minecraft:entity.generic.splash.high_speed`
  sound packet to the nearby observer.
- Growing cloud scene (MC-270414): a growing `minecraft:area_effect_cloud`
  (`RadiusPerTick: 0.5f`) starts beside water and expands into the water pool, plus
  a second growing cloud starts inside water -> emits ZERO `GameEvent.SPLASH`
  (sculk sensor stays `power=0`), ZERO splash sound packets, ZERO splash/bubble
  `level_particles` packets, and ZERO splash `level_event` packets.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
import zlib

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, net_capture, test_rust_parity as base
from tools.test_dedicated_server_parity import Server, free_port, game_time
from tools.test_server_world_gen_parity import escape

MESSAGE = re.compile(r'\[Server thread/INFO\]: (?:System chat: )?(.*)$')
PROTOCOL_VERSION = 778


def encode_varint(val):
    if val < 0:
        val &= 0xFFFFFFFF
    out = bytearray()
    while True:
        b = val & 0x7F
        val >>= 7
        if val:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def encode_string(text):
    raw = text.encode('utf-8')
    return encode_varint(len(raw)) + raw


def read_varint(data, pos):
    value = shift = 0
    while True:
        b = data[pos]
        pos += 1
        value |= (b & 0x7F) << shift
        shift += 7
        if not (b & 0x80):
            if value & 0x80000000:
                value -= 1 << 32
            return value, pos


def read_string(data, pos):
    length, pos = read_varint(data, pos)
    return data[pos:pos + length].decode('utf-8', errors='replace'), pos + length


def load_registry_names():
    reg_path = lab.RESOURCES / 'registries.json'
    registries = json.loads(reg_path.read_text(encoding='utf-8'))
    sounds = {
        entry['protocol_id']: name
        for name, entry in registries['minecraft:sound_event']['entries'].items()
    }
    particles = {
        entry['protocol_id']: name
        for name, entry in registries['minecraft:particle_type']['entries'].items()
    }
    return sounds, particles


class ObserverClient:
    """Minimal offline-mode 26.4 protocol client recording sounds, particles, and level events."""

    def __init__(self, host, port, username, sound_names, particle_names):
        self.host = host
        self.port = port
        self.username = username
        self.sound_names = sound_names
        self.particle_names = particle_names
        self.names = net_capture.load_names()
        self.sock = None
        self.threshold = -1
        self.state = 'handshake'
        self.in_play = threading.Event()
        self.stop_flag = threading.Event()
        self.lock = threading.Lock()
        self.events = []
        self.packet_count = 0
        self.error = None
        self.thread = threading.Thread(target=self._run, daemon=True)

    def start(self, timeout=60):
        self.thread.start()
        if not self.in_play.wait(timeout):
            raise RuntimeError(f'Observer failed to enter play state: {self.error}')

    def clear_events(self):
        with self.lock:
            self.events.clear()

    def snapshot_events(self):
        with self.lock:
            return list(self.events)

    def close(self):
        self.stop_flag.set()
        if self.sock:
            try:
                self.sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                self.sock.close()
            except OSError:
                pass
        self.thread.join(timeout=5)

    def _send_packet(self, packet_id, payload=b''):
        body = encode_varint(packet_id) + payload
        if self.threshold >= 0:
            if len(body) >= self.threshold:
                compressed = zlib.compress(body)
                frame = encode_varint(len(body)) + compressed
            else:
                frame = encode_varint(0) + body
        else:
            frame = body
        self.sock.sendall(encode_varint(len(frame)) + frame)

    def _recv_exact(self, n):
        buf = bytearray()
        while len(buf) < n:
            chunk = self.sock.recv(n - len(buf))
            if not chunk:
                raise EOFError('connection closed')
            buf.extend(chunk)
        return bytes(buf)

    def _recv_varint(self):
        value = shift = 0
        while True:
            b = self._recv_exact(1)[0]
            value |= (b & 0x7F) << shift
            shift += 7
            if not (b & 0x80):
                if value & 0x80000000:
                    value -= 1 << 32
                return value

    def _recv_packet(self):
        length = self._recv_varint()
        frame = self._recv_exact(length)
        if self.threshold >= 0:
            uncompressed_len, pos = read_varint(frame, 0)
            body = zlib.decompress(frame[pos:]) if uncompressed_len > 0 else frame[pos:]
        else:
            body = frame
        pid, pos = read_varint(body, 0)
        return pid, body[pos:]

    def _decode_sound(self, payload):
        id_plus_1, pos = read_varint(payload, 0)
        if id_plus_1 == 0:
            sound_name, pos = read_string(payload, pos)
            has_fixed = payload[pos] != 0
            pos += 1
            if has_fixed:
                pos += 4
        else:
            sound_name = self.sound_names.get(id_plus_1 - 1, f'id:{id_plus_1 - 1}')
        source, pos = read_varint(payload, pos)
        x, y, z = struct.unpack_from('>iii', payload, pos)
        return {
            'kind': 'sound',
            'sound': sound_name,
            'source': source,
            'pos': [round(x / 8.0, 2), round(y / 8.0, 2), round(z / 8.0, 2)],
        }

    def _decode_sound_entity(self, payload):
        id_plus_1, pos = read_varint(payload, 0)
        if id_plus_1 == 0:
            sound_name, pos = read_string(payload, pos)
            has_fixed = payload[pos] != 0
            pos += 1
            if has_fixed:
                pos += 4
        else:
            sound_name = self.sound_names.get(id_plus_1 - 1, f'id:{id_plus_1 - 1}')
        source, pos = read_varint(payload, pos)
        return {'kind': 'sound_entity', 'sound': sound_name, 'source': source}

    def _decode_level_event(self, payload):
        event_id = struct.unpack_from('>i', payload, 0)[0]
        return {'kind': 'level_event', 'event_id': event_id}

    def _decode_level_particles(self, payload):
        # override_limiter(bool), always_show(bool), x(f64), y(f64), z(f64),
        # x_dist(f32), y_dist(f32), z_dist(f32), max_speed(f32), count(i32), particle_id(varint)
        pos = 2 + 24 + 16 + 4
        particle_id, _ = read_varint(payload, pos)
        particle_name = self.particle_names.get(particle_id, f'id:{particle_id}')
        return {'kind': 'level_particles', 'particle': particle_name}

    def _run(self):
        try:
            self.sock = socket.create_connection((self.host, self.port), timeout=30)
            self.sock.settimeout(5.0)
            # Handshake -> LOGIN (2)
            self._send_packet(
                0,
                encode_varint(PROTOCOL_VERSION)
                + encode_string(self.host)
                + struct.pack('>H', self.port)
                + encode_varint(2),
            )
            self.state = 'login'
            # Login hello: username + offline UUID
            uuid_bytes = lab.offline_uuid(self.username).bytes
            self._send_packet(0, encode_string(self.username) + uuid_bytes)

            login_cb = self.names[('login', 'clientbound')]
            login_sb = self.names[('login', 'serverbound')]
            cfg_cb = self.names[('configuration', 'clientbound')]
            cfg_sb = self.names[('configuration', 'serverbound')]
            play_cb = self.names[('play', 'clientbound')]
            play_sb = self.names[('play', 'serverbound')]

            while not self.stop_flag.is_set():
                try:
                    pid, payload = self._recv_packet()
                except socket.timeout:
                    continue
                if self.state == 'login':
                    name = login_cb[pid] if pid < len(login_cb) else f'unknown_{pid}'
                    if name == 'setup_compression':
                        self.threshold, _ = read_varint(payload, 0)
                    elif name == 'apply_options':
                        self._send_packet(login_sb.index('options_applied'))
                    elif name == 'login_finished':
                        self._send_packet(login_sb.index('login_acknowledged'))
                        self.state = 'configuration'
                    elif name == 'login_disconnect':
                        raise RuntimeError(f'login_disconnect: {payload!r}')
                elif self.state == 'configuration':
                    name = cfg_cb[pid] if pid < len(cfg_cb) else f'unknown_{pid}'
                    if name == 'select_known_packs':
                        self._send_packet(cfg_sb.index('select_known_packs'), encode_varint(0))
                    elif name == 'keep_alive':
                        self._send_packet(cfg_sb.index('keep_alive'), payload)
                    elif name == 'ping':
                        self._send_packet(cfg_sb.index('pong'), payload)
                    elif name == 'finish_configuration':
                        self._send_packet(cfg_sb.index('finish_configuration'))
                        self.state = 'play'
                        self.in_play.set()
                    elif name == 'disconnect':
                        raise RuntimeError(f'config disconnect: {payload!r}')
                elif self.state == 'play':
                    self.packet_count += 1
                    name = play_cb[pid] if pid < len(play_cb) else f'unknown_{pid}'
                    if name == 'keep_alive':
                        self._send_packet(play_sb.index('keep_alive'), payload)
                    elif name == 'player_position':
                        tp_id, pos = read_varint(payload, 0)
                        # PlayerPosition: tp_id(varint), pos(3*f64), delta(3*f64), yaw(f32), pitch(f32), relatives(i32)
                        # AcceptTeleportation (26.4): id(varint), x(f64), y(f64), z(f64), yaw(f32), pitch(f32)
                        pos_bytes = payload[pos:pos + 24]
                        rot_bytes = payload[pos + 48:pos + 56]
                        self._send_packet(
                            play_sb.index('accept_teleportation'),
                            encode_varint(tp_id) + pos_bytes + rot_bytes,
                        )
                    elif name == 'sound':
                        ev = self._decode_sound(payload)
                        with self.lock:
                            self.events.append(ev)
                    elif name == 'sound_entity':
                        ev = self._decode_sound_entity(payload)
                        with self.lock:
                            self.events.append(ev)
                    elif name == 'level_event':
                        ev = self._decode_level_event(payload)
                        with self.lock:
                            self.events.append(ev)
                    elif name == 'level_particles':
                        ev = self._decode_level_particles(payload)
                        with self.lock:
                            self.events.append(ev)
        except Exception as exc:
            if not self.stop_flag.is_set():
                self.error = exc


def run_side(command, out, label, sound_names, particle_names):
    directory = out / label
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    port = free_port()
    props = {
        'server-ip': '127.0.0.1',
        'server-port': str(port),
        'online-mode': 'false',
        'white-list': 'false',
        'level-type': 'minecraft:flat',
        'generate-structures': 'false',
        'level-seed': '42',
        'view-distance': '4',
        'simulation-distance': '4',
        'spawn-protection': '0',
        'pause-when-empty-seconds': '-1',
        'max-tick-time': '-1',
        'network-compression-threshold': '-1',
        'allow-flight': 'true',
    }
    (directory / 'server.properties').write_text(
        ''.join(f'{k}={escape(v)}\n' for k, v in props.items()),
        encoding='iso-8859-1',
    )
    (directory / 'eula.txt').write_text('eula=true\n')
    server = Server(command, directory, label)
    serial = 0

    def reply(text, timeout=180):
        nonlocal serial
        serial += 1
        marker = f'aec_splash_end_{serial}'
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
        deadline = time.monotonic() + 180
        while game_time(server) < start + ticks:
            assert time.monotonic() < deadline, f'{label}: tick step stalled'
        assert game_time(server) == start + ticks

    observer = None
    try:
        server.wait_for(r'Done \(')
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
            'gamerule minecraft:mob_griefing false',
            'fill 0 198 0 31 199 31 stone',
            'fill 0 200 0 31 208 31 air',
        ):
            reply(text)

        # Build two identical 3x3 water basins:
        # Basin A (Control Pig): water at x=4..6, y=200, z=4..6; walls at y=200 around it; sculk_sensor at (5,200,8)
        reply('fill 3 200 3 7 200 7 stone')
        reply('fill 4 200 4 6 200 6 water[level=0]')
        reply('setblock 5 200 8 sculk_sensor')

        # Basin B (Growing AreaEffectCloud): water at x=16..18, y=200, z=4..6; walls at y=200; sculk_sensor at (17,200,8)
        reply('fill 15 200 3 19 200 7 stone')
        reply('fill 16 200 4 18 200 6 water[level=0]')
        reply('setblock 17 200 8 sculk_sensor')

        # Connect observer client and place it between both basins in spectator mode (no footsteps/splashes)
        observer = ObserverClient('127.0.0.1', port, 'Observer', sound_names, particle_names)
        observer.start(timeout=60)
        reply('gamemode spectator Observer')
        reply('tp Observer 11.5 202.0 5.5')
        advance(5)
        time.sleep(0.2)

        # --- Scene 1: Growing AreaEffectCloud expanding into water (MC-270414 / #8259) ---
        observer.clear_events()
        # Cloud 1 starts outside Basin B at x=14.5 and grows into x=16..18 over 10 ticks
        reply(
            'summon minecraft:area_effect_cloud 14.5 200.5 5.5 '
            '{Radius:0.5f,RadiusPerTick:0.5f,WaitTime:0,Duration:20}'
        )
        # Cloud 2 starts directly overlapping water in Basin B and grows
        reply(
            'summon minecraft:area_effect_cloud 17.0 200.5 5.5 '
            '{Radius:0.5f,RadiusPerTick:0.25f,WaitTime:0,Duration:20}'
        )
        advance(12)
        time.sleep(0.2)
        cloud_events = observer.snapshot_events()
        cloud_sensor_active = reply('execute if block 17 200 8 sculk_sensor[sculk_sensor_phase=active]')
        cloud_sensor_power0 = reply('execute if block 17 200 8 sculk_sensor[power=0]')

        # --- Scene 2: Control — ordinary Pig dropping into Basin A water ---
        observer.clear_events()
        reply(
            'summon minecraft:pig 5.5 203.0 5.5 '
            '{Silent:0b,PersistenceRequired:1b,Tags:["splash_pig"]}'
        )
        advance(16)
        time.sleep(0.2)
        pig_events = observer.snapshot_events()
        pig_sensor_active = reply('execute if block 5 200 8 sculk_sensor[sculk_sensor_phase=active]')
        pig_sensor_power0 = reply('execute if block 5 200 8 sculk_sensor[power=0]')

        def summarize(events):
            splash_sounds = [
                e['sound'] for e in events
                if e['kind'] in ('sound', 'sound_entity') and 'splash' in e['sound']
            ]
            splash_particles = [
                e['particle'] for e in events
                if e['kind'] == 'level_particles'
                and ('splash' in e['particle'] or 'bubble' in e['particle'])
            ]
            level_events = [e['event_id'] for e in events if e['kind'] == 'level_event']
            return {
                'splash_sounds': splash_sounds,
                'splash_particles': splash_particles,
                'level_events': level_events,
                'all_events': events,
            }

        return {
            'observer_packets': observer.packet_count,
            'observer_error': str(observer.error) if observer.error else None,
            'cloud': {
                **summarize(cloud_events),
                'sensor_active': any('Test passed' in m for m in cloud_sensor_active),
                'sensor_power0': any('Test passed' in m for m in cloud_sensor_power0),
            },
            'pig': {
                **summarize(pig_events),
                'sensor_active': any('Test passed' in m for m in pig_sensor_active),
                'sensor_power_nonzero': not any('Test passed' in m for m in pig_sensor_power0),
            },
        }
    finally:
        if observer:
            observer.close()
        server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, help='prebuilt Sunrise server')
    parser.add_argument('--out', type=Path, default=lab.LOCAL / 'aec-water-splash-parity')
    args = parser.parse_args()
    lock, jars, libraries = base.verify_artifacts()
    sound_names, particle_names = load_registry_names()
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
    java_res = run_side(java_cmd, out, 'java', sound_names, particle_names)
    sunrise_res = run_side(sunrise_cmd, out, 'sunrise', sound_names, particle_names)
    (out / 'java.json').write_text(json.dumps(java_res, indent=2))
    (out / 'sunrise.json').write_text(json.dumps(sunrise_res, indent=2))

    # Compare the observable splash witness fields between Vanilla 26.4 and Sunrise.
    diffs = []
    for scene in ('cloud', 'pig'):
        for key in ('splash_sounds', 'splash_particles', 'level_events', 'sensor_active'):
            jv = java_res[scene][key]
            sv = sunrise_res[scene][key]
            if jv != sv:
                diffs.append((scene, key, jv, sv))
    for scene, key in (('cloud', 'sensor_power0'), ('pig', 'sensor_power_nonzero')):
        jv = java_res[scene][key]
        sv = sunrise_res[scene][key]
        if jv != sv:
            diffs.append((scene, key, jv, sv))

    # Sanity assertions on the control vs target invariant:
    assert java_res['observer_error'] is None, f'Vanilla observer error: {java_res["observer_error"]}'
    assert sunrise_res['observer_error'] is None, f'Sunrise observer error: {sunrise_res["observer_error"]}'
    assert not java_res['cloud']['splash_sounds'], f'Vanilla cloud unexpectedly splashed: {java_res["cloud"]}'
    assert not java_res['cloud']['sensor_active'], f'Vanilla cloud unexpectedly triggered sculk: {java_res["cloud"]}'
    assert java_res['pig']['splash_sounds'], f'Vanilla pig control did not emit splash sound: {java_res["pig"]}'
    assert java_res['pig']['sensor_active'], f'Vanilla pig control did not trigger sculk: {java_res["pig"]}'

    if diffs:
        for scene, key, jv, sv in diffs:
            print(f'DIFF ({scene}.{key}):')
            print(f'  java:    {jv}')
            print(f'  sunrise: {sv}')
        raise SystemExit(f'area_effect_cloud_splash parity failed with {len(diffs)} diff(s)')

    print('area_effect_cloud_splash parity OK:')
    print(f'  cloud:   sounds={java_res["cloud"]["splash_sounds"]}, particles={java_res["cloud"]["splash_particles"]}, level_events={java_res["cloud"]["level_events"]}, sensor_active={java_res["cloud"]["sensor_active"]}, power0={java_res["cloud"]["sensor_power0"]}')
    print(f'  pig:     sounds={java_res["pig"]["splash_sounds"]}, particles={java_res["pig"]["splash_particles"]}, level_events={java_res["pig"]["level_events"]}, sensor_active={java_res["pig"]["sensor_active"]}, power_nonzero={java_res["pig"]["sensor_power_nonzero"]}')


if __name__ == '__main__':
    main()
