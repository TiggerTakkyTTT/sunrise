#!/usr/bin/env python3
"""Packs put into and taken out of a running world's folder, between `/datapack` and `/reload`, in vanilla and in Sunrise.

Turning a pack on or off does not read the folder again; `/reload` and `/datapack list` do. A pack that `/reload` finds and that
was not off comes on. Every scenario has its own packs, waiting in a folder beside `datapacks`, and takes them out at its end.
"""
import json
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

WAITING = 'waiting-packs'
SETUP = 'setup'
KINDS = {
    'flags': lambda meta: meta | {'features': {'enabled': ['minecraft:redstone_experiments']}},
    'old': lambda meta: {'pack': {'description': 'old', 'pack_format': 10}},
    'new': lambda meta: {'pack': {'description': 'new', 'min_format': 900, 'max_format': 900}},
    'broken': lambda meta: None,
}


def disable(name):
    return f'/datapack disable "file/{name}"'


def enable(name, where=''):
    return f'/datapack enable "file/{name}"{where}'


def put(name, kind='ok'):
    return ('put', name, kind)


def take(name):
    return ('take', name)


RELOAD, LIST = '/reload', '/datapack list'
ENABLED, AVAILABLE = '/datapack list enabled', '/datapack list available'
# The packs there from the start of each scenario, and what happens then.
SCENARIOS = {
    'no toggle': (['a'], [put('b'), RELOAD, LIST, RELOAD, LIST]),
    'edited': (['a', 'c'], [put('c', 'edited'), disable('a'), '/function c:f', put('a', 'edited'), enable('a'),
                            '/function a:f', LIST]),
    'before disable': (['a'], [put('b'), disable('a'), RELOAD, ENABLED, AVAILABLE, '/function b:f']),
    'before enable': (['a'], [disable('a'), put('b'), enable('b'), enable('a'), RELOAD, ENABLED, AVAILABLE]),
    'after disable': (['a'], [disable('a'), put('b'), RELOAD, ENABLED, AVAILABLE]),
    'list before disable': (['a'], [put('b'), LIST, disable('a'), RELOAD, ENABLED, AVAILABLE]),
    'available before disable': (['a'], [put('b'), AVAILABLE, disable('a'), RELOAD, LIST]),
    'list after disable': (['a'], [put('b'), disable('a'), LIST, RELOAD, LIST]),
    'two toggles': (['a'], [put('b'), disable('a'), enable('a'), RELOAD, LIST]),
    'list between toggles': (['a'], [put('b'), disable('a'), LIST, enable('b'), LIST, enable('a'), RELOAD, LIST]),
    'gone before reload': (['a'], [put('b'), disable('a'), take('b'), RELOAD, LIST, put('b'), RELOAD, LIST]),
    'an enabled one gone': (['a', 'b'], [take('b'), disable('a'), '/function b:f', enable('a'), disable('b'), enable('b'), RELOAD,
                                         LIST, put('b'), RELOAD, LIST]),
    'a disabled one gone': (['a', 'b'], [disable('b'), take('b'), enable('b'), disable('a'), RELOAD, LIST, put('b'), RELOAD, LIST]),
    'flags': (['a'], [put('b', 'flags'), disable('a'), RELOAD, LIST, '/function b:f', RELOAD, LIST, disable('b'), enable('b'), LIST]),
    'flags listed': (['a'], [put('b', 'flags'), LIST, RELOAD, LIST, enable('b')]),
    'formats': (['a'], [put('o', 'old'), put('n', 'new'), put('x', 'broken'), disable('a'), RELOAD, LIST, '/function o:f',
                        '/function n:f', put('x'), enable('a'), RELOAD, LIST]),
    'order': (['m', 't'], [put('b'), put('z'), disable('t'), enable('t', ' first'), put('k'), RELOAD, ENABLED]),
    'not seen yet': (['a'], [put('b'), enable('b'), disable('b'), enable('a', ' after "file/{b}"'), disable('a'),
                             enable('a', ' after "file/{b}"'), LIST, enable('b'), enable('a', ' before "file/{b}"'), LIST]),
}


def named(index, name):
    return f's{index:02}-{name}'


def install(original):
    def installed(world, predicates, functions, jar, *rest, **kept):
        original(world, predicates, functions, jar, *rest, **kept)
        with zipfile.ZipFile(jar) as archive:
            version = json.loads(archive.read('version.json'))['pack_version']
        fmt = [version['data_major'], version['data_minor']]
        meta = {'pack': {'description': 'waiting', 'min_format': fmt, 'max_format': fmt}}
        setup = world / 'datapacks' / SETUP
        setup.mkdir(parents=True, exist_ok=True)
        (setup / 'pack.mcmeta').write_text(json.dumps(meta), encoding='utf-8')
        for index, (there, steps) in enumerate(SCENARIOS.values()):
            packs = {(name, 'ok') for name in there} | {step[1:] for step in steps if step[0] == 'put'}
            for name, kind in sorted(packs):
                pack = world / WAITING / f'{named(index, name)}-{kind}'
                function = pack / f'data/{named(index, name)}/function/f.mcfunction'
                function.parent.mkdir(parents=True, exist_ok=True)
                function.write_text(f'return {2 if kind == "edited" else 1}\n', encoding='utf-8')
                own = KINDS.get(kind, lambda meta: meta)(meta)
                (pack / 'pack.mcmeta').write_text('{broken' if own is None else json.dumps(own), encoding='utf-8')
    return installed


def scenario(index, name, there, steps):
    ops, inside = [], {}

    def move(source, target):
        ops.append({'op': 'move_in_world', 'from': source, 'to': target})

    def bring_in(pack, kind='ok'):
        if pack in inside:
            take_out(pack)
        move(f'{WAITING}/{named(index, pack)}-{kind}', f'datapacks/{named(index, pack)}')
        inside[pack] = kind

    def take_out(pack):
        move(f'datapacks/{named(index, pack)}', f'{WAITING}/{named(index, pack)}-{inside.pop(pack)}')

    def command(line):
        ops.append({'op': 'cmd', 'cmd': line, 'label': name})
        if line == RELOAD or line.startswith(('/datapack enable', '/datapack disable')):
            ops.extend([{'op': 'settle'}, {'op': 'tick', 'n': 3}])

    for pack in there:
        bring_in(pack)
    command(RELOAD)
    command(ENABLED)
    letters = {step[1] for step in steps if step[0] in ('put', 'take')} | set(there)
    for step in steps:
        if step[0] == 'put':
            bring_in(*step[1:])
        elif step[0] == 'take':
            take_out(step[1])
        else:
            for pack in letters:
                step = (step.replace(f'"file/{pack}"', f'"file/{named(index, pack)}"').replace(f'{{{pack}}}', named(index, pack))
                        .replace(f'/function {pack}:', f'/function {named(index, pack)}:'))
            command(step)
    for pack in list(inside):
        take_out(pack)
    command(RELOAD)
    command(LIST)
    return ops


def groups():
    ops = [{'op': 'settle'}, {'op': 'tick', 'n': 10}]
    # The Java driver's world never recorded the feature packs as off, as an opened world does. A pack change records them.
    ops += [{'op': 'cmd', 'cmd': disable(SETUP), 'record': False}, {'op': 'settle'}, {'op': 'tick', 'n': 3},
            {'op': 'move_in_world', 'from': f'datapacks/{SETUP}', 'to': f'{WAITING}/{SETUP}'}]
    for index, (name, (there, steps)) in enumerate(SCENARIOS.items()):
        ops += scenario(index, name, there, steps)
    return [('packs of a running world', ops)]


if __name__ == '__main__':
    driver.install_datapack_fixtures = install(driver.install_datapack_fixtures)
    driver.corpus_module.groups = groups
    driver.main()
