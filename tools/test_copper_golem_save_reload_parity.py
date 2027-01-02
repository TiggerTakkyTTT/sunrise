#!/usr/bin/env python3
"""What a copper golem carries survives a save: it goes on with the stack it had, on vanilla's server and on Sunrise's.

Golems take cobblestone from copper chests by themselves. With the stacks in their hands (one of them on its way to
a chest) the world is saved, the server restarted and the world read back; one more golem has its chunk unloaded and
loaded again. What each golem, its chests and the ground hold at the end is compared, so a stack lost or doubled
shows: delivered, kept with nowhere to go, dropped at a death and when the golem turns to a statue. Beside them the
same hand filled by `/summon`, `/item replace` and `/data`.
"""
import argparse
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import entity_save_reload as harness, lab  # noqa: E402
from tools.test_dedicated_server_parity import wait_ticks  # noqa: E402

TICK_RATE = 60
COPPER = 'copper_chest{Items:[{Slot:0b,id:"minecraft:cobblestone",count:40}]}'
HELD = 'equipment:{mainhand:{id:"minecraft:cobblestone",count:16}}'
SWORD = 'equipment:{mainhand:{id:"minecraft:diamond_sword",components:{"minecraft:enchantments":{"minecraft:sharpness":5}}}}'
# The golems that fill their own hand from a copper chest before the save.
PICKERS = ['carry', 'keep', 'kill', 'statue', 'replace', 'merge', 'unload']
# The golems summoned with a full hand after the restart.
SUMMONED = {'summoned': HELD, 'summoned_kill': HELD, 'summoned_statue': HELD, 'enchanted': SWORD}
PENS = PICKERS + list(SUMMONED)
PROBES = [
    ('hand', 'data get entity {golem} equipment.mainhand'),
    ('drop_chances', 'data get entity {golem} drop_chances'),
    ('copper chest', 'data get block {copper} Items'),
    ('chest', 'data get block {chest} Items'),
    ('cobblestone items', 'execute positioned {corner} if entity @e[type=item,dx=15,dy=6,dz=15,'
                          'nbt={{Item:{{id:"minecraft:cobblestone",count:16}}}}]'),
]


def pen(name):
    """The places of a golem's pen: a chunk of its own, far from the chests of the others."""
    x = 96 * PENS.index(name)
    return {'golem': f'@e[type=copper_golem,tag={name},limit=1]', 'copper': f'{x + 2} -60 3', 'chest': f'{x + 13} -60 12',
            'corner': f'{x} -61 0', 'x': x}


class Side:
    """One server, stopped and started again on the same world."""

    def __init__(self, who, command, directory):
        self.who, self.command, self.directory, self.turn = who, command, directory, 0
        harness.write_server_dir(directory)
        self.start()

    def start(self):
        self.turn += 1
        self.server = harness.start(self.command, self.directory, f'{self.who}-{self.turn}', 600)
        self.console = harness.Console(self.server)
        self.console.run(f'tick rate {TICK_RATE}')

    def run(self, *lines):
        for line in lines:
            reply = self.console.run(line)
            assert reply and not any(harness.FAILED.search(l) for l in reply), (self.who, line, reply)

    def true(self, condition):
        return any('Test passed' in l for l in self.console.run(f'execute {condition}'))

    def until(self, condition, ticks):
        """Waits until `condition` holds, `ticks` at most; whether it did."""
        for _ in range(ticks // 20):
            if self.true(condition):
                return True
            wait_ticks(self.server, 20)
        return self.true(condition)

    def build(self, name):
        x = 96 * PENS.index(name)
        self.run(f'forceload add {x} 0 {x + 15} 15')
        self.console.wait_loaded(f'execute if loaded {x + 8} -60 8')
        self.run(*(f'fill {box} glass' for box in (f'{x} -60 0 {x + 15} -57 0', f'{x} -60 15 {x + 15} -57 15',
                                                 f'{x} -60 1 {x} -57 14', f'{x + 15} -60 1 {x + 15} -57 14')))

    def summon(self, name, nbt=''):
        x = 96 * PENS.index(name)
        self.run(f'summon copper_golem {x + 5}.5 -60 5.5 {{Tags:["{name}"]{"," + nbt if nbt else ""}}}')

    def chest(self, name):
        self.run(f'setblock {pen(name)["chest"]} chest')


def play(who, command, directory):
    """Returns {(pen, probe): text}."""
    side = Side(who, command, directory)
    try:
        for name in PENS:
            side.build(name)
        for name in PICKERS:
            side.run(f'setblock {pen(name)["copper"]} {COPPER}')
            side.summon(name)
        for name in PICKERS:
            assert side.until(f'if data entity {pen(name)["golem"]} equipment.mainhand', 4000), (who, name, 'took nothing')
        # Saved on its way to the chest.
        side.chest('carry')
        assert side.true(f'if data entity {pen("carry")["golem"]} equipment.mainhand'), (who, 'delivered before the save')
        side.console.run('save-all flush')
    finally:
        side.server.stop()
    side.start()
    try:
        for name in PICKERS:
            side.console.wait_loaded(f'execute if entity {pen(name)["golem"]}')
        side.run(f'kill {pen("kill")["golem"]}',
                 f'item replace entity {pen("replace")["golem"]} weapon.mainhand with diamond 5',
                 f'data merge entity {pen("merge")["golem"]} {{equipment:{{mainhand:{{id:"minecraft:gold_ingot",count:7}}}}}}')
        x = pen('unload')['x']
        side.chest('unload')
        side.run(f'forceload remove {x} 0 {x + 15} 15')
        assert side.until(f'unless entity {pen("unload")["golem"]} unless loaded {x + 8} -60 8', 4000), (who, 'still loaded')
        wait_ticks(side.server, 60)
        side.run(f'forceload add {x} 0 {x + 15} 15')
        side.console.wait_loaded(f'execute if entity {pen("unload")["golem"]}')
        for name, nbt in SUMMONED.items():
            side.summon(name, nbt)
        side.run(f'kill {pen("summoned_kill")["golem"]}',
                 f'setblock {pen("enchanted")["copper"]} copper_chest{{Items:[{{Slot:0b,id:"minecraft:iron_ingot",count:16}}]}}')
        side.run(f'setblock {pen("summoned")["copper"]} copper_chest')
        for name in ('replace', 'merge', 'summoned', 'enchanted'):
            side.chest(name)
        for name in ('statue', 'summoned_statue'):
            side.run(f'data merge entity {pen(name)["golem"]} {{weather_state:"oxidized",next_weather_age:0L}}')
        out = {}

        def read(*names):
            for name in names:
                for label, probe in PROBES:
                    out[(name, label)] = ' '.join(side.console.run(probe.format(**pen(name))))

        # What fell is read at once: an item on the ground lasts five minutes.
        read('kill', 'summoned_kill')
        for name in ('statue', 'summoned_statue'):
            assert side.until(f'unless entity {pen(name)["golem"]}', 6000), (who, name, 'is no statue')
            read(name)
        # A golem that never brings its stack is what the probes then show.
        for name in ('carry', 'unload', 'summoned'):
            places = pen(name)
            side.until(f'if data block {places["chest"]} Items[0] unless data block {places["copper"]} Items[0] '
                       f'unless data entity {places["golem"]} equipment.mainhand', 4000)
        # Their chest then holds something else, which the golem keeps its next stack for.
        for name in ('replace', 'merge', 'enchanted'):
            places = pen(name)
            side.until(f'if data block {places["chest"]} Items[0] if data entity {places["golem"]} equipment.mainhand', 4000)
        read('carry', 'keep', 'replace', 'merge', 'unload', 'summoned', 'enchanted')
        return out
    finally:
        side.server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--binary', help='a built sunrise-client (default: cargo build --profile fast)')
    args = parser.parse_args()
    build = lab.LOCAL / 'save-reload' / 'copper_golem'
    shutil.rmtree(build, ignore_errors=True)
    build.mkdir(parents=True)
    binary = harness.sunrise_binary(args)
    vanilla = play('vanilla', ['java', '-Xmx2g', '-jar', str(lab.GAME / 'jars' / 'server.jar'), '--nogui'], build / 'vanilla')
    sunrise = play('sunrise', [binary, '--resources', lab.RESOURCES, '--dedicated', '--nogui'], build / 'sunrise')
    bad = 0
    for key, text in vanilla.items():
        short = [re.sub(r'^.*?(data: |Test )', '', t) for t in (text, sunrise[key])]
        same = text == sunrise[key]
        bad += not same
        print(f'{key[0]:16} {key[1]:18} {short[0]}' + ('' if same else f'\n{"DIFFERENT":>35} {short[1]}'))
    print(f'total: {len(vanilla) - bad} of {len(vanilla)} match')
    return 1 if bad else 0


if __name__ == '__main__':
    raise SystemExit(main())
