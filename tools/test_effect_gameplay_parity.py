#!/usr/bin/env python3
"""Compare player effect attributes and the lifetime of a saved hidden effect."""
import sys

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as runner
from tools.command_exec_corpus import cmd, setup


FUNCTIONS = {
    'parity:clear_night_vision': '''effect give @s minecraft:night_vision 30
attribute @s minecraft:max_health base set 16.5
execute unless data entity @s {Health:20.0f} run return 2
effect clear @s minecraft:night_vision
execute unless data entity @s {Health:16.5f} run return fail
return 1
''',
    'parity:update_night_vision': '''effect give @s minecraft:night_vision 30
attribute @s minecraft:max_health base set 12.5
execute unless data entity @s {Health:16.5f} run return 2
effect give @s minecraft:night_vision 60
execute unless data entity @s {Health:12.5f} run return fail
return 1
''',
}


def cases():
    yield 'first waypoint list', [
        cmd('/effect give @s minecraft:invisibility infinite'),
        cmd('/attribute @s minecraft:waypoint_transmit_range get', expect_result=0),
        cmd('/waypoint list', expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/waypoint list', expect_result=0),
        cmd('/effect clear @s minecraft:invisibility'),
        cmd('/waypoint list', expect_result=1),
    ]
    yield 'modifierless effect refresh', [
        cmd('/function parity:clear_night_vision', expect_result=1),
        cmd('/function parity:update_night_vision', expect_result=1),
        *setup('/effect clear @s minecraft:night_vision',
               '/attribute @s minecraft:max_health base reset'),
    ]
    yield 'player absorption', [
        *setup('/attribute @s minecraft:max_absorption base set 2.5'),
        cmd('/effect give @s minecraft:absorption infinite 1'),
        cmd('/data get entity @s AbsorptionAmount', expect_result=8),
        cmd('/effect clear @s minecraft:absorption'),
        cmd('/data get entity @s AbsorptionAmount', expect_result=2),
        cmd('/effect give @s minecraft:invisibility infinite'),
        cmd('/data get entity @s AbsorptionAmount', expect_result=2),
        cmd('/effect clear @s minecraft:invisibility'),
        cmd('/data get entity @s AbsorptionAmount', expect_result=2),
    ]
    yield 'player waypoint', [
        *setup('/attribute @s minecraft:waypoint_transmit_range base set 5.25'),
        {'op': 'tick', 'n': 1},
        cmd('/attribute @s minecraft:waypoint_transmit_range get', expect_result=5),
        cmd('/waypoint list', expect_result=1),
        cmd('/effect give @s minecraft:invisibility infinite'),
        cmd('/attribute @s minecraft:waypoint_transmit_range get', expect_result=0),
        cmd('/attribute @s minecraft:waypoint_transmit_range modifier value get '
            'minecraft:effect.waypoint_transmit_range_hide', expect_result=-1),
        cmd('/execute if data entity @s attributes[{id:"minecraft:waypoint_transmit_range"}]'
            '.modifiers[{id:"minecraft:effect.waypoint_transmit_range_hide"}]', expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/waypoint list', expect_result=0),
        cmd('/effect clear @s minecraft:invisibility'),
        cmd('/attribute @s minecraft:waypoint_transmit_range get', expect_result=5),
        cmd('/waypoint list', expect_result=1),
    ]
    yield 'saved hidden zero duration', [
        *setup('/forceload add 0 0', '/fill 4 199 4 12 199 12 stone', '/tp @s 8.5 200 8.5'),
        {'op': 'settle'},
        cmd('/summon minecraft:pig 6.5 200 6.5 {NoAI:1b,Tags:["effect_zero"],active_effects:'
            '[{id:"minecraft:speed",amplifier:1,duration:2,hidden_effect:{duration:0}}]}',
            expect_result=1),
        cmd('/execute if data entity @e[tag=effect_zero,limit=1] active_effects[0].hidden_effect', expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/execute if data entity @e[tag=effect_zero,limit=1] active_effects[0].hidden_effect', expect_result=1),
        cmd('/execute unless data entity @e[tag=effect_zero,limit=1] '
            'active_effects[0].hidden_effect{duration:-1}', expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/execute if entity @e[tag=effect_zero,limit=1] unless data entity '
            '@e[tag=effect_zero,limit=1] active_effects[0]', expect_result=1),
    ]
    yield 'freezing effect accumulates through its last tick', [
        *setup('/forceload add 0 0', '/fill 4 199 4 12 199 12 stone', '/tp @s 8.5 200 8.5'),
        cmd('/summon minecraft:pig 6.5 200 6.5 {NoAI:1b,Tags:["freezing_effect"],TicksFrozen:100,active_effects:[{id:"minecraft:freezing",amplifier:0,duration:2}]}',
            expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/data get entity @e[tag=freezing_effect,limit=1] TicksFrozen', expect_result=101),
        {'op': 'tick', 'n': 1},
        cmd('/data get entity @e[tag=freezing_effect,limit=1] TicksFrozen', expect_result=100),
    ]
    yield 'freezing effect cannot freeze a burning mob', [
        *setup('/forceload add 0 0', '/fill 4 199 4 12 199 12 stone', '/tp @s 8.5 200 8.5'),
        cmd('/summon minecraft:pig 6.5 200 6.5 {NoAI:1b,Fire:100,Tags:["freezing_burning"],active_effects:[{id:"minecraft:freezing",amplifier:0,duration:2}]}',
            expect_result=1),
        {'op': 'tick', 'n': 1},
        cmd('/execute unless data entity @e[tag=freezing_burning,limit=1] TicksFrozen', expect_result=1),
    ]
    yield 'Frostbite melee applies the freezing effect', [
        *setup('/forceload add 0 0', '/fill 4 199 4 12 199 12 stone', '/tp @s 8.5 200 8.5', '/gamemode survival'),
        cmd('/summon minecraft:frostbite 7.5 200 8.5 {PersistenceRequired:1b,HandItems:[{id:"minecraft:iron_sword",count:1b},{}],Tags:["frostbite_melee_effect"]}',
            expect_result=1),
        {'op': 'tick', 'n': 40},
        cmd('/execute if entity @s[nbt={active_effects:[{id:"minecraft:freezing"}]}]', expect_result=1),
    ]

    freezing_damage = []
    for _ in range(40):
        freezing_damage.extend([
            {'op': 'tick', 'n': 1},
            cmd('/data get entity @e[tag=freezing_damage,limit=1] Health'),
        ])
    yield 'freezing effect preserves full freeze and deals 1.5 damage', [
        *setup('/forceload add 0 0', '/fill 4 199 4 12 199 12 stone', '/tp @s 8.5 200 8.5'),
        cmd('/summon minecraft:pig 6.5 200 6.5 {NoAI:1b,Tags:["freezing_damage"],TicksFrozen:140}',
            expect_result=1),
        # Keep checking the command result, but its vanilla and translated feedback use different
        # wording; the health samples below are the behavioral parity signal for this case.
        cmd('/effect give @e[tag=freezing_damage,limit=1] minecraft:freezing 100',
            record=False, expect_result=1),
        *freezing_damage,
    ]


def main():
    runner.corpus_module.groups = lambda: [('setup', runner.corpus_module.group_setup()), *cases()]
    runner.corpus_module.function_return_fixtures = lambda _groups: FUNCTIONS
    run_game = runner.run_game

    def run_game_on_test_terrain(command, **kwargs):
        # The Frostbite cases fill their own stone platform. Skip 26.4's changed
        # worldgen schema so this parity run reaches effect ticking directly.
        return run_game([*command, '--test-terrain'], **kwargs)

    runner.run_game = run_game_on_test_terrain
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(runner.lab.LOCAL / 'effect-gameplay-parity')]
    return runner.main()


if __name__ == '__main__':
    sys.exit(main())
