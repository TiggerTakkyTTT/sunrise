#!/usr/bin/env python3
"""A command that names an entity of another dimension shows the entity's own name.

`Entity.getDisplayName` reads the entity itself, so its custom name, colour and type do not depend on the level the
command runs in; `/loot` also reads the type and the held item where the entity is. Each command runs in vanilla and in
Sunrise from the Overworld on entities of the Nether, the End and the Overworld.

`LootCommand.dropKillLoot` rolls in the level and at the position of the command, whatever the levels of the target and
the killer are. Tables of one item each tell which level, position, target and killer the roll read.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

KINDS = {
    'mob': ('pig', 'NoAI:1b,NoGravity:1b,equipment:{mainhand:{id:"minecraft:diamond_pickaxe"},'
            'offhand:{id:"minecraft:diamond_pickaxe",components:{"minecraft:enchantments":{"minecraft:silk_touch":1}}}}'),
    'item': ('item', 'Item:{id:"minecraft:stone",count:3},NoGravity:1b,Age:-32768s'),
    'cart': ('chest_minecart', 'NoGravity:1b'),
    'boat': ('oak_boat', 'NoGravity:1b'),
    'stand': ('armor_stand', 'NoGravity:1b'),
    'marker': ('marker', 'data:{}'),
    'display': ('text_display', 'text:"t"'),
}
NAMES = {'named': ',CustomName:{text:"Far",color:"red"}', 'plain': ''}
LEVELS = {'nether': 'the_nether', 'end': 'the_end', 'here': 'overworld'}
COMMANDS = [
    'spectate {s}', 'fetchprofile entity {s}',
    'execute as {s} run loot spawn 0 100 0 mine 0 99 0 mainhand',
    'execute as {s} run loot spawn 0 100 0 mine 0 99 0 offhand',
    'loot spawn 0 100 0 kill {s}', 'execute as {s} run loot spawn 0 100 0 kill @e[tag=near,limit=1]',
    'tellraw @a {{selector:"@e[tag=x]"}}', 'execute as {s} run msg @a hi',
]

# One item from each mob when its condition holds. No table has a `random_sequence`.
CONDITIONS = {
    'bat': {'type': 'minecraft:weather_check', 'raining': True},
    'cod': {'type': 'minecraft:location_check', 'predicate': {'dimension': 'minecraft:overworld'}},
    'salmon': {'type': 'minecraft:location_check', 'predicate': {'position': {'x': {'min': 40, 'max': 50}}}},
    'squid': {'type': 'minecraft:entity_properties', 'entity': 'attacker', 'predicate': {'minecraft:entity_type': 'minecraft:pig'}},
    'dolphin': {'type': 'minecraft:entity_properties', 'entity': 'attacker', 'predicate': {'minecraft:nbt': '{Silent:1b}'}},
    'turtle': {'type': 'minecraft:entity_properties', 'entity': 'this', 'predicate': {'minecraft:nbt': '{Silent:1b}'}},
    'glow_squid': {'type': 'minecraft:entity_properties', 'entity': 'this',
                   'predicate': {'minecraft:vehicle': {'minecraft:entity_type': 'minecraft:oak_boat'}}},
}


def kills():
    """Every level as the command's, the target's and the killer's."""
    ops = []

    def cmd(text, label):
        ops.append({'op': 'cmd', 'cmd': '/' + text, 'label': label})

    for text in ('gamerule spawn_mobs false', 'weather rain 1000000', *(f'execute in {d} run forceload add 32 32' for d in LEVELS.values())):
        cmd(text, 'kills')
    ops.append({'op': 'settle', 'required_chunks': [[2, 2]]})
    ops.append({'op': 'tick', 'n': 200, 'pace_ms': 50})
    for where, name in LEVELS.items():
        cmd(f'execute in {name} run fill 32 99 32 47 99 47 stone', 'kills')
        cmd(f'execute in {name} run fill 32 100 32 47 110 47 air', 'kills')
        still = 'NoAI:1b,NoGravity:1b,Silent:1b'
        cmd(f'execute in {name} run summon pig 36.5 100 36.5 {{{still},Tags:["killer_{where}"]}}', 'kills')
        for i, mob in enumerate(CONDITIONS):
            tag = f'Tags:["{mob}_{where}"]'
            at = f'{34 + i * 2}.5 100 44.5'
            if mob == 'glow_squid':
                cmd(f'execute in {name} run summon oak_boat {at} {{NoGravity:1b,Passengers:[{{id:"minecraft:{mob}",{still},{tag}}}]}}', 'kills')
            else:
                cmd(f'execute in {name} run summon {mob} {at} {{{still},{tag}}}', 'kills')
    for source, name in LEVELS.items():
        for target in LEVELS:
            for mob in CONDITIONS:
                kill = f'loot spawn 45 100 33 kill @e[tag={mob}_{target},limit=1]'
                label = f'{mob} in {target}, command in {source}'
                cmd(f'execute in {name} positioned 45 100 33 run {kill}', label)
                cmd(f'execute in {name} positioned 60 100 33 run {kill}', label + ', far from the table\'s place')
                for killer in LEVELS:
                    cmd(f'execute as @e[tag=killer_{killer},limit=1] in {name} positioned 45 100 33 run {kill}', label + f', killer in {killer}')
    return ops


def with_tables(install):
    def installed(world, *args, **kwargs):
        result = install(world, *args, **kwargs)
        for mob, condition in CONDITIONS.items():
            path = Path(world) / f'datapacks/command-selector-fixture/data/minecraft/loot_table/entities/{mob}.json'
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps({'type': 'minecraft:entity', 'pools': [{
                'rolls': 1, 'condition': condition, 'entries': [{'type': 'minecraft:item', 'name': 'minecraft:diamond'}]}]}), encoding='utf-8')
        return result
    return installed


def program(level):
    ops = []
    where = LEVELS[level]

    def cmd(text, label):
        ops.append({'op': 'cmd', 'cmd': '/' + text, 'label': label})

    cmd('gamerule spawn_mobs false', 'no spawns')
    for name in dict.fromkeys(('overworld', where)):
        cmd(f'execute in {name} run forceload add 0 0', 'force')
    ops.append({'op': 'settle', 'required_chunks': [[0, 0]]})
    # The chunks of the other levels load beside the ticks: real time has to pass before their entities are found.
    ops.append({'op': 'tick', 'n': 200, 'pace_ms': 50})
    cmd(f'execute in {where} run fill 0 100 0 15 110 15 air', 'room')
    cmd(f'execute in {where} run fill 0 99 0 15 99 15 stone', 'floor')
    cmd('fill 0 99 0 15 99 15 stone', 'floor to mine')
    cmd('summon pig 9.5 100 9.5 {NoAI:1b,Tags:["near"]}', 'near')
    s = '@e[tag=x,limit=1]'
    for kind, (entity, nbt) in KINDS.items():
        for named, name in NAMES.items():
            for form in COMMANDS:
                text = form.format(s=s)
                label = f'{level}, {named} {kind}: {text}'
                spectate = form.startswith('spectate')
                cmd(f'execute in {where} run summon {entity} 4.5 102 4.5 {{{nbt},Tags:["x"]{name}}}', label + ' (summon)')
                if spectate:
                    cmd(text, label + ' (not a spectator)')
                    cmd('gamemode spectator', label + ' (mode)')
                cmd(text, label)
                if spectate:
                    cmd('spectate', label + ' (stop)')
                    cmd('execute in overworld run tp @s 0.5 120 0.5', label + ' (back)')
                    cmd('gamemode creative', label + ' (mode back)')
                cmd('kill @e[tag=x]', label + ' (clear)')
        ops.append({'op': 'tick', 'n': 1})
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'command-name-other-dimension')]
    driver.corpus_module.groups = lambda: [(f'names of entities in {k}', program(k)) for k in LEVELS] + [('loot kill across levels', kills())]
    # The pack is written only when there is something in it.
    driver.corpus_module.advancement_loot_fixtures = lambda names: ({}, {'fixture:none': {'type': 'minecraft:generic', 'pools': []}})
    driver.install_datapack_fixtures = with_tables(driver.install_datapack_fixtures)
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
