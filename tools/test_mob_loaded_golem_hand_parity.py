#!/usr/bin/env python3
"""A golem read from saved data and the stack in its hand, in vanilla and in Sunrise: what a click with an empty hand
takes from it, and what falls when it dies.

The hand is filled by `/summon`, `/item replace` and `/data merge`. The first click throws the stack to the player, the
second finds nothing. A death drops the stack only with its guaranteed chance, and once.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

COBBLE = 'mainhand:{id:"minecraft:cobblestone",count:16}'
SWORD = ('mainhand:{id:"minecraft:diamond_sword",components:{"minecraft:damage":7,"minecraft:custom_name":"Ann",'
         '"minecraft:enchantments":{"minecraft:sharpness":5}}}')
GUARANTEED = ',drop_chances:{mainhand:2.0f}'


class Program:
    def __init__(self):
        self.ops = []
        self.asked = 0
        for text in ('/gamerule spawn_mobs false', '/gamemode survival @s', '/tp @s 2.5 200 0.5', '/forceload add 0 0',
                     '/fill 0 199 0 6 199 6 stone'):
            self.cmd(text, 'setup')
        self.ops.append({'op': 'tick', 'n': 40})

    def cmd(self, text, label):
        self.ops.append({'op': 'cmd', 'cmd': text, 'label': label})

    def golem(self, label, hand, more='', then=()):
        self.asked += 1
        self.label, self.uuid = label, f'00000000-0000-0000-0000-{self.asked:012x}'
        self.cmd('/clear @s', f'{label}: empty hand')
        self.cmd(f'/summon copper_golem 2.5 200 3.5 {{UUID:[I;0,0,0,{self.asked}],NoAI:1b,equipment:{{{hand}}}{more}}}', f'{label}: golem')
        for text in then:
            self.cmd(text.format(uuid=self.uuid), f'{label}: {text}')

    def shown(self, when):
        self.cmd(f'/data get entity {self.uuid} equipment', f'{self.label}: hand {when}')
        for path in ('Item', 'Motion', 'PickupDelay'):
            # The golem's own copper is random; the stacks that were in its hand are not.
            self.cmd(f'/execute as @e[type=item,nbt=!{{Item:{{id:"minecraft:copper_ingot"}}}}] run data get entity @s {path}',
                     f'{self.label}: {path} {when}')

    def clicked(self, *golem, **more):
        self.golem(*golem, **more)
        self.shown('before')
        for click in ('clicked', 'clicked again'):
            self.ops.append({'op': 'mob_interact', 'uuid': self.uuid})
            self.shown(click)
        self.gone()

    def killed(self, by, *golem, **more):
        self.golem(*golem, **more)
        self.cmd(f'/damage {self.uuid} 100 {by}', f'{self.label}: {by}')
        self.cmd('/execute as @e[type=item,nbt=!{Item:{id:"minecraft:copper_ingot"}}] run data get entity @s Item', f'{self.label}: {by} drops')
        self.gone()

    def gone(self):
        self.cmd('/kill @e[type=item]', f'{self.label}: items away')
        self.cmd('/tp @e[type=copper_golem] 8 -200 8', f'{self.label}: away')
        self.cmd('/kill @e[type=copper_golem]', f'{self.label}: golem away')
        self.ops.append({'op': 'tick', 'n': 25})
        self.cmd('/kill @e[type=item]', f'{self.label}: its drops away')


def clicks():
    program = Program()
    program.clicked('cobblestone', COBBLE)
    program.clicked('sword', SWORD)
    program.clicked('replaced', COBBLE, then=['/item replace entity {uuid} weapon.mainhand with diamond 5'])
    program.clicked('replaced sword', SWORD, then=['/item replace entity {uuid} weapon.mainhand with diamond 5'])
    program.clicked('filled', '', then=['/item replace entity {uuid} weapon.mainhand with diamond 5'])
    program.clicked('emptied', COBBLE, then=['/item replace entity {uuid} weapon.mainhand with air'])
    program.clicked('merged', COBBLE, then=['/data merge entity {uuid} {{equipment:{{mainhand:{{id:"minecraft:gold_ingot",count:7}}}}}}'])
    program.clicked('removed', COBBLE, then=['/data remove entity {uuid} equipment.mainhand'])
    program.clicked('offhand', 'offhand:{id:"minecraft:cobblestone",count:16}')
    return program.ops


def deaths():
    program = Program()
    for by in ('generic', 'player_attack by @s'):
        program.killed(by, 'guaranteed', COBBLE, GUARANTEED)
        program.killed(by, 'guaranteed sword', SWORD, GUARANTEED)
        program.killed(by, 'guaranteed, replaced', COBBLE, GUARANTEED, then=['/item replace entity {uuid} weapon.mainhand with diamond 5'])
        program.killed(by, 'never', COBBLE, ',drop_chances:{mainhand:0.0f}')
    program.killed('generic', 'default chance', COBBLE)
    return program.ops


def main():
    driver.corpus_module.groups = lambda: [('clicks', clicks()), ('deaths', deaths())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
