#!/usr/bin/env python3
"""Live Vanilla 26.4 RC1 client-codec -> Sunrise server interoperability test.

Starts a live Sunrise dedicated server with default `network-compression-threshold=256`,
compiles and runs `VanillaClientToSunriseServerProbe` against Vanilla 26.4 RC1's official
`HandshakeProtocols`, `LoginProtocols`, `ConfigurationProtocols`, and `GameProtocols`
decoders, and verifies zero decode errors or trailing bytes across all four phases.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, test_rust_parity as base
from tools.test_dedicated_server_parity import Server, free_port
from tools.test_server_world_gen_parity import escape


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--binary', type=Path, default=None)
    parser.add_argument('--work-dir', type=Path, default=lab.LOCAL / 'vanilla-client-to-sunrise-server')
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

    cp = os.pathsep.join(map(str, [jars['server'], *libraries]))
    classes = build / 'classes'
    classes.mkdir(exist_ok=True)
    source = lab.ROOT / 'mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaClientToSunriseServerProbe.java'
    subprocess.check_call([
        'javac', '--release', str(lock['minecraft']['java_major']), '-proc:none',
        '-cp', cp, '-d', str(classes), str(source),
    ])

    srv_dir = build / 'sunrise-server'
    if srv_dir.exists():
        shutil.rmtree(srv_dir)
    srv_dir.mkdir(parents=True)
    port = free_port()
    props = {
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
        'network-compression-threshold': '256',
    }
    (srv_dir / 'server.properties').write_text(
        ''.join(f'{k}={escape(v)}\n' for k, v in props.items()),
        encoding='iso-8859-1',
    )
    (srv_dir / 'eula.txt').write_text('eula=true\n')

    server = Server(
        [str(binary), '--resources', str(lab.RESOURCES), '--dedicated', '--nogui'],
        srv_dir,
        'sunrise-server',
    )
    try:
        server.wait_for(r'Done \(')
        proc = subprocess.run(
            [
                'java', '-Xmx1g', '-cp', str(classes) + os.pathsep + cp,
                'dev.sunriselab.parity.VanillaClientToSunriseServerProbe',
                '127.0.0.1', str(port), 'VanillaProbe',
            ],
            text=True,
            capture_output=True,
            timeout=60,
        )
        if proc.returncode != 0:
            raise RuntimeError(f'Probe failed ({proc.returncode}):\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}')
        out = proc.stdout
        server.wait_for(r'VanillaProbe joined the game', timeout=15)
        last_line = next(line for line in reversed(out.splitlines()) if '{"passed":' in line)
        result = json.loads(last_line[last_line.index('{'):])
        assert result.get('passed') is True, result
        assert result.get('staged_compression') == 256, result
        assert result.get('login_options') == 2, result
        (build / 'report.json').write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps(result, indent=2))
    finally:
        server.stop()


if __name__ == '__main__':
    main()
