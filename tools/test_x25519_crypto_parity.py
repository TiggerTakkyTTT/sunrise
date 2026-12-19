#!/usr/bin/env python3
"""Bit-for-bit X25519 key exchange, HKDF-SHA256, HMAC-SHA256, IV, and AES-128-CFB8 parity vs Vanilla 26.4 RC1."""
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, test_rust_parity as base


def main():
    build = lab.LOCAL / 'x25519-crypto-parity'
    build.mkdir(parents=True, exist_ok=True)
    lock, jars, libraries = base.verify_artifacts()
    cp = os.pathsep.join(map(str, [jars['server'], *libraries]))
    classes = build / 'classes'
    classes.mkdir(exist_ok=True)
    source = lab.ROOT / 'mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaX25519CryptoOracle.java'

    subprocess.check_call([
        'javac', '--release', str(lock['minecraft']['java_major']), '-proc:none',
        '-cp', cp, '-d', str(classes), str(source),
    ])
    out = subprocess.check_output(
        ['java', '-cp', str(classes) + os.pathsep + cp, 'dev.sunriselab.parity.VanillaX25519CryptoOracle'],
        text=True,
    )
    line = next(l for l in reversed(out.splitlines()) if '{"protocol_version":' in l)
    vector = json.loads(line[line.index('{'):])
    vec_path = build / 'vector.json'
    vec_path.write_text(json.dumps(vector, indent=2) + '\n')

    subprocess.check_call(
        ['cargo', 'run', '-p', 'sunrise-protocol', '--example', 'x25519_probe', '--', str(vec_path)],
        cwd=lab.ROOT,
    )
    (build / 'report.json').write_text(json.dumps({'passed': True, 'auth_digest': vector['auth_digest']}, indent=2) + '\n')


if __name__ == '__main__':
    main()
