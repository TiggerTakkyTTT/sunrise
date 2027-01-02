#!/usr/bin/env python3
"""A camel's brain keeps its cooldowns and its panic when the world is saved and loaded again.

Camels and camel husks are summoned with and without these memories, the world is saved and reloaded
(tools/entity_save_reload.py), and each `Brain` is read with `/data get` on vanilla's server and Sunrise's.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import entity_save_reload as harness

KINDS = ('camel', 'camel_husk')
MEMORIES = {'temptation_cooldown_ticks': '33', 'gaze_cooldown_ticks': '170', 'is_panicking': '1b'}
SAVED = 'Brain:{memories:{%s}}' % ','.join(f'"minecraft:{name}":{{value:{value}}}' for name, value in MEMORIES.items())
CASES = [('all', SAVED), ('empty', 'Brain:{memories:{}}'), ('none', '')]
KEEP = 'NoAI:1b,NoGravity:1b,Silent:1b,PersistenceRequired:1b'

SETUP = [f'summon minecraft:{kind} {3 + 4 * i}.5 -60 {4 + 6 * k}.5 {{Tags:["{kind}_{tag}"],{KEEP}{"," + data if data else ""}}}'
         for k, kind in enumerate(KINDS) for i, (tag, data) in enumerate(CASES)]
PROBES = [(f'{kind} {tag} {name}', f'data get entity @e[tag={kind}_{tag},limit=1] Brain.memories."minecraft:{name}"')
          for kind in KINDS for tag, _ in CASES[:1] for name in MEMORIES]
PROBES += [(f'{kind} {tag}', f'data get entity @e[tag={kind}_{tag},limit=1] Brain') for kind in KINDS for tag, _ in CASES[1:]]


def main():
    return harness.main('camel-brain', SETUP, PROBES, __doc__)


if __name__ == '__main__':
    raise SystemExit(main())
