#!/usr/bin/env python3
"""A piglin saved while it admires gold goes on after the world is loaded again: an adult barters it, a baby keeps it.

On vanilla's dedicated server and on Sunrise's, two piglins in glass cells each pick up a gold ingot, the world is saved
and the server stopped while they admire it. After the restart they must finish. The time left when the server stops is
not the same twice, so only the outcome is compared. Piglins without AI keep their memories, with the exact time left.
"""
import argparse
import os
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import entity_save_reload as harness, lab

ADMIRING = '"minecraft:admiring_item":{value:1b,ttl:40L}'
DISABLED = '"minecraft:admiring_disabled":{value:1b,ttl:300L}'
INGOT = 'equipment:{offhand:{id:"minecraft:gold_ingot",count:1}},'
STILL = [('held', INGOT, ADMIRING), ('forever', INGOT, '"minecraft:admiring_item":{value:1b}'), ('seen', '', ADMIRING),
         ('refuses', '', DISABLED), ('both', INGOT, ADMIRING + ',' + DISABLED)]
AWAKE = [('adult', 2, ''), ('baby', 8, 'IsBaby:1b,')]
KEEP = 'PersistenceRequired:1b,IsImmuneToZombification:1b'


def look(console, phase, out):
    for tag, *_ in STILL:
        out[phase, tag] = console.run(f'data get entity @e[tag={tag},limit=1] Brain')
    for tag, *_ in AWAKE:
        out[phase, tag] = console.run(f'execute if data entity @e[tag={tag},limit=1] Brain.memories."minecraft:admiring_item"')


def play(who, command, directory):
    harness.write_server_dir(directory)
    out = {}
    server = harness.start(command, directory, f'{who}-1', 600)
    try:
        console = harness.Console(server)
        console.run('forceload add 0 0 15 15')
        console.wait_loaded('execute if loaded 8 -60 8')
        for i, (tag, hand, memories) in enumerate(STILL):
            console.run(f'summon piglin {2 + 2 * i}.5 -60 10.5 {{Tags:[{tag}],NoAI:1b,{KEEP},{hand}Brain:{{memories:{{{memories}}}}}}}')
        for tag, x, age in AWAKE:
            console.run(f'fill {x - 1} -61 1 {x + 1} -57 3 glass')
            console.run(f'fill {x} -60 2 {x} -58 2 air')
            console.run(f'summon piglin {x}.5 -60 2.5 {{Tags:[{tag}],{age}{KEEP}}}')
            console.run(f'summon item {x}.5 -60 2.5 {{Item:{{id:"minecraft:gold_ingot",count:1}}}}')
        for tag, *_ in AWAKE:
            console.wait_loaded(f'execute if data entity @e[tag={tag},limit=1] equipment.offhand', 60)
        look(console, 'saved', out)
        console.run('save-all flush')
    finally:
        server.stop()
    server = harness.start(command, directory, f'{who}-2', 600)
    try:
        console = harness.Console(server)
        console.wait_loaded('execute if entity @e[tag=adult]')
        look(console, 'loaded', out)
        for tag, *_ in AWAKE:
            try:
                console.wait_loaded(f'execute unless data entity @e[tag={tag},limit=1] equipment.offhand', 30)
                out['finished', tag] = ['yes']
            except AssertionError:
                out['finished', tag] = ['no']
        out['finished', 'baby hand'] = console.run('data get entity @e[tag=baby,limit=1] equipment')
        out['finished', 'something thrown'] = console.run('execute if entity @e[type=item,limit=1]')
    finally:
        server.stop()
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', help='a built sunrise-client (default: cargo build --profile fast)')
    args = parser.parse_args()
    build = lab.LOCAL / 'save-reload' / 'piglin-admiring'
    shutil.rmtree(build, ignore_errors=True)
    binary = harness.sunrise_binary(args)
    vanilla = play('vanilla', ['java', '-Xmx2g', '-jar', str(lab.GAME / 'jars' / 'server.jar'), '--nogui'], build / 'vanilla')
    sunrise = play('sunrise', [binary, '--resources', lab.RESOURCES, '--dedicated', '--nogui'], build / 'sunrise')
    wrong = [key for key in vanilla if vanilla[key] != sunrise[key]]
    for key in wrong:
        print(*key, f'\n    vanilla: {vanilla[key]}\n    sunrise: {sunrise[key]}')
    print(f'total: {len(vanilla) - len(wrong)}/{len(vanilla)} match')
    return bool(wrong)


if __name__ == '__main__':
    raise SystemExit(main())
